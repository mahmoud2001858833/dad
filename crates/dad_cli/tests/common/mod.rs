//! تشغيل `dad` من الاختبارات بمهلة: ما يعلق يُقتل ويفشل باسمه، ولا يوقف الفحص كله ساعات.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// أطول بكثير من أبطأ برنامج اختبار، حتى على جهاز مشغول.
pub const LIMIT: Duration = Duration::from_secs(if cfg!(feature = "gc-stress") {
    300
} else {
    120
});

/// عملية لها مهلة. إن تُركت قبل أن تنتهي قُتلت.
pub struct Timed {
    child: Arc<Mutex<Child>>,
    /// إسقاطه يوقف الحارس.
    _finished: Sender<()>,
    late: Arc<Mutex<bool>>,
}

impl Timed {
    pub fn id(&self) -> u32 {
        self.child.lock().unwrap().id()
    }

    pub fn spawn(command: &mut Command, limit: Duration) -> (Timed, Child3) {
        let mut child = command.spawn().expect("تعذر تشغيل dad");
        let pipes = Child3 {
            input: child.stdin.take(),
            out: child.stdout.take(),
            err: child.stderr.take(),
        };
        let child = Arc::new(Mutex::new(child));
        let late = Arc::new(Mutex::new(false));
        let (finished, wait) = channel::<()>();
        let (c, l) = (child.clone(), late.clone());
        std::thread::spawn(move || {
            if wait.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                *l.lock().unwrap() = true;
                let _ = c.lock().unwrap().kill();
            }
        });
        let timed = Timed {
            child,
            _finished: finished,
            late,
        };
        (timed, pipes)
    }

    /// بعد أن يُغلق مخرجاه. لا ننتظر والقفل معنا، حتى يستطيع الحارس قتله.
    pub fn wait(&self) -> ExitStatus {
        loop {
            if let Some(s) = self.child.lock().unwrap().try_wait().expect("انتظار dad") {
                return s;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn late(&self) -> bool {
        *self.late.lock().unwrap()
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

pub struct Child3 {
    pub input: Option<std::process::ChildStdin>,
    pub out: Option<std::process::ChildStdout>,
    pub err: Option<std::process::ChildStderr>,
}

pub struct Ran {
    pub out: String,
    pub err: String,
    pub status: ExitStatus,
}

/// يشغّل الأمر حتى ينتهي، ويرجع ما كتبه.
pub fn finish(command: &mut Command, input: &str) -> Ran {
    finish_in(command, input, LIMIT)
}

pub fn finish_in(command: &mut Command, input: &str, limit: Duration) -> Ran {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (timed, mut pipes) = Timed::spawn(command, limit);
    // برنامج لا يقرأ الإدخال قد يغلقه قبل أن نكتب، وهذا مقبول.
    let _ = pipes
        .input
        .take()
        .map(|mut s| s.write_all(input.as_bytes()));
    let mut err = pipes.err.take().expect("stderr");
    let err = std::thread::spawn(move || {
        let mut all = vec![];
        let _ = err.read_to_end(&mut all);
        all
    });
    let mut out = vec![];
    let _ = pipes.out.take().expect("stdout").read_to_end(&mut out);
    let err = err.join().expect("stderr");
    let status = timed.wait();
    let text = |b| String::from_utf8(b).expect("ناتج ليس UTF-8");
    let (out, err) = (text(out), text(err));
    assert!(
        !timed.late(),
        "لم ينتهِ خلال {limit:?}: {command:?}\n{out}\n{err}"
    );
    Ran { out, err, status }
}

/// المسار الحقيقي كما تعرضه ضاد، بلا بادئة ويندوز.
pub fn real(p: impl AsRef<Path>) -> PathBuf {
    dad_host::fs::canonicalize(p).expect("مسار موجود")
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// يُكتب مباشرة لا بـ `eprintln!`، لأن `cargo test` يخفي ما تطبعه الاختبارات الناجحة.
pub fn skipped(what: &str) {
    let _ = writeln!(std::io::stderr(), "تُخطي: {what}");
}

/// بايثون التي ستجدها ضاد، أو None بعد أن نكتب أن الاختبار تُخطي.
pub fn python(test: &str) -> Option<String> {
    let mut all = vec!["python3".to_owned(), "python".to_owned()];
    all.splice(0..0, std::env::var("DAD_PYTHON"));
    let check = "import sys; sys.exit(0 if sys.version_info >= (3, 8) else 1)";
    let found = all.into_iter().find(|p| {
        let r = Command::new(p).args(["-c", check]).output();
        r.is_ok_and(|o| o.status.success())
    });
    if found.is_none() {
        let must = std::env::var("DAD_TEST_PYTHON").is_ok_and(|v| v == "required");
        assert!(!must, "بايثون 3.8 أو أحدث مطلوبة هنا، ولم توجد");
        skipped(&format!("{test} يحتاج بايثون 3.8 أو أحدث"));
    }
    found
}

/// مجلد مؤقت يُحذف في النهاية.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("dad-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("مجلد مؤقت");
        Scratch(real(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
