//! ما تحت وحدة http: عميل وخادم حقيقيان على الجهاز، وطلبات الصفحة في المتصفح.

use dad_runtime::encoding::Encoding;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// أكبر رد نقرؤه.
#[cfg(not(web))]
const MOST: u64 = 64 << 20;

pub type Headers = Vec<(String, String)>;

pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Headers,
    pub body: Option<Vec<u8>>,
    pub wait: Duration,
}

pub struct Reply {
    pub status: u16,
    pub url: String,
    pub headers: Headers,
    /// المحتوى نصاً، وكما وصل.
    pub text: String,
    pub raw: Vec<u8>,
}

/// لماذا فشل الطلب. المتصفح لا يفرّق بين أكثرها.
#[cfg_attr(web, allow(dead_code))]
pub enum Trouble {
    BadUrl,
    NoTls,
    Late,
    NoHost,
    Redirects,
    TooBig,
    Refused,
    Cut,
    Other(String),
}

/// رد بدأ ولم يكتمل: ما عُرف منه، ومن أين تصل قطعه.
pub struct Opened {
    pub status: u16,
    pub url: String,
    pub headers: Headers,
    pub pieces: Pieces,
}

/// قطع الرد بترتيب وصولها. ينتهي حين ينقطع الطرف الآخر من القناة.
pub struct Pieces(Receiver<Result<Vec<u8>, Trouble>>);

impl Pieces {
    /// عدم في آخر الرد. ولا ننتظر القطعة الواحدة أكثر من المهلة.
    pub fn next(&self, wait: Duration) -> Result<Option<Vec<u8>>, Trouble> {
        match self.0.recv_timeout(wait) {
            Ok(got) => got.map(Some),
            Err(RecvTimeoutError::Disconnected) => Ok(None),
            Err(RecvTimeoutError::Timeout) => Err(Trouble::Late),
        }
    }
}

/// النص بالترميز الذي أعلنه الخادم.
fn text(headers: &Headers, bytes: &[u8]) -> String {
    let charset = headers
        .iter()
        .find(|(k, _)| k == "content-type")
        .and_then(|(_, v)| {
            let (_, name) = v.split_once("charset=")?;
            Encoding::named(name.split(';').next()?.trim().trim_matches('"'))
        });
    charset
        .and_then(|e| e.decode(bytes).ok())
        .unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

/// أول ترويسة لا تصلح. سطر جديد داخل ترويسة يسمح لمن كتبها بإضافة ترويسات من عنده.
pub fn bad_header(all: &Headers) -> Option<&str> {
    let name = |k: &str| {
        !k.is_empty()
            && k.bytes()
                .all(|b| b.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?={}".contains(&b))
    };
    let value = |v: &str| v.bytes().all(|b| b == b'\t' || (b' '..=b'~').contains(&b));
    let bad = all.iter().find(|(k, v)| !name(k) || !value(v));
    bad.map(|(k, _)| k.as_str())
}

/// طلب وصل إلى خادمنا، بعد قراءته كله.
pub struct Got {
    pub handed: Handed,
    pub method: String,
    pub url: String,
    pub headers: Headers,
    /// المحتوى نصاً. فارغ إن كان نموذجاً فيه ملفات، فليس نصاً.
    pub text: String,
    pub body: Vec<u8>,
    pub from: String,
}

#[cfg(not(web))]
pub use crate::server::{Body, Handed, Limits, Server};
#[cfg(not(web))]
pub use crate::socket::accept;
#[cfg(not(web))]
pub use device::{open, send, target};
#[cfg(web)]
pub use page::{accept, open, send, target, Body, Handed, Limits, Server};

#[cfg(not(web))]
mod device {
    use super::{sync_channel, text, Headers, Opened, Pieces, Reply, Request, Trouble, MOST};
    use std::io::{ErrorKind, Read};
    use std::sync::OnceLock;
    use std::time::Duration;
    use ureq::{http, Agent, AsSendBody, Body, Error};

    type Answer = Result<http::Response<Body>, Error>;

    fn agent() -> &'static Agent {
        static AGENT: OnceLock<Agent> = OnceLock::new();
        AGENT.get_or_init(|| {
            // في الوضع المعزول لا نتبع التحويل: قد يؤدي إلى جهاز لم يُسمح به.
            let hops = if dad_host::jail::locked() { 0 } else { 10 };
            Agent::config_builder()
                .max_redirects(hops)
                .max_redirects_will_error(hops > 0)
                .http_status_as_error(false)
                .allow_non_standard_methods(true)
                .user_agent(concat!("dad/", env!("CARGO_PKG_VERSION")))
                .build()
                .new_agent()
        })
    }

    impl From<Error> for Trouble {
        fn from(e: Error) -> Self {
            match e {
                Error::BadUri(_) | Error::Http(_) => Trouble::BadUrl,
                Error::TlsRequired => Trouble::NoTls,
                Error::Timeout(_) => Trouble::Late,
                Error::HostNotFound => Trouble::NoHost,
                Error::TooManyRedirects => Trouble::Redirects,
                Error::BodyExceedsLimit(_) => Trouble::TooBig,
                Error::Io(e) if e.kind() == ErrorKind::ConnectionRefused => Trouble::Refused,
                e => Trouble::Other(e.to_string()),
            }
        }
    }

    /// الجهاز والمنفذ اللذان سيتصل بهما الطلب، بالمحلل نفسه الذي يستعمله الطلب.
    pub fn target(url: &str) -> Option<(String, u16)> {
        let url: http::Uri = url.parse().ok()?;
        let usual = if url.scheme_str() == Some("https") {
            443
        } else {
            80
        };
        Some((url.host()?.to_owned(), url.port_u16().unwrap_or(usual)))
    }

    /// يرسل الطلب ويرجع حين تصل الترويسات. `whole`: هل المهلة للرد كله أم لبدايته وحدها؟
    fn start(r: Request, whole: bool) -> Result<http::Response<Body>, Trouble> {
        let mut made = http::Request::builder()
            .method(r.method.as_str())
            .uri(&r.url);
        for (k, v) in &r.headers {
            made = made.header(k, v);
        }
        fn run(made: http::Request<impl AsSendBody>, wait: Duration, whole: bool) -> Answer {
            let made = agent().configure_request(made);
            let made = match whole {
                true => made.timeout_global(Some(wait)),
                false => made
                    .timeout_connect(Some(wait))
                    .timeout_recv_response(Some(wait)),
            };
            agent().run(made.build())
        }
        let got = match r.body {
            Some(body) => run(made.body(body).map_err(Error::Http)?, r.wait, whole),
            None => run(made.body(()).map_err(Error::Http)?, r.wait, whole),
        };
        Ok(got?)
    }

    fn headers(got: &http::Response<Body>) -> Headers {
        let shown = |v: &http::HeaderValue| String::from_utf8_lossy(v.as_bytes()).into_owned();
        got.headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_owned(), shown(v)))
            .collect()
    }

    pub fn send(r: Request) -> Result<Reply, Trouble> {
        let url = r.url.clone();
        let mut got = start(r, true)?;
        let headers = headers(&got);
        let bytes = got.body_mut().with_config().limit(MOST).read_to_vec()?;
        Ok(Reply {
            status: got.status().as_u16(),
            url,
            text: text(&headers, &bytes),
            raw: bytes,
            headers,
        })
    }

    /// يرسل الطلب، ويقرأ الرد في خيط وحده قطعة قطعة. يتوقف الخيط حين تُترك `Pieces`.
    pub fn open(r: Request) -> Result<Opened, Trouble> {
        let url = r.url.clone();
        let got = start(r, false)?;
        let (status, headers) = (got.status().as_u16(), headers(&got));
        let mut body = got.into_body().into_reader();
        // قطع قليلة تنتظر: برنامج بطيء يبطئ الخادم، ولا تمتلئ به الذاكرة.
        let (give, take) = sync_channel(16);
        let reading = move || {
            let mut room = vec![0; 16 << 10];
            loop {
                let piece = match body.read(&mut room) {
                    Ok(0) => return,
                    Ok(n) => Ok(room[..n].to_vec()),
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => Err(match Trouble::from(Error::from(e)) {
                        Trouble::Other(_) => Trouble::Cut,
                        known => known,
                    }),
                };
                let last = piece.is_err();
                if give.send(piece).is_err() || last {
                    return;
                }
            }
        };
        std::thread::Builder::new()
            .name("dad-stream".into())
            .spawn(reading)
            .map_err(|e| Trouble::Other(e.to_string()))?;
        Ok(Opened {
            status,
            url,
            headers,
            pieces: Pieces(take),
        })
    }
}

#[cfg(web)]
mod page {
    use super::{sync_channel, text, Got, Headers, Opened, Pieces, Reply, Request, Trouble};
    use crate::live::{Feed, Socket};
    use std::sync::Arc;
    use std::time::Duration;

    pub fn target(_: &str) -> Option<(String, u16)> {
        None
    }

    pub fn send(r: Request) -> Result<Reply, Trouble> {
        let url = r.url.clone();
        let asked = dad_host::Request {
            method: r.method,
            url: r.url,
            headers: r.headers,
            body: r.body,
            wait: r.wait,
        };
        match dad_host::with(|w| w.fetch(asked)) {
            Ok(got) => Ok(Reply {
                status: got.status,
                url,
                text: text(&got.headers, &got.body),
                headers: got.headers,
                raw: got.body,
            }),
            Err(dad_host::Trouble::BadUrl) => Err(Trouble::BadUrl),
            Err(dad_host::Trouble::Late) => Err(Trouble::Late),
            Err(dad_host::Trouble::Failed(why)) => Err(Trouble::Other(why)),
        }
    }

    /// المتصفح ينتظر الرد كله، فيصل قطعة واحدة.
    pub fn open(r: Request) -> Result<Opened, Trouble> {
        let got = send(r)?;
        let (give, take) = sync_channel(1);
        if !got.raw.is_empty() {
            let _ = give.send(Ok(got.raw));
        }
        Ok(Opened {
            status: got.status,
            url: got.url,
            headers: got.headers,
            pieces: Pieces(take),
        })
    }

    /// لا خادم في المتصفح، فلا قيمة من هذين النوعين أبداً.
    pub enum Server {}
    pub enum Handed {}

    #[allow(dead_code)]
    pub struct Limits {
        pub body: u64,
        pub connections: usize,
        pub wait: Duration,
        pub safe_headers: bool,
    }

    #[allow(dead_code)]
    pub enum Body {
        Bytes(Vec<u8>),
        File(dad_host::fs::File, u64),
        Stream(Arc<Feed>),
        Socket(Arc<Socket>),
    }

    pub fn accept(_: &str) -> Option<String> {
        None
    }

    impl Server {
        pub fn open(_: &str, _: u16, _: Limits) -> std::io::Result<Self> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        pub fn port(&self) -> u16 {
            match *self {}
        }
        pub fn next(&self, _: Duration) -> Option<Got> {
            match *self {}
        }
        pub fn close(&self) {
            match *self {}
        }
    }

    impl Handed {
        pub fn respond(self, _: u16, _: Headers, _: Body) {
            match self {}
        }
    }
}
