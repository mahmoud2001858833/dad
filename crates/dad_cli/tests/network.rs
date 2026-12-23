//! خادم وعميل مكتوبان بضاد، كل واحد في عملية، على هذا الجهاز وحده.

mod common;

use common::{Timed, LIMIT};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdout, Command, Stdio};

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
        command
            .arg(root().join(file))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (child, pipes) = Timed::spawn(&mut command, LIMIT);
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
    assert_eq!(
        errors,
        "خطأ أثناء الرد على GET /خطأ: خطأ_قسمة_على_صفر: قسمة على صفر\n"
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
    assert_eq!(got, want.trim_end());
    // مع gc-stress يستغرق تجهيز الطلبات أطول من الرد عليها، فيجتمع منها أقل.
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

/// نص أكبر من ذاكرة المقبس على أي نظام، في الاتجاهين، والطرف الآخر يتأخر في القراءة.
#[test]
fn big_texts_cross_whole() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let other = std::thread::spawn(move || {
        let (mut c, _) = listener.accept().unwrap();
        c.set_read_timeout(Some(LIMIT)).unwrap();
        // حتى تمتلئ ذاكرة المرسل ويضطر إلى الانتظار.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut all = vec![0; 6_000_000];
        c.read_exact(&mut all).unwrap();
        c.write_all(&all).unwrap();
        all
    });
    let got = client("tests/network/نص_كبير.dad", &port);
    assert_eq!(got, "صح\n");
    assert!(other.join().unwrap() == "ضاد".repeat(1_000_000).as_bytes());
}
