//! ما تحت وحدة http: عميل وخادم حقيقيان على الجهاز، وطلبات الصفحة في المتصفح.

use crate::encoding::Encoding;
use std::time::Duration;

/// أكبر رد نقرؤه، وأكبر طلب يقبله الخادم.
#[cfg(not(web))]
const MOST: u64 = 64 << 20;

pub type Headers = Vec<(String, String)>;

pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Headers,
    pub body: Option<String>,
    pub wait: Duration,
}

pub struct Reply {
    pub status: u16,
    pub url: String,
    pub headers: Headers,
    pub text: String,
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
    Other(String),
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
    pub body: String,
    pub from: String,
}

#[cfg(not(web))]
pub use device::{send, target, Handed, Server};
#[cfg(web)]
pub use page::{send, target, Handed, Server};

#[cfg(not(web))]
mod device {
    use super::{text, Got, Headers, Reply, Request, Trouble, MOST};
    use std::io::{ErrorKind, Read};
    use std::sync::OnceLock;
    use std::time::Duration;
    use tiny_http::{Header, Response};
    use ureq::{http, Agent, Error};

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

    pub fn send(r: Request) -> Result<Reply, Trouble> {
        let mut made = http::Request::builder()
            .method(r.method.as_str())
            .uri(&r.url);
        for (k, v) in &r.headers {
            made = made.header(k, v);
        }
        let failed = Error::Http;
        let mut got = match r.body {
            Some(body) => {
                let made = made.body(body).map_err(failed)?;
                let made = agent()
                    .configure_request(made)
                    .timeout_global(Some(r.wait))
                    .build();
                agent().run(made)?
            }
            None => {
                let made = made.body(()).map_err(failed)?;
                let made = agent()
                    .configure_request(made)
                    .timeout_global(Some(r.wait))
                    .build();
                agent().run(made)?
            }
        };
        let headers: Headers = got
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let bytes = got.body_mut().with_config().limit(MOST).read_to_vec()?;
        Ok(Reply {
            status: got.status().as_u16(),
            url: r.url,
            text: text(&headers, &bytes),
            headers,
        })
    }

    pub struct Server(tiny_http::Server, u16);

    /// طلب ينتظر الرد.
    pub struct Handed(tiny_http::Request);

    impl Server {
        pub fn open(host: &str, port: u16) -> Result<Self, Option<ErrorKind>> {
            let server = tiny_http::Server::http((host, port));
            let server =
                server.map_err(|e| e.downcast_ref::<std::io::Error>().map(std::io::Error::kind))?;
            let port = server.server_addr().to_ip().map_or(port, |a| a.port());
            Ok(Server(server, port))
        }

        pub fn port(&self) -> u16 {
            self.1
        }

        pub fn next(&self, wait: Duration) -> Option<Got> {
            let mut request = self.0.recv_timeout(wait).ok()??;
            let mut bytes = vec![];
            let read = request.as_reader().take(MOST + 1).read_to_end(&mut bytes);
            if read.is_err() || bytes.len() as u64 > MOST {
                let _ = request.respond(Response::empty(413));
                return None;
            }
            let headers = request.headers().iter().map(|h| {
                let name = h.field.as_str().as_str().to_ascii_lowercase();
                (name, h.value.to_string())
            });
            Some(Got {
                method: request.method().to_string(),
                url: request.url().to_owned(),
                headers: headers.collect(),
                body: String::from_utf8_lossy(&bytes).into_owned(),
                from: request
                    .remote_addr()
                    .map(|a| a.ip().to_string())
                    .unwrap_or_default(),
                handed: Handed(request),
            })
        }
    }

    impl Handed {
        pub fn respond(self, status: u16, headers: Headers, body: String) {
            let mut r = Response::from_data(body.into_bytes()).with_status_code(status);
            for (k, v) in headers {
                if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
                    r.add_header(h);
                }
            }
            let _ = self.0.respond(r);
        }
    }
}

#[cfg(web)]
mod page {
    use super::{text, Got, Headers, Reply, Request, Trouble};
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
            }),
            Err(dad_host::Trouble::BadUrl) => Err(Trouble::BadUrl),
            Err(dad_host::Trouble::Late) => Err(Trouble::Late),
            Err(dad_host::Trouble::Failed(why)) => Err(Trouble::Other(why)),
        }
    }

    /// لا خادم في المتصفح، فلا قيمة من هذين النوعين أبداً.
    pub enum Server {}
    pub enum Handed {}

    impl Server {
        pub fn open(_: &str, _: u16) -> Result<Self, Option<std::io::ErrorKind>> {
            Err(None)
        }
        pub fn port(&self) -> u16 {
            match *self {}
        }
        pub fn next(&self, _: Duration) -> Option<Got> {
            match *self {}
        }
    }

    impl Handed {
        pub fn respond(self, _: u16, _: Headers, _: String) {
            match self {}
        }
    }
}
