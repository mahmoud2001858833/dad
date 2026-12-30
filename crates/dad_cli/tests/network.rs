//! خادم وعميل مكتوبان بضاد، كل واحد في عملية، على هذا الجهاز وحده.

mod common;

use common::{Timed, LIMIT};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdout, Command, Stdio};
use std::time::Duration;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Server {
    _child: Timed,
    err: ChildStderr,
    out: BufReader<ChildStdout>,
    url: String,
}

impl Server {
    fn start(file: &str, args: &[&str]) -> Server {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
        Server::run(command.arg(root().join(file)).args(args))
    }

    fn run(command: &mut Command) -> Server {
        Server::run_in(command, LIMIT)
    }

    fn run_in(command: &mut Command, limit: Duration) -> Server {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (child, pipes) = Timed::spawn(command, limit);
        let mut out = BufReader::new(pipes.out.unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let at = line
            .find("http://")
            .unwrap_or_else(|| panic!("لم يبدأ الخادم: {line}"));
        let url = line[at..].trim().to_owned();
        Server {
            _child: child,
            err: pipes.err.unwrap(),
            out,
            url,
        }
    }
}

fn client(file: &str, url: &str) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    let r = common::finish(command.arg(root().join(file)).arg(url), "");
    assert!(r.status.success(), "{}{}", r.out, r.err);
    r.out
}

#[test]
fn requests_and_replies() {
    let mut s = Server::start("tests/network/خادم.dad", &[]);
    let got = client("tests/network/عميل.dad", &s.url);
    let want = "\
٢٠٠ صح <h1>مرحباً من ضاد!</h1> text/html; charset=utf-8
{\"المعاملات\": {\"كلمة\": \"أ&ب\"، \"عدد\": \"5\"، \"ق\": \"٢\"}، \"وكيل\": \"dad/0.1.0\"}
٢٠١ {\"json\": {\"الاسم\": \"سلمى\"}} 1 صح
٤٠٥ لا توجد صفحة هنا: /&lt;لا&gt;
٥٠٠ ٤٠٥ ٤٠٥
وداعاً
<صنف خطأ_اتصال> رفض الجهاز الآخر الاتصال
<صنف خطأ_قيمة> الرابط أو الترويسات غير صحيحة
<صنف خطأ_قيمة> الرابط أو الترويسات غير صحيحة
";
    assert_eq!(got, want);
    // «أوقف» من داخل دالة مسار تنهي شغّل()، ويكمل البرنامج.
    let mut rest = String::new();
    s.out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "توقف\n");
    let mut errors = String::new();
    s.err.read_to_string(&mut errors).unwrap();
    // الخطأ كامل بمكانه، لا رسالته وحدها.
    for part in [
        "قسمة على صفر\n",
        "خادم.dad، السطر ",
        "أثناء الرد على GET /خطأ\n",
    ] {
        assert!(errors.contains(part), "{part}\n{errors}");
    }
}

/// خادم يكتب رابطه ثم «توقف» حين يُطلب منه، وعميل ناتجه محفوظ في ملف.
fn talk(server: &str, client_file: &str, want: &str) {
    let mut s = Server::start(server, &[]);
    assert_eq!(client(client_file, &s.url), want.replace('\r', ""));
    let mut rest = String::new();
    s.out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "توقف\n");
}

#[test]
fn a_reply_piece_by_piece() {
    talk(
        "tests/network/بث.dad",
        "tests/network/عميل_بث.dad",
        include_str!("../../../tests/network/عميل_بث.out"),
    );
}

/// البرنامج ينتظر صورة، والعميل يرسل ما ترسله صفحة الكاميرا.
#[test]
fn pictures_from_the_camera_page() {
    for (mode, page, program) in [
        (
            "واحدة",
            "صح صح خطأ\n٤٠٠ لم تصل الصورة كاملة. جرّب من جديد.\n٢٠٠ وصلت الصورة إلى البرنامج. تستطيع إغلاق هذه الصفحة. 1\n",
            "<صورة ٣×٢> (١٦، ٣٢، ٤٨، ٢٥٥)\n",
        ),
        (
            "مراقبة",
            "٢٠٠ رأيت ١ -\n٢٠٠ رأيت ٢ -\n٢٠٠ انتهت المراقبة. تستطيع إغلاق هذه الصفحة. 1\n",
            "[١، ٢، ٣]\n",
        ),
        (
            "خلل",
            "٥٠٠ وقع خطأ في البرنامج. انظر إلى نافذته. 1\n",
            "وصل الخطأ: الإحداثي (٩، ٩) خارج حدود الصورة ٣×٢\n",
        ),
        ("موقع", "٢٠٠ العرض ٣ -\n", ""),
    ] {
        let mut s = Server::start("tests/network/برنامج_كاميرا.dad", &[mode]);
        let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
        let file = root().join("tests/network/عميل_كاميرا.dad");
        let r = common::finish(command.arg(file).args([s.url.as_str(), mode]), "");
        assert_eq!(r.out, page, "{mode}\n{}", r.err);
        let mut rest = String::new();
        s.out.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, program, "{mode}");
    }
}

/// خادم وهمي يفحص الطلبات كما يفحصها خادم Anthropic. لا طلب حقيقي هنا.
#[test]
fn talking_to_claude() {
    talk(
        "tests/network/خادم_ذكاء.dad",
        "tests/network/عميل_ذكاء.dad",
        include_str!("../../../tests/network/عميل_ذكاء.out"),
    );
}

#[test]
fn talking_to_a_local_model() {
    talk(
        "tests/network/خادم_محلي.dad",
        "tests/network/عميل_محلي.dad",
        include_str!("../../../tests/network/عميل_محلي.out"),
    );
}

/// مئة طلب معاً في زمن قريب من طلب واحد، والخادم يرد عليها معاً. واحداً واحداً تأخذ ٢٠ ثانية.
#[test]
fn a_hundred_requests_together() {
    let mut s = Server::start("tests/network/خادم_بطيء.dad", &[]);
    let got = client("tests/network/عميل_متوازي.dad", &s.url);
    let want = "\
[\"رد 0\"، \"رد 1\"، \"رد 2\"] ١٠٠ رد 99
صح
تأخرت المهمة «احصل_متزامن» أكثر من ٠٫١ ثانية
٥٠٠ ٤٠٥
رفض الجهاز الآخر الاتصال
";
    let (got, together) = got.trim_end().rsplit_once('\n').unwrap();
    // مع gc-stress يستغرق تجهيز الطلبات أطول من الرد عليها، فيجتمع منها أقل، وقد يطول زمنها.
    let got = match cfg!(feature = "gc-stress") {
        true => got.replacen("\nخطأ\n", "\nصح\n", 1),
        false => got.to_owned(),
    };
    assert_eq!(got, want.trim_end());
    let least = if cfg!(feature = "gc-stress") { 3 } else { 50 };
    let together: u32 = together.parse().unwrap();
    assert!(together >= least, "اجتمع {together} طلباً فقط");
    let mut rest = String::new();
    s.out.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "توقف\n");
}

#[test]
fn the_web_example_works() {
    let s = Server::start("examples/ويب/خادم.dad", &["0"]);
    let got = client("examples/ويب/عميل.dad", &s.url);
    let want = "\
أضفنا ليثاً، والحالة ٢٠١
سلمى: ٩٥
عمر: ٨٧٫٥
ليث: ٧٨
المعدل: ٨٦٫٨٣٣٣٣٣٣٣٣٣٣٣٣٣
لا توجد صفحة هنا: /لا شيء
{\"خطأ\": \"ينقص الاسم\"}
";
    assert_eq!(got, want);
}

/// ما لا يرسله عميل سليم: لا يسقط الخادم، ويبقى يرد على من بعده.
#[test]
fn a_bad_client_does_not_stop_the_server() {
    let s = Server::start("tests/network/خادم.dad", &[]);
    let address = s.url.trim_start_matches("http://").trim_end_matches('/');
    for text in [
        "كلام\r\n\r\n",
        "GET / HTTP/1.1\r\n",
        "POST /%D8%B5%D8%AF%D9%89 HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\n{\"ab",
        "POST /%D8%B5%D8%AF%D9%89 HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\n\r\n{",
    ] {
        let mut c = std::net::TcpStream::connect(address).unwrap();
        c.write_all(text.as_bytes()).unwrap();
    }
    let mut c = std::net::TcpStream::connect(address).unwrap();
    c.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut got = String::new();
    c.read_to_string(&mut got).unwrap();
    assert!(
        got.starts_with("HTTP/1.1 200") && got.contains("مرحباً من ضاد!"),
        "{got}"
    );
}

fn ask(address: &str, text: &[u8]) -> String {
    let mut c = std::net::TcpStream::connect(address).unwrap();
    c.set_read_timeout(Some(LIMIT)).unwrap();
    c.write_all(text).unwrap();
    let mut got = vec![];
    // ويندوز قد يقطع الاتصال بعد الرد، وما وصل يبقى.
    let _ = c.read_to_end(&mut got);
    String::from_utf8_lossy(&got).into_owned()
}

const HOME: &[u8] = b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";

/// زائر بدأ طلبه وسكت، واتصاله ما زال مفتوحاً: لا ينتظره أحد غيره.
#[test]
fn a_silent_visitor_stops_nobody() {
    for file in ["خادم.dad", "خادم_متزامن.dad"] {
        let s = Server::start(&format!("tests/network/{file}"), &[]);
        let address = s.url.trim_start_matches("http://").trim_end_matches('/');
        let quiet: Vec<_> = [
            "",
            "GET / HT",
            "POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 50000\r\n\r\nabc",
            "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\nff\r\nabc",
        ]
        .iter()
        .map(|text| {
            let mut c = std::net::TcpStream::connect(address).unwrap();
            c.write_all(text.as_bytes()).unwrap();
            c
        })
        .collect();
        for _ in 0..3 {
            let got = ask(address, HOME);
            assert!(got.starts_with("HTTP/1.1 200"), "{file}: {got}");
        }
        drop(quiet);
    }
}

/// الحدود التي يضبطها المبرمج: المهلة، وأكبر محتوى، وأكثر اتصالات.
#[test]
fn the_server_has_limits() {
    let s = Server::start("tests/network/خادم_بحدود.dad", &[]);
    let address = s.url.trim_start_matches("http://").trim_end_matches('/');
    let post = |n: usize, body: &str| {
        format!("POST /طول HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {n}\r\n\r\n{body}")
            .replace("/طول", "/%D8%B7%D9%88%D9%84")
    };
    let got = ask(address, post(100, &"س".repeat(50)).as_bytes());
    assert!(
        got.starts_with("HTTP/1.1 200") && got.ends_with("50"),
        "{got}"
    );
    let got = ask(address, post(101, &"س".repeat(50)).as_bytes());
    assert!(got.starts_with("HTTP/1.1 413"), "{got}");
    // سكت بعد أن بدأ، فيُرد عليه بعد المهلة.
    let got = ask(address, post(100, "أ").as_bytes());
    assert!(got.starts_with("HTTP/1.1 408"), "{got}");
    // أربعة اتصالات هي الحد: عشرون ساكتاً لا يمنعون الذي بعدهم.
    let quiet: Vec<_> = (0..20)
        .map(|_| std::net::TcpStream::connect(address).unwrap())
        .collect();
    let got = ask(address, HOME);
    assert!(got.starts_with("HTTP/1.1 200"), "{got}");
    drop(quiet);
}

/// ما بعد `%`: كل ما ليس ASCII في هذا النص يصبح %XX، كما يرسله المتصفح.
fn encoded(url: &str) -> String {
    let one = |b: u8| match b {
        b'!'..=b'~' => (b as char).to_string(),
        b => format!("%{b:02X}"),
    };
    url.bytes().map(one).collect()
}

/// رد كامل: الحالة، والترويسات بلا التاريخ، والمحتوى.
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Got {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(k, _)| k == name);
        found.map_or("", |(_, v)| v)
    }
    fn all(&self, name: &str) -> Vec<&str> {
        let named = self.headers.iter().filter(|(k, _)| k == name);
        named.map(|(_, v)| v.as_str()).collect()
    }
}

/// موقع الاختبار، ومجلده المؤقت.
struct Site {
    server: Server,
    folder: PathBuf,
}

impl Site {
    fn start(way: &str) -> Site {
        let way = if way == "async" {
            "متزامن"
        } else {
            "عادي"
        };
        Site::of("tests/network/موقع.dad", &[way])
    }

    /// `file` يأخذ `args`، ثم المجلد.
    fn of(file: &str, args: &[&str]) -> Site {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("dad-site-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let public = folder.join("عام");
        std::fs::create_dir_all(public.join("قسم")).unwrap();
        std::fs::create_dir_all(public.join("فارغ")).unwrap();
        std::fs::write(folder.join("سر.txt"), "سر").unwrap();
        std::fs::write(public.join(".env"), "سر").unwrap();
        std::fs::write(public.join("صفحة.txt"), "0123456789").unwrap();
        std::fs::write(public.join("قسم/index.html"), "<p>قسم</p>").unwrap();
        std::fs::write(public.join("كبير.bin"), big()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(folder.join("سر.txt"), public.join("رابط.txt")).unwrap();
        let server = Server::start(file, &[args, &[folder.to_str().unwrap()]].concat());
        Site { server, folder }
    }

    fn send(&self, method: &str, url: &str, headers: &str, body: &[u8]) -> Got {
        let url = encoded(url);
        let n = body.len();
        let head = format!("{method} {url} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {n}\r\n{headers}\r\n");
        let address = self.server.url.trim_start_matches("http://");
        let mut c = std::net::TcpStream::connect(address.trim_end_matches('/')).unwrap();
        c.set_read_timeout(Some(LIMIT)).unwrap();
        c.write_all(&[head.as_bytes(), body].concat()).unwrap();
        let mut got = vec![];
        let _ = c.read_to_end(&mut got);
        let at = got.windows(4).position(|w| w == b"\r\n\r\n");
        let at = at.unwrap_or_else(|| panic!("{method} {url}: لا رد"));
        let head = String::from_utf8(got[..at].to_vec()).unwrap();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap()[9..12].parse().unwrap();
        let headers = lines.map(|l| l.split_once(": ").unwrap());
        let headers = headers.map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()));
        Got {
            status,
            headers: headers.filter(|(k, _)| k != "date").collect(),
            body: got[at + 4..].to_vec(),
        }
    }

    fn get(&self, url: &str) -> Got {
        self.send("GET", url, "", b"")
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// أكبر من ذاكرة المقبس، وفيه كل البايتات.
fn big() -> Vec<u8> {
    (0..3_000_000u32).map(|n| (n * 7 / 5) as u8).collect()
}

fn both(test: impl Fn(&Site)) {
    for way in ["sync", "async"] {
        test(&Site::start(way));
    }
}

#[test]
fn paths_with_variables() {
    both(|s| {
        for (method, url, status, body) in [
            ("GET", "/طلاب/41", 200, "رقم ٤٢"),
            ("GET", "/طلاب/٤١", 200, "رقم ٤٢"),
            // الثابت يسبق، ثم بترتيب الإضافة.
            ("GET", "/طلاب/جديد", 200, "صفحة ثابتة"),
            ("GET", "/طلاب/سلمى علي", 200, "اسم سلمى علي"),
            (
                "GET",
                "/طلاب/99999999999999999999",
                200,
                "اسم 99999999999999999999",
            ),
            ("DELETE", "/طلاب/5", 200, "حُذف ٥"),
            ("GET", "/طلاب/", 404, "صفحة ضائعة"),
            ("GET", "/طلاب/1/2", 404, "صفحة ضائعة"),
            ("DELETE", "/طلاب/سلمى", 405, "هذا المسار يقبل: GET"),
            ("PUT", "/طلاب/5", 405, "هذا المسار يقبل: GET، DELETE"),
            (
                "GET",
                "/كتب/شعر/أ/ب",
                200,
                "{\"القسم\": \"شعر\", \"الباقي\": \"أ/ب\"}",
            ),
            ("GET", "/كتب/شعر/", 404, "صفحة ضائعة"),
            ("HEAD", "/طلاب/1", 200, ""),
        ] {
            let got = s.send(method, url, "", b"");
            assert_eq!(
                (got.status, got.text().as_str()),
                (status, body),
                "{method} {url}"
            );
        }
    });
}

#[test]
fn before_and_after_every_request() {
    both(|s| {
        let got = s.get("/ممنوع");
        assert_eq!((got.status, got.text().as_str()), (403, "لا تدخل"));
        // ما بعد الطلب يعمل لكل جواب: الممنوع، والضائع، والخطأ، والملف.
        for url in ["/ممنوع", "/ضائع", "/ناقص", "/من", "/عام/صفحة.txt"] {
            assert_eq!(s.get(url).header("x-seen"), "yes", "{url}");
        }
        let got = s.get("/ناقص");
        assert_eq!(
            (got.status, got.text().as_str()),
            (422, "ينقص &lt;الاسم&gt;")
        );
        assert_eq!(s.send("POST", "/json", "", b"{").status, 400);
        assert_eq!(s.get("/عربي").status, 500);
    });
}

/// الخادم يطبع سطراً واحداً، فالحل يجب أن يكون فيه.
#[test]
fn an_arabic_cookie_by_hand_says_what_to_use() {
    let mut s = Site::start("sync");
    assert_eq!(s.get("/كوكي_يدوية").status, 500);
    let mut line = String::new();
    BufReader::new(&mut s.server.err)
        .read_line(&mut line)
        .unwrap();
    assert!(
        line.contains("Set-Cookie") && line.contains("ضع_كوكي"),
        "{line}"
    );
}

#[test]
fn cookies_and_redirects() {
    both(|s| {
        let form = "Content-Type: application/x-www-form-urlencoded\r\n";
        let got = s.send("POST", "/دخول", form, encoded("الاسم=سلمى; x=1").as_bytes());
        assert_eq!(got.status, 303);
        assert_eq!(got.header("location"), encoded("/أهلاً؟"));
        let name = encoded("الاسم");
        let cookies = got.all("set-cookie");
        let value = encoded("سلمى") + "%3B%20x%3D1";
        assert_eq!(
            cookies,
            [
                format!("{name}={value}; Path=/; Max-Age=60; HttpOnly; SameSite=Lax"),
                format!(
                    "{}={}; Path=/; Secure; SameSite=Strict",
                    encoded("لون"),
                    encoded("أزرق")
                ),
                format!(
                    "{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax",
                    encoded("قديم")
                ),
            ]
        );
        let sent = format!("Cookie: a=\"b\"; {name}={value}; {name}=x\r\n");
        assert_eq!(s.send("GET", "/من", &sent, b"").text(), "سلمى; x=1");
        assert_eq!(s.get("/من").text(), "مجهول");
    });
}

#[test]
fn bytes_go_both_ways() {
    both(|s| {
        let got = s.get("/خام");
        assert_eq!(got.body, [0, 255, 254]);
        assert_eq!(got.header("content-type"), "application/octet-stream");
        assert!(s.send("POST", "/صدى", "", &big()).body == big());
    });
}

#[test]
fn files_are_uploaded() {
    both(|s| {
        let kind = "Content-Type: multipart/form-data; boundary=--س\r\n".replace('س', "x");
        let png = [&b"\x89PNG\r\n\x1a\n"[..], &big()].concat();
        let form = |file: &str, content: &[u8]| {
            let first = "----x\r\nContent-Disposition: form-data; name=\"عنوان\"\r\n\r\nرحلة\r\n";
            let second = format!("----x\r\nContent-Disposition: form-data; name=\"صورة\"; filename=\"{file}\"\r\nContent-Type: image/png\r\n\r\n");
            [
                first.as_bytes(),
                second.as_bytes(),
                content,
                b"\r\n----x--\r\n",
            ]
            .concat()
        };
        let got = s.send("POST", "/رفع", &kind, &form("../../بحر.png", &png));
        assert_eq!(
            got.text(),
            format!("{{\"الاسم\": \"بحر.png\", \"الحجم\": {}, \"النوع\": \"image/png\", \"الحقول\": {{\"عنوان\": \"رحلة\"}}, \"الكل\": 1}}", png.len())
        );
        assert!(std::fs::read(s.folder.join("محفوظ.png")).unwrap() == png);
        for (body, status, text) in [
            (form("a.png", b"<script>"), 415, "ليست صورة"),
            (form("", b""), 400, "اختر صورة"),
            (b"----x\r\n".to_vec(), 400, "النموذج لم يصل كاملاً"),
        ] {
            let got = s.send("POST", "/رفع", &kind, &body);
            assert_eq!((got.status, got.text().as_str()), (status, text));
        }
    });
}

#[test]
fn files_from_a_folder() {
    both(|s| {
        let got = s.get("/عام/صفحة.txt");
        assert_eq!((got.status, got.text().as_str()), (200, "0123456789"));
        assert_eq!(got.header("content-type"), "text/plain; charset=utf-8");
        assert_eq!(got.header("cache-control"), "no-cache");
        assert_eq!(got.header("x-content-type-options"), "nosniff");
        let tag = got.header("etag").to_owned();
        let known = s.send(
            "GET",
            "/عام/صفحة.txt",
            &format!("If-None-Match: {tag}\r\n"),
            b"",
        );
        assert_eq!((known.status, known.body.len()), (304, 0));
        assert_eq!(
            s.get("/ثابت/صفحة.txt").header("cache-control"),
            "public, max-age=3600"
        );
        assert!(s.get("/عام/كبير.bin").body == big());

        let part = |headers: String| {
            let got = s.send("GET", "/عام/صفحة.txt", &headers, b"");
            (
                got.status,
                got.text(),
                got.header("content-range").to_owned(),
            )
        };
        let want = |status, text: &str, range: &str| (status, text.to_owned(), range.to_owned());
        assert_eq!(
            part("Range: bytes=2-4\r\n".into()),
            want(206, "234", "bytes 2-4/10")
        );
        assert_eq!(
            part("Range: bytes=-2\r\n".into()),
            want(206, "89", "bytes 8-9/10")
        );
        assert_eq!(
            part("Range: bytes=10-\r\n".into()),
            want(416, "", "bytes */10")
        );
        assert_eq!(
            part(format!("Range: bytes=2-4\r\nIf-Range: {tag}\r\n")).0,
            206
        );
        assert_eq!(
            part("Range: bytes=2-4\r\nIf-Range: \"x\"\r\n".into()).0,
            200
        );

        let head = s.send("HEAD", "/عام/صفحة.txt", "", b"");
        assert_eq!(
            (head.status, head.header("content-length"), head.body.len()),
            (200, "10", 0)
        );
        let moved = s.get("/عام/قسم");
        assert_eq!(
            (moved.status, moved.header("location")),
            (308, encoded("/عام/قسم/").as_str())
        );
        assert_eq!(s.get("/عام/قسم/").text(), "<p>قسم</p>");
        let saved = s.get("/تنزيل");
        assert_eq!(
            saved.header("content-disposition"),
            format!("attachment; filename*=UTF-8''{}", encoded("تقرير ١.txt"))
        );
        // لا خروج من المجلد، ولا ملفات مخفية.
        for url in [
            "/عام/../سر.txt",
            "/عام/%2e%2e/سر.txt",
            "/عام/..%2fسر.txt",
            "/عام/..\\سر.txt",
            "/عام/قسم/../../سر.txt",
            "/عام//سر.txt",
            "/عام/.env",
            "/عام/رابط.txt",
            "/عام/صفحة.txt/",
            "/عام/صفحة.txt%00",
            "/عام/صفحة.txt::$DATA",
            "/عام/فارغ/",
            "/عام/",
            "/عام",
            "/عام/غائب.txt",
        ] {
            assert_eq!(s.get(url).status, 404, "{url}");
        }
        assert_eq!(s.send("POST", "/عام/صفحة.txt", "", b"").status, 404);
    });
}

/// نص أكبر من ذاكرة المقبس على أي نظام، في الاتجاهين، والطرف الآخر يتأخر في القراءة.
#[test]
fn big_texts_cross_whole() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let other = std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.set_read_timeout(Some(LIMIT)).unwrap();
        // حتى تمتلئ ذاكرة المرسل ويضطر إلى الانتظار.
        std::thread::sleep(Duration::from_millis(200));
        let mut all = vec![0; 6_000_000];
        c.read_exact(&mut all).unwrap();
        c.write_all(&all).unwrap();
        all
    });
    let got = client("tests/network/نص_كبير.dad", &port);
    assert_eq!(got, "صح\n");
    assert!(other.join().unwrap() == "ضاد".repeat(1_000_000).as_bytes());
}

/// الكوكي كما يرسلها المتصفح في الطلب التالي، وخصائصها.
fn cookie(got: &Got) -> (String, String) {
    let all = got.all("set-cookie");
    let sessions: Vec<_> = all.iter().filter(|c| c.contains("dad_session=")).collect();
    let [one] = sessions[..] else {
        panic!("كوكي واحدة للجلسة، لا {all:?}")
    };
    let (pair, rest) = one.split_once("; ").unwrap();
    (format!("Cookie: {pair}\r\n"), rest.to_owned())
}

#[test]
fn a_session_is_kept_under_a_random_name() {
    both(|s| {
        let first = s.get("/عداد");
        assert_eq!(first.text(), "زيارة ١");
        assert_eq!(first.header("cache-control"), "private, no-cache");
        let (c, rest) = cookie(&first);
        assert!(c.starts_with("Cookie: __Host-dad_session="), "{c}");
        assert_eq!(rest, "Path=/; Max-Age=60; HttpOnly; Secure; SameSite=Lax");
        let second = s.send("GET", "/عداد", &c, b"");
        assert_eq!(second.text(), "زيارة ٢");
        assert_eq!(cookie(&second).0, c);
        // زائر آخر، وزائر اختار رمزه بنفسه.
        let other = s.get("/عداد");
        assert_eq!(other.text(), "زيارة ١");
        assert_ne!(cookie(&other).0, c);
        let chosen = "Cookie: __Host-dad_session=chosen\r\n";
        let got = s.send("GET", "/عداد", chosen, b"");
        assert_eq!(got.text(), "زيارة ١");
        assert_ne!(cookie(&got).0, chosen);
        // صفحة لا تلمس الجلسة لا كوكي فيها.
        assert!(s.send("GET", "/من", &c, b"").all("set-cookie").is_empty());
    });
}

#[test]
fn signing_in_and_out() {
    for store in ["قاعدة", "ذاكرة"] {
        let s = Site::of("tests/network/حماية.dad", &["متزامن", store]);
        let post =
            |url: &str, headers: &str, body: &str| s.send("POST", url, headers, body.as_bytes());
        let user = "اسم=سلمى&كلمة=";
        assert_eq!(post("/تسجيل", "", &format!("{user}طويلة")).status, 201);
        assert_eq!(post("/تسجيل", "", &format!("{user}أخرى")).status, 409);

        // سلة قبل الدخول تبقى بعده، والرمز يتغير.
        let (before, _) = cookie(&post("/سلة", "", "تفاح"));
        let got = post("/دخول", &before, &format!("{user}طويلة"));
        assert_eq!((got.status, got.header("location")), (303, "/%D9%85%D9%86"));
        let (inside, _) = cookie(&got);
        assert_ne!(before, inside);
        let me = |c: &str| s.send("GET", "/من", c, b"").text();
        let basket = "\u{62a}\u{641}\u{627}\u{62d}";
        assert!(
            me(&inside).contains("\"من\": 1") && me(&inside).contains(basket),
            "{}",
            me(&inside)
        );
        assert!(me(&before).contains("\"من\": null") && !me(&before).contains(basket));

        // الرمز نفسه ليس في القاعدة.
        if store == "قاعدة" {
            let secret = inside.trim().rsplit_once('=').unwrap().1;
            for file in ["موقع.db", "موقع.db-wal"] {
                let bytes = std::fs::read(s.folder.join(file)).unwrap();
                assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
        }

        // الخروج يُبطل الرمز عندنا، لا عند المتصفح وحده. وجواب مشترك لا يحمل كوكي زائر إلى آخر.
        let out = post("/خروج", &inside, "");
        assert!(cookie(&out).1.contains("Max-Age=0"));
        assert!(me(&inside).contains("\"من\": null"));
        assert!(post("/خروج", "", "").all("set-cookie").is_empty());

        // من كل الأجهزة.
        let devices = [(); 2].map(|()| cookie(&post("/دخول", "", &format!("{user}طويلة"))).0);
        post("/أخرج_الكل", &devices[0], "");
        for d in &devices {
            assert!(me(d).contains("\"من\": null"));
        }
    }
}

#[test]
fn guessing_passwords_is_slowed() {
    let s = Site::of("tests/network/حماية.dad", &["متزامن", "ذاكرة"]);
    let enter = |from: &str, body: &str| {
        s.send(
            "POST",
            "/دخول",
            &format!("X-Forwarded-For: {from}\r\n"),
            body.as_bytes(),
        )
    };
    s.send("POST", "/تسجيل", "", "اسم=عمر&كلمة=سر".as_bytes());
    // اسم موجود واسم غير موجود: الجواب نفسه.
    let wrong = enter("9.9.9.9", "اسم=عمر&كلمة=خطأ");
    let nobody = enter("9.9.9.9", "اسم=لا أحد&كلمة=خطأ");
    assert_eq!((wrong.status, wrong.text()), (nobody.status, nobody.text()));
    assert_eq!(wrong.status, 401);
    assert_eq!(enter("9.9.9.9", "اسم=عمر&كلمة=خطأ").status, 401);
    let stopped = enter("9.9.9.9", "اسم=عمر&كلمة=سر");
    assert_eq!(stopped.status, 429);
    let wait: u32 = stopped.header("retry-after").parse().unwrap();
    assert!((1..=600).contains(&wait), "{wait}");
    // ما يكتبه الزائر قبل عنوان الوسيط لا يغيره.
    assert_eq!(enter("1.2.3.4, 9.9.9.9", "اسم=عمر&كلمة=سر").status, 429);
    // زائر آخر لا يتأثر.
    assert_eq!(enter("8.8.8.8", "اسم=عمر&كلمة=سر").status, 303);
}

#[test]
fn a_page_elsewhere_cannot_act_for_the_visitor() {
    let s = Site::of("tests/network/حماية.dad", &["متزامن", "ذاكرة"]);
    for (headers, status) in [
        ("", 200),
        ("Sec-Fetch-Site: same-origin\r\nOrigin: http://x\r\n", 200),
        ("Sec-Fetch-Site: none\r\n", 200),
        ("Origin: http://X\r\n", 200),
        (
            "Sec-Fetch-Site: cross-site\r\nOrigin: https://app.example.com\r\n",
            200,
        ),
        (
            "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n",
            403,
        ),
        // نطاق آخر في الموقع نفسه، قد يكون لغيرنا.
        ("Sec-Fetch-Site: same-site\r\nOrigin: https://a.x\r\n", 403),
        ("Sec-Fetch-Site: cross-site\r\n", 403),
        ("Origin: https://evil.example\r\n", 403),
        ("Origin: https://x.evil.example\r\n", 403),
        ("Origin: http://x:81\r\n", 403),
        ("Origin: null\r\n", 403),
    ] {
        assert_eq!(
            s.send("POST", "/سلة", headers, b"a").status,
            status,
            "{headers}"
        );
    }
    // القراءة مسموحة: رابط في موقع آخر يفتح صفحتنا.
    let cross = "Sec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\n";
    assert_eq!(s.send("GET", "/عام", cross, b"").status, 200);
}

#[test]
fn replies_carry_safe_headers() {
    let s = Site::of("tests/network/حماية.dad", &["متزامن", "ذاكرة"]);
    for url in ["/عام", "/لا_توجد"] {
        let got = s.get(url);
        assert_eq!(got.header("x-content-type-options"), "nosniff");
        assert_eq!(got.header("x-frame-options"), "SAMEORIGIN");
        assert_eq!(
            got.header("referrer-policy"),
            "strict-origin-when-cross-origin"
        );
    }
    // ما كتبه المبرمج يبقى وحده.
    assert_eq!(s.get("/إطار").all("x-frame-options"), ["DENY"]);
}

// ───── ما يصل لحظة وقوعه ─────

/// اتصال يبقى مفتوحاً، نقرأ منه كلما وصل شيء.
struct Line(BufReader<std::net::TcpStream>);

impl Line {
    fn open(s: &Site, url: &str, headers: &str) -> (Line, String) {
        let address = s.server.url.trim_start_matches("http://");
        let mut c = std::net::TcpStream::connect(address.trim_end_matches('/')).unwrap();
        c.set_read_timeout(Some(LIMIT)).unwrap();
        let url = encoded(url);
        let text = format!("GET {url} HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n");
        c.write_all(text.as_bytes()).unwrap();
        let mut line = Line(BufReader::new(c));
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert!(line.0.read_line(&mut head).unwrap() > 0, "{head}");
        }
        (line, head)
    }

    /// حتى السطر الفارغ، بلا النبضات. فارغ إن انتهى الاتصال.
    fn event(&mut self) -> String {
        let mut all = String::new();
        loop {
            let from = all.len();
            if self.0.read_line(&mut all).unwrap() == 0 {
                return all;
            }
            if all[from..].trim().is_empty() {
                all.truncate(from);
                if all != ":\n" {
                    return all;
                }
                all.clear();
            }
        }
    }

    fn socket(s: &Site, url: &str, headers: &str) -> (Line, String) {
        let usual = "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
        Line::open(s, url, &format!("{usual}{headers}"))
    }

    fn say(&mut self, op: u8, body: &[u8]) {
        let mask = [7, 0, 200, 9];
        let mut out = vec![0x80 | op, 0x80 | body.len() as u8];
        out.extend(mask);
        out.extend(body.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        self.0.get_mut().write_all(&out).unwrap();
    }

    fn hear(&mut self) -> (u8, Vec<u8>) {
        let mut head = [0; 2];
        self.0.read_exact(&mut head).unwrap();
        let mut body = vec![0; usize::from(head[1])];
        self.0.read_exact(&mut body).unwrap();
        (head[0] & 15, body)
    }

    /// أول الرسالة، مهما طالت.
    fn start(&mut self) -> (u8, String) {
        let mut head = [0; 2];
        self.0.read_exact(&mut head).unwrap();
        let more = match head[1] {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        self.0.read_exact(&mut vec![0; more]).unwrap();
        let mut body = vec![0; 100];
        self.0.read_exact(&mut body).unwrap();
        (head[0] & 15, String::from_utf8_lossy(&body).into_owned())
    }

    fn text(&mut self) -> String {
        let (op, body) = self.hear();
        assert_eq!(op, 1, "{body:?}");
        String::from_utf8(body).unwrap()
    }

    fn ended(&mut self) -> bool {
        matches!(self.0.read(&mut [0]), Ok(0))
    }
}

fn now(way: &str) -> Site {
    Site::of("tests/network/لحظي.dad", &[way])
}

#[test]
fn news_reaches_open_pages() {
    for way in ["عادي", "متزامن"] {
        let mut s = now(way);
        let send = |url: &str, json: &str| s.send("POST", url, "", json.as_bytes()).text();
        assert_eq!(send("/انشر", "1"), "٠");
        let (mut a, head) = Line::open(&s, "/أخبار", "");
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("text/event-stream"), "{head}");
        assert!(!head.contains("Content-Length"), "{head}");
        let (mut b, _) = Line::open(&s, "/أخبار", "");
        assert_eq!(s.get("/عدد").text(), "<قناة فيها ٢>");
        assert_eq!(send("/انشر", r#""سطر\nوآخر""#), "٢");
        assert_eq!(send("/انشر?حدث=علامة", r#"{"س": 5}"#), "٢");
        for page in [&mut a, &mut b] {
            assert_eq!(page.event(), "data: سطر\ndata: وآخر\n");
            assert_eq!(page.event(), "event: علامة\ndata: {\"س\": 5}\n");
        }
        // من أغلق صفحته يُنسى وحده.
        drop(b);
        while s.get("/عدد").text() != "<قناة فيها ١>" {
            std::thread::sleep(Duration::from_millis(50));
        }
        // ستة من ثمانية تبقى مفتوحة، والباقي لمن يطلب صفحة.
        let more: Vec<_> = (0..5).map(|_| Line::open(&s, "/أخبار", "")).collect();
        assert!(more.iter().all(|(_, h)| h.starts_with("HTTP/1.1 200")));
        assert_eq!(s.get("/أخبار").status, 503);
        assert_eq!(s.get("/عدد").status, 200);
        s.get("/اقطع");
        assert_eq!(a.event(), "data: آخر خبر\n");
        assert!(a.ended());
        drop(more);
        // ما أُرسل قبل الإيقاف يصل، والصفحة المفتوحة لا تؤخره.
        let mut a = loop {
            let (a, head) = Line::open(&s, "/أخبار", "");
            if head.starts_with("HTTP/1.1 200") {
                break a;
            }
        };
        assert_eq!(s.get("/قف").text(), "وقفنا");
        assert_eq!(a.event(), "data: وداعاً\n");
        assert!(a.ended());
        let mut rest = String::new();
        s.server.out.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "توقف\n");
    }
}

#[test]
fn sockets_talk_both_ways() {
    let mut s = now("متزامن");
    let (mut a, head) = Line::socket(&s, "/مقبس/سلمى", "");
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    assert!(
        head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"),
        "{head}"
    );
    assert_eq!(a.text(), "{\"أهلاً\": \"سلمى\"}");
    // مقبس مفتوح لا يعطل غيره.
    let (mut b, _) = Line::socket(&s, "/مقبس/عمر", "");
    assert_eq!(b.text(), "{\"أهلاً\": \"عمر\"}");
    a.say(1, "مرحبا".as_bytes());
    a.say(2, &[0, 255]);
    a.say(9, b"ping");
    // جواب ping من خيط الاتصال، فقد يسبق رد البرنامج.
    let mut got = [a.hear(), a.hear(), a.hear()];
    got.sort();
    let want = [
        (1, "مرحبا".into()),
        (2, vec![0, 255]),
        (10, b"ping".to_vec()),
    ];
    assert_eq!(got, want);
    b.say(1, "بطيء".as_bytes());
    assert_eq!(b.text(), "لا جديد");
    b.say(1, "بعدها".as_bytes());
    assert_eq!(b.text(), "بعدها");
    // كل طريقة للنهاية: من الصفحة، ومن البرنامج، وبخطأ، وبإيقاف الخادم.
    a.say(8, &1000u16.to_be_bytes());
    assert_eq!(a.hear(), (8, 1000u16.to_be_bytes().to_vec()));
    assert!(a.ended());
    b.say(1, "أغلق".as_bytes());
    let why = [&4000u16.to_be_bytes()[..], "بطلب منك".as_bytes()].concat();
    assert_eq!(b.hear(), (8, why));
    let (mut c, _) = Line::socket(&s, "/مقبس/ليث", "");
    c.text();
    c.say(1, "خطأ".as_bytes());
    assert_eq!(c.hear(), (8, 1011u16.to_be_bytes().to_vec()));
    let (mut d, _) = Line::socket(&s, "/مقبس/هند", "");
    d.text();
    assert_eq!(s.get("/قف").text(), "وقفنا");
    assert_eq!(d.hear(), (8, 1001u16.to_be_bytes().to_vec()));
    drop((b, c, d));
    let (mut out, mut err) = (String::new(), String::new());
    s.server.out.read_to_string(&mut out).unwrap();
    s.server.err.read_to_string(&mut err).unwrap();
    // المقبسان أُغلقا متتابعين، ومهمة كل منهما تنتهي وحدها، فلا نعرف أيهما تسبق.
    let mut lines: Vec<_> = out.lines().collect();
    lines[..2].sort_unstable();
    let want = ["<مقبس مغلق> خطأ عدم", "خرج سلمى", "خرج هند", "توقف"];
    assert_eq!(lines, want);
    assert!(err.contains("قسمة على صفر"), "{err}");
    assert!(err.contains("أثناء عمل المقبس /مقبس/ليث"), "{err}");
}

#[test]
fn sockets_open_for_our_pages_only() {
    let s = now("متزامن");
    let status = |url: &str, headers: &str| {
        let (_, head) = Line::socket(&s, url, headers);
        head[9..12].parse::<u16>().unwrap()
    };
    for (url, headers, want) in [
        ("/مقبس/أ", "Origin: http://localhost\r\n", 101),
        ("/مقبس/أ", "Origin: https://app.example.com\r\n", 101),
        ("/مقبس/أ", "Origin: https://evil.example\r\n", 403),
        ("/مقبس/أ", "Sec-Fetch-Site: cross-site\r\n", 403),
        ("/مقبس/أ", "Sec-Fetch-Site: same-origin\r\n", 101),
        ("/مقبس/ممنوع", "", 401),
        ("/لا شيء", "", 404),
    ] {
        assert_eq!(status(url, headers), want, "{url} {headers}");
    }
    // طلب عادي لمسار مقبس، ومصافحة ناقصة.
    let got = s.get("/مقبس/أ");
    assert_eq!((got.status, got.header("upgrade")), (426, "websocket"));
    let got = s.send("GET", "/مقبس/أ", "Upgrade: websocket\r\n", b"");
    assert_eq!(got.status, 400);
    // بلا شغل_متزامن لا تعمل المقابس، والخطأ يقول ما الحل.
    let code = "استورد http\nمتغير خ = http.خادم(٠)\n@خ.مقبس(\"/\")\nغير_متزامن دالة م(ط، م)\n    أرجع\nانتهى\nخ.شغل()";
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    let r = common::finish(command.args(["run", "--code", code]), "");
    assert!(
        !r.status.success() && r.err.contains("شغّل_متزامن"),
        "{}",
        r.err
    );
}

/// `dad run --watch`: الصفحة تعرف بتغير القالب، والبرنامج يعود بشيفرته الجديدة، حتى بعد خطأ فيها.
#[test]
fn pages_follow_the_files() {
    let folder = std::env::temp_dir().join(format!("dad-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("قوالب")).unwrap();
    let page = folder.join("قوالب/صفحة.html");
    std::fs::write(&page, "<html>{{ س }}</html>").unwrap();
    let code = |s: &str| {
        format!("استورد http\nاستورد قوالب\nمتغير ق = قوالب.مجلد(\"{}\")\nمتغير خ = http.خادم(٠)\n@خ.مسار(\"/\")\nدالة ر(ط)\n    أرجع ق.اعرض(\"صفحة.html\"، س = {s})\nانتهى\nاطبع(خ.الرابط)\nخ.شغل()\n", folder.join("قوالب").to_str().unwrap().replace('\\', "/"))
    };
    let main = folder.join("موقع.dad");
    std::fs::write(&main, code("١")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command.args(["run", "--watch"]).arg(&main);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (child, pipes) = Timed::spawn(&mut command, LIMIT);
    let mut out = BufReader::new(pipes.out.unwrap());
    let mut err = BufReader::new(pipes.err.unwrap());
    let mut address = || {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line.trim()
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_owned()
    };
    let at = address();
    let got = ask(&at, HOME);
    assert!(
        got.contains("<html>١</html>\n<script src=\"/_dad/live.js\">"),
        "{got}"
    );
    let script = b"GET /_dad/live.js HTTP/1.1\r\nHost: x\r\n\r\n";
    assert!(ask(&at, script).contains("EventSource"));
    let mut live = BufReader::new(std::net::TcpStream::connect(&at).unwrap());
    live.get_ref().set_read_timeout(Some(LIMIT)).unwrap();
    live.get_mut()
        .write_all(b"GET /_dad/live HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    let mut told = || loop {
        let mut line = String::new();
        if live.read_line(&mut line).unwrap() == 0 {
            return None;
        }
        if let Some(stamp) = line.strip_prefix("data: ") {
            return Some(stamp.to_owned());
        }
    };
    let first = told();
    std::fs::write(&page, "<html>جديد {{ س }}</html>").unwrap();
    assert!(told() > None && first.is_some());
    assert!(ask(&at, HOME).contains("<html>جديد ١</html>"));
    // شيفرة فيها خطأ: ننتظر الإصلاح، ولا ننتهي.
    std::fs::write(&main, "إذا").unwrap();
    let mut line = String::new();
    while !line.contains("انتهى البرنامج") {
        line.clear();
        assert!(err.read_line(&mut line).unwrap() > 0);
    }
    std::fs::write(&main, code("٢")).unwrap();
    let at = address();
    assert!(ask(&at, HOME).contains("<html>جديد ٢</html>"));
    drop(child);
    // خادم بلا مراقب لا يبقى.
    #[cfg(unix)]
    while std::net::TcpStream::connect(&at).is_ok() {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// بلا --watch لا يُضاف شيء إلى الصفحات.
#[test]
fn nothing_is_added_without_watching() {
    let s = Server::start("tests/network/خادم.dad", &[]);
    let address = s.url.trim_start_matches("http://").trim_end_matches('/');
    let page =
        b"GET / HTTP/1.1\r\nHost: x\r\nSec-Fetch-Dest: document\r\nConnection: close\r\n\r\n";
    assert!(!ask(address, page).contains("_dad"));
    let live = b"GET /_dad/live HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
    assert!(!ask(address, live).starts_with("HTTP/1.1 200"));
}

// ───── الموقع المثال ─────

/// متصفح صغير: كوكي واحدة، ونماذج.
struct Browser<'a>(&'a Site, String);

impl Browser<'_> {
    fn post(&mut self, url: &str, form: &[(&str, &str)]) -> Got {
        let body = form
            .iter()
            .map(|(k, v)| format!("{}={}", all_hex(k), all_hex(v)));
        let body = body.collect::<Vec<_>>().join("&");
        let kind = "Content-Type: application/x-www-form-urlencoded\r\n";
        self.go("POST", url, kind, body.as_bytes())
    }

    fn get(&mut self, url: &str) -> Got {
        self.go("GET", url, "", b"")
    }

    fn go(&mut self, method: &str, url: &str, headers: &str, body: &[u8]) -> Got {
        let headers = format!("{headers}Cookie: {}\r\n", self.1);
        let got = self.0.send(method, url, &headers, body);
        if let Some(c) = got.all("set-cookie").first() {
            self.1 = c.split(';').next().unwrap().to_owned();
        }
        got
    }
}

fn all_hex(s: &str) -> String {
    s.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// كل ما يفعله زوار `examples/وصفات`، وما لا يُسمح لهم به.
#[test]
fn the_recipes_site_works() {
    let folder = std::env::temp_dir().join(format!("dad-recipes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command
        .arg("موقع.dad")
        .current_dir(root().join("examples/وصفات"));
    command
        .env("DATA_DIR", &folder)
        .env("PORT", "0")
        .env_remove("HTTPS");
    let s = Site {
        server: Server::run(&mut command),
        folder,
    };
    assert_eq!(s.get("/health").text(), "ok");
    assert!(s.get("/").text().contains("لا وصفات بعد"));
    let (mut a, mut b) = (Browser(&s, "".into()), Browser(&s, "".into()));
    let to = |g: &Got, status: u16, place: &str| {
        assert_eq!(
            (g.status, g.header("location")),
            (status, encoded(place).as_str()),
            "{}",
            g.text()
        );
    };
    to(&a.get("/وصفات/جديدة"), 303, "/دخول");
    let join = |who: &mut Browser, name: &str, word: &str| {
        who.post("/تسجيل", &[("الاسم", name), ("الكلمة", word)])
    };
    assert_eq!(join(&mut a, "سلمى", "قصيرة").status, 422);
    to(&join(&mut a, "سلمى", "قهوة الصباح"), 303, "/");
    let got = join(&mut b, "سلمى", "شاي المساء");
    assert!(
        got.status == 422 && got.text().contains("مأخوذ"),
        "{}",
        got.text()
    );
    to(&join(&mut b, "عمر", "شاي المساء"), 303, "/");

    // صورة مع نموذجها. وما ليس صورة يُرفض، ويبقى ما كتبه الزائر.
    let recipe = [
        ("العنوان", "<b>مقلوبة"),
        ("المقادير", "أرز\r\n\r\nباذنجان"),
        ("الطريقة", "اقلبها"),
        ("الدقائق", "90"),
    ];
    let form = |photo: &[u8]| {
        let mut body = vec![];
        for (k, v) in recipe {
            body.extend(
                format!("--حد\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                    .replace("حد", "xx")
                    .bytes(),
            );
        }
        body.extend("--xx\r\nContent-Disposition: form-data; name=\"الصورة\"; filename=\"../../a.html\"\r\n\r\n".bytes());
        body.extend(photo);
        body.extend(b"\r\n--xx--\r\n");
        body
    };
    let kind = "Content-Type: multipart/form-data; boundary=xx\r\n";
    let photo = b"\x89PNG\r\n\x1a\n0000";
    to(
        &a.go("POST", "/وصفات/جديدة", kind, &form(photo)),
        303,
        "/وصفات/1",
    );
    let got = a.go("POST", "/وصفات/جديدة", kind, &form(b"<script>"));
    assert!(
        got.status == 422 && got.text().contains("&lt;b&gt;مقلوبة"),
        "{}",
        got.text()
    );
    let photos = || std::fs::read_dir(s.folder.join("صور")).unwrap().count();
    assert_eq!(photos(), 1);

    let page = s.get("/وصفات/1");
    let text = page.text();
    assert!(
        text.contains("<h1>&lt;b&gt;مقلوبة</h1>") && text.contains("<li>باذنجان</li>"),
        "{text}"
    );
    assert!(!text.contains("احذف") && a.get("/وصفات/1").text().contains("احذف"));
    assert!(page
        .header("content-security-policy")
        .starts_with("default-src 'self'"));
    let at = text.find("/صور/").unwrap();
    let image = text[at..].split('"').next().unwrap().to_owned();
    let got = s.get(&image);
    assert_eq!((got.status, got.header("content-type")), (200, "image/png"));
    assert_eq!(got.body, photo);

    // ليست وصفته، ولو عرف الرابط. ولا من موقع آخر.
    for what in ["تعديل", "حذف"] {
        assert_eq!(b.post(&format!("/وصفات/1/{what}"), &recipe).status, 403);
    }
    let evil = "Origin: https://evil.example\r\n";
    assert_eq!(a.go("POST", "/وصفات/1/حذف", evil, b"").status, 403);
    let got = s.get("/وصفات/7");
    assert!(got.status == 404 && got.text().contains("<h1>لا توجد صفحة هنا</h1>"));

    // التعليق يصل إلى صفحة مفتوحة.
    let (mut news, _) = Line::open(&s, "/وصفات/1/أخبار", "");
    to(&s.send("POST", "/وصفات/1/تعليق", "", b""), 303, "/دخول");
    to(
        &b.post("/وصفات/1/تعليق", &[("التعليق", "<i>طيبة")]),
        303,
        "/وصفات/1#comments",
    );
    assert_eq!(
        news.event(),
        "data: {\"رقم\": 1, \"النص\": \"<i>طيبة\", \"الكاتب\": \"عمر\"}\n"
    );
    let got = b.post("/وصفات/1/تعليق", &[("التعليق", " ")]);
    let text = got.text();
    assert!(
        got.status == 422 && text.contains("&lt;i&gt;طيبة") && text.contains("اكتب التعليق"),
        "{text}"
    );

    let found = |word: &str| {
        s.get(&format!("/?بحث={}", all_hex(word)))
            .text()
            .contains("href=\"/وصفات/")
    };
    assert!(found("باذنجان") && !found("%") && !found("سمك"));
    assert_eq!(s.get("/?صفحة=كلام").status, 200);

    to(&a.post("/وصفات/1/حذف", &[]), 303, "/");
    assert_eq!((s.get("/وصفات/1").status, photos()), (404, 0));
    to(&a.post("/خروج", &[]), 303, "/");
    to(&a.get("/وصفات/جديدة"), 303, "/دخول");
    to(
        &a.post("/دخول", &[("الاسم", "سلمى"), ("الكلمة", "قهوة الصباح")]),
        303,
        "/",
    );
    let mut c = Browser(&s, "".into());
    let mut last = String::new();
    for _ in 0..10 {
        last = c
            .post("/دخول", &[("الاسم", "سلمى"), ("الكلمة", "تخمين")])
            .text();
    }
    assert!(last.contains("محاولات كثيرة"), "{last}");
}

/// طالبان ومعلمان في `examples/معلم`: من أول حل بلا حساب، إلى جدول الصف.
#[test]
fn the_tutor_teaches_a_class() {
    let folder = std::env::temp_dir().join(format!("dad-tutor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command
        .arg("معلم.dad")
        .current_dir(root().join("examples/معلم"))
        .env("DATA_DIR", &folder)
        .env("PORT", "0")
        // لا نموذج هنا، فيبقى الكتاب.
        .env("OLLAMA_HOST", "127.0.0.1:1")
        .env_remove("HOST")
        .env_remove("HTTPS");
    let s = Site {
        // يقرأ الكتاب والدورة قبل أن يبدأ، وهذا وحده دقائق مع gc-stress.
        server: Server::run_in(&mut command, LIMIT * 3),
        folder,
    };
    let html = "Accept: text/html\r\n";
    let json = "Content-Type: application/json\r\n";
    let to = |g: &Got, place: &str| {
        assert_eq!(
            (g.status, g.header("location")),
            (303, encoded(place).as_str()),
            "{}",
            g.text()
        );
    };
    let hand_in = |who: &mut Browser, slug: &str, code: &str| {
        let code = code.replace('"', "\\\"").replace('\n', "\\n");
        let body = format!("{{\"الشيفرة\": \"{code}\"}}");
        who.go("POST", &format!("/سلم/{slug}"), json, body.as_bytes())
    };
    let right = "اطبع(\"مرحباً يا عالم\")\n";

    let home = s.get("/");
    assert!(home.text().contains("اكتب أول برنامج لك الآن"));
    // بهاتين تعمل «اقرأ» في المتصفح.
    assert_eq!(home.header("cross-origin-opener-policy"), "same-origin");
    assert_eq!(
        home.header("cross-origin-embedder-policy"),
        "credentialless"
    );
    let lost = s.send("GET", "/درس/لا-يوجد", html, b"");
    assert!(lost.status == 404 && lost.text().contains("لا توجد هذه الصفحة"));

    // زائر يخطئ في الكتابة، ثم في الناتج، ثم يصيب.
    let mut a = Browser(&s, "".into());
    let got = hand_in(&mut a, "طباعة", "اطبع(\"مرحباً\"\n");
    let text = got.text();
    assert!(got.status == 200 && text.contains("\"السطر\": 1"), "{text}");
    let text = hand_in(&mut a, "طباعة", "اطبع(\"<b>\")").text();
    assert!(
        text.contains("\"نجح\": false") && text.contains("&lt;b&gt;") && !text.contains("<b>"),
        "{text}"
    );
    let text = hand_in(&mut a, "طباعة", right).text();
    assert!(
        text.contains("\"نجح\": true") && text.contains("/تسجيل"),
        "{text}"
    );
    // بلا JavaScript: نموذج عادي، وصفحة كاملة.
    let text = a.post("/درس/متغير", &[("الشيفرة", "اطبع(١)\r\n")]).text();
    assert!(text.contains("<html") && text.contains("المطلوب"), "{text}");
    let hints = [(); 3].map(|()| a.go("POST", "/تلميح/متغير", json, b"{}").text());
    assert!(hints[0] != hints[1] && hints[2].contains("\"بقي\": 0"));

    // الحساب يأخذ ما حلّه الزائر.
    let join = |who: &mut Browser, name: &str, role: &str| {
        let word = "كلمة طويلة";
        who.post(
            "/تسجيل",
            &[("الاسم", name), ("الكلمة", word), ("الدور", role)],
        )
    };
    let short = a.post("/تسجيل", &[("الاسم", "ليلى"), ("الكلمة", "قصيرة")]);
    assert!(short.status == 400 && short.text().contains("٨ حروف"));
    to(&join(&mut a, "ليلى", "طالب"), "/");
    assert!(a.get("/حسابي").text().contains("حللت ١ من ٣٠"));
    let mut b = Browser(&s, "".into());
    assert!(join(&mut b, "ليلى", "طالب").text().contains("مأخوذ"));

    // معلمة تنشئ صفاً، وطالبة تنضم.
    let (mut t, mut other) = (Browser(&s, "".into()), Browser(&s, "".into()));
    to(&join(&mut t, "هدى", "معلم"), "/صفوف");
    to(&join(&mut other, "سامي", "معلم"), "/صفوف");
    to(&t.post("/صفوف", &[("الاسم", "التاسع أ")]), "/صف/1");
    let page = t.get("/صف/1").text();
    let code = page.split("<strong class=\"رمز\">").nth(1).unwrap();
    let code = code.split('<').next().unwrap().to_owned();
    assert_eq!(a.post("/انضم", &[("الرمز", "خطأ")]).status, 400);
    // كما يكتبه طالب بلوحة إنجليزية، وبينها فراغات.
    let western = |c: char| char::from(b'0' + (c as u32 - '٠' as u32) as u8);
    let spaced: String = code.chars().flat_map(|c| [western(c), ' ']).collect();
    let joined = a.post("/انضم", &[("الرمز", &spaced)]).text();
    assert!(joined.contains("انضممت إلى صف «التاسع أ»"), "{joined}");
    assert!(t.get("/صف/1").text().contains("ليلى"));
    let work = t.get("/صف/1/طالب/1/طباعة").text();
    assert!(
        work.contains("حلّه") && work.contains("مرحباً يا عالم"),
        "{work}"
    );
    let marks = t.get("/صف/1/علامات.csv");
    assert!(marks.header("content-type").starts_with("text/csv"));
    assert!(
        marks.text().contains("\"ليلى\",\"١\",\"٤\""),
        "{}",
        marks.text()
    );

    // لا يرى الصف إلا معلمته.
    for (who, status) in [(&mut a, 403), (&mut other, 404), (&mut b, 403)] {
        for url in ["/صف/1", "/صف/1/علامات.csv", "/صف/1/طالب/1/طباعة"] {
            let got = who.get(url);
            assert!(
                got.status == status && !got.text().contains("ليلى"),
                "{url}"
            );
        }
        assert_eq!(who.post("/صف/1/طالب/1/كلمة", &[]).status, status);
        assert_eq!(
            who.post("/صف/1/احذف", &[("الاسم", "التاسع أ")]).status,
            status
        );
    }
    // معلم انضم إلى صف غيره لا تُغيَّر كلمته من هناك.
    other.post("/انضم", &[("الرمز", &code)]);
    let theirs = t.get("/صف/1").text();
    let id = theirs.split("سامي").nth(1).unwrap();
    let id = id
        .split("/طالب/")
        .nth(1)
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    assert_eq!(t.post(&format!("/صف/1/طالب/{id}/كلمة"), &[]).status, 403);

    // كلمة جديدة من المعلمة: القديمة تبطل، والجهاز الذي كان داخلاً يخرج.
    let page = t.post("/صف/1/طالب/1/كلمة", &[]).text();
    let word = page.split("dir=\"ltr\">").nth(1).unwrap();
    let word = word.split('<').next().unwrap().to_owned();
    assert_eq!(a.get("/حسابي").status, 401);
    assert_eq!(
        b.post("/دخول", &[("الاسم", "ليلى"), ("الكلمة", "كلمة طويلة")])
            .status,
        400
    );
    // حلّ زائراً قبل أن يدخل: ينتقل حله إلى حسابه.
    let sum = "متغير الدفاتر = ٤\nمتغير الثمن = ٣\nاطبع(\"؟\")";
    hand_in(&mut b, "حساب", sum);
    to(
        &b.post("/دخول", &[("الاسم", "ليلى"), ("الكلمة", &word)]),
        "/",
    );
    let work = t.get("/صف/1/طالب/1/حساب").text();
    assert!(work.contains("لم يصل بعد"), "{work}");

    // المرشد بلا نموذج يفتح الكتاب، وما ليس JSON لا يوقفه.
    let (mut ask, _) = Line::socket(&s, "/اسأل/مضاعفة", "");
    ask.say(1, "{\"الشيفرة\": \"\", \"السؤال\": \"\"}".as_bytes());
    let (op, start) = ask.start();
    assert!(op == 1 && start.contains("\"بلا_نموذج\": true"), "{start}");
    let (mut ask, _) = Line::socket(&s, "/اسأل/مضاعفة", "");
    ask.say(1, b"[");
    assert!(ask.start().1.contains("خطأ"));

    // برنامج يفتح ملفاً يُمنع، والتشغيل على الخادم يجيب «اقرأ».
    let run = |who: &mut Browser, body: &str| who.go("POST", "/شغل", json, body.as_bytes()).text();
    let peek =
        "{\"الشيفرة\": \"استورد ملفات\\nاطبع(ملفات.قائمة_المجلد(\\\"/\\\"))\", \"الإدخال\": \"\"}";
    let text = run(&mut b, peek);
    assert!(
        text.contains("\"الناتج\": \"\"") && text.contains("الرسالة"),
        "{text}"
    );
    let ask = "{\"الشيفرة\": \"اطبع(عدد(اقرأ()) * ٢)\", \"الإدخال\": \"٢١\"}";
    assert!(run(&mut b, ask).contains("٤٢"));
    let long = format!("{{\"الشيفرة\": \"{}\"}}", "س".repeat(20_001));
    assert_eq!(
        b.go("POST", "/سلم/طباعة", json, long.as_bytes()).status,
        413
    );
    let evil = "Origin: https://evil.example\r\n";
    assert_eq!(b.go("POST", "/خروج", evil, b"").status, 403);

    // من حذف حسابه لا يبقى له شيء عند معلمته.
    assert_eq!(b.post("/حسابي/احذف", &[("الاسم", "غيرها")]).status, 400);
    to(&b.post("/حسابي/احذف", &[("الاسم", "ليلى")]), "/");
    assert!(!t.get("/صف/1").text().contains("ليلى"));
}
