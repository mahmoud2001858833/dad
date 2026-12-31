//! نسخة المتصفح على الجهاز: الاختبارات الذهبية نفسها، في الذاكرة وبلا نظام تشغيل.

use dad_host::{fs, Reply, Request, Trouble, Web};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// صفحة مزيفة: ساعتها تتقدم حين ننام، فلا ينتظر الاختبار.
#[derive(Default)]
struct Page {
    now: Cell<Duration>,
    errors: RefCell<String>,
    asked: RefCell<Vec<String>>,
}

impl Web for Page {
    fn clock(&self) -> Duration {
        self.now.set(self.now.get() + Duration::from_micros(1));
        self.now.get()
    }
    fn wall(&self) -> f64 {
        1_790_000_000.0 + self.clock().as_secs_f64()
    }
    fn sleep(&self, d: Duration) {
        self.now.set(self.now.get() + d);
    }
    fn seed(&self) -> u64 {
        7
    }
    fn error(&self, text: &str) {
        self.errors.borrow_mut().push_str(text);
    }
    fn fetch(&self, r: Request) -> Result<Reply, Trouble> {
        self.asked
            .borrow_mut()
            .push(format!("{} {}", r.method, r.url));
        if r.url.contains("closed") {
            return Err(Trouble::Failed("CORS".into()));
        }
        Ok(Reply {
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            body: r#"{"الاسم": "سلمى"}"#.into(),
        })
    }
}

#[derive(Clone, Default)]
struct Out(Rc<RefCell<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Ran {
    out: String,
    err: String,
    code: i32,
    page: Rc<Page>,
}

/// الآلة تحتاج مكدساً كبيراً، وكل خيط له كومته وقرصه، كما أن كل Worker له ذاكرته.
fn fresh<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(dad_runtime::STACK_SIZE)
        .spawn(f)
        .expect("خيط")
        .join()
        .expect("انهار البرنامج")
}

fn run(file: &str, input: &str) -> Ran {
    let page = Rc::new(Page::default());
    dad_host::install(page.clone());
    let out = Out::default();
    let mut lines: Vec<String> = input
        .split_inclusive('\n')
        .rev()
        .map(str::to_owned)
        .collect();
    let read = Box::new(move |to: &mut String| {
        let line = lines.pop().unwrap_or_default();
        to.push_str(&line);
        Ok(line.len())
    });
    let code = dad_wasm::run(file, vec![], Box::new(out.clone()), read);
    let text = String::from_utf8(out.0.borrow().clone()).expect("UTF-8");
    let err = page.errors.borrow().clone();
    Ran {
        out: text,
        err,
        code,
        page,
    }
}

fn code(src: &str, input: &'static str) -> (String, String, i32, Vec<String>) {
    let src = src.to_owned();
    fresh(move || {
        dad_wasm::put("برنامج.dad", src.as_bytes()).expect("كتابة");
        let r = run("برنامج.dad", input);
        let asked = r.page.asked.borrow().clone();
        (r.out, r.err, r.code, asked)
    })
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn programs(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir)
        .expect("مجلد")
        .flatten()
        .map(|e| e.path());
    let mut all: Vec<_> = all
        .filter(|p| p.extension().is_some_and(|x| x == "dad"))
        .collect();
    all.sort();
    all
}

/// (الاسم، المتوقع، الموجود) لكل برنامج في المجلد.
fn golden(dir: &str, expected: &str, ending: &str, skip: &[&str]) {
    let temp = dir.contains("stdlib");
    let (dir, expected) = (root().join(dir), root().join(expected));
    let mut wrong = String::new();
    let mut count = 0;
    for p in programs(&dir) {
        let name = p.file_name().expect("اسم").to_string_lossy().into_owned();
        let stem = name.trim_end_matches(".dad").to_owned();
        if skip.contains(&stem.as_str()) {
            continue;
        }
        let read = |e: &str| std::fs::read_to_string(expected.join(format!("{stem}.{e}")));
        let (Ok(want), input) = (read(ending), read("in").unwrap_or_default()) else {
            continue;
        };
        let src = std::fs::read(&p).expect("ملف");
        let (out, err) = fresh(move || {
            dad_wasm::put(&name, &src).expect("كتابة");
            // الاختبارات تعمل من مجلد مؤقت، كما في اختبارات الجهاز.
            let work = "/مؤقت/عمل";
            fs::create_dir_all(work).expect("مجلد");
            let r = if temp {
                dad_host::env::set_current_dir(Path::new(work)).expect("دخول");
                run(&format!("/مشروع/{name}"), &input)
            } else {
                run(&name, &input)
            };
            let clean = |t: String| t.replace(work, "<المؤقت>").replace("/مشروع/", "");
            (clean(r.out), clean(r.err))
        });
        let got = match (out.is_empty(), err.is_empty()) {
            (_, true) => out,
            (true, _) => err,
            _ => format!("{out}--- ثم الخطأ ---\n{err}"),
        };
        count += 1;
        if got != want {
            wrong += &format!("✗ {stem}\n--- المتوقع\n{want}\n--- الموجود\n{got}\n");
        }
    }
    assert!(count > 3, "{count}");
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn the_language_is_the_same() {
    for d in ["functions", "data", "exceptions", "classes", "advanced"] {
        golden(
            &format!("tests/{d}/run"),
            &format!("tests/{d}/run"),
            "out",
            &[],
        );
        golden(
            &format!("tests/{d}/errors"),
            &format!("tests/{d}/errors"),
            "err",
            &[],
        );
    }
    golden("tests/run", "tests/run", "out", &[]);
    golden("tests/errors", "tests/errors", "err", &[]);
}

#[test]
fn the_examples_work() {
    golden("examples", "tests/examples", "out", &[]);
}

#[test]
fn the_library_works() {
    golden(
        "tests/stdlib/run",
        "tests/stdlib/run",
        "out",
        &[
            "وحدة_توازي",
            "وحدة_شبكة",
            "وحدة_تسلسلي",
            "وحدة_كاميرا",
            "وحدة_نظام",
            "وحدة_قاعدة_بيانات",
            "وحدة_أمان",
        ],
    );
    golden(
        "examples/stdlib",
        "tests/examples/stdlib",
        "out",
        &[
            "مثال_توازي",
            "مثال_شبكة",
            "مثال_http",
            "مثال_قاعدة_بيانات",
            "مثال_أمان",
            // يشغّل أمراً آخر، وساعة الصفحة المزيفة لا تقيس السرعة.
            "مثال_نظام",
            "مثال_وقت",
        ],
    );
    golden(
        "tests/stdlib/errors",
        "tests/stdlib/errors",
        "err",
        &["رفض_الاتصال"],
    );
}

#[test]
fn programs_have_files_and_folders() {
    let (out, err, code, _) = code(
        "استورد ملفات\nملفات.أنشئ_مجلد(\"أ/ب\")\nملفات.اكتب_نص(\"أ/ب/ج.txt\"، \"سلام\\n\")\nملفات.أضف_نص(\"أ/ب/ج.txt\"، \"وداع\")\nاطبع(ملفات.اقرأ_أسطر(\"أ/ب/ج.txt\"))\nاطبع(ملفات.قائمة_المجلد(\".\"))\n",
        "",
    );
    assert_eq!(err, "");
    assert_eq!(out, "[\"سلام\"، \"وداع\"]\n[\"أ\"، \"برنامج.dad\"]\n");
    assert_eq!(code, 0);
}

#[test]
fn programs_import_their_other_files() {
    let out = fresh(|| {
        dad_wasm::put(
            "مشروع/أدوات.dad",
            "دالة ضاعف(س)\n    أرجع س * ٢\nانتهى\n".as_bytes(),
        )
        .expect("كتابة");
        dad_wasm::put(
            "مشروع/رئيسي.dad",
            "من أدوات استورد ضاعف\nاطبع(ضاعف(٤))\n".as_bytes(),
        )
        .expect("كتابة");
        let r = run("مشروع/رئيسي.dad", "");
        r.out + &r.err
    });
    assert_eq!(out, "٨\n");
}

#[test]
fn sleeping_and_tasks_use_the_page_clock() {
    let src = "استورد متزامن\nاستورد وقت\nغير_متزامن دالة عمل(اسم، مدة)\n    انتظر متزامن.نم(مدة)\n    اطبع(اسم)\nانتهى\nغير_متزامن دالة رئيسي()\n    انتظر متزامن.اجمع(عمل(\"بطيء\"، ٥٠)، عمل(\"سريع\"، ٢٠))\nانتهى\nمتغير بداية = وقت.العداد()\nمتزامن.شغّل(رئيسي())\nوقت.نم(١٠)\nاطبع(صحيح((وقت.العداد() - بداية) + ٠٫٥))\n";
    let real = std::time::Instant::now();
    let (out, err, ..) = code(src, "");
    assert_eq!((out.as_str(), err.as_str()), ("سريع\nبطيء\n٦٠\n", ""));
    assert!(real.elapsed() < Duration::from_secs(10));
}

#[test]
fn requests_go_through_the_page() {
    let src = "استورد http\nمتغير رد = http.احصل(\"https://example.com/س\")\nاطبع(رد.json()[\"الاسم\"])\nhttp.احصل(\"https://closed.example\")\n";
    let (out, err, code, asked) = code(src, "");
    assert_eq!(out, "سلمى\n", "{err}");
    assert!(err.contains("ض٠٥٠٤") && err.contains("CORS"), "{err}");
    assert_eq!(code, 1);
    assert_eq!(asked[0], "GET https://example.com/%D8%B3");
}

#[test]
fn what_needs_a_device_says_so() {
    for src in [
        "استورد نظام\nنظام.شغّل_أمر([\"ls\"])\n",
        "استورد شبكة\nشبكة.اتصل(\"127.0.0.1\"، ٨٠)\n",
        "استورد شبكة\nشبكة.استمع(٨٠٨٠)\n",
        "استورد تسلسلي\nتسلسلي.المنافذ()\n",
        "استورد توازي\nمع توازي.مجمع_عمال(٢) باسم م\n    تجاوز\nانتهى\n",
        "استورد قاعدة_بيانات\nقاعدة_بيانات.في_الذاكرة()\n",
        "استورد أمان\nأمان.بصمة_كلمة_سر(\"سر\")\n",
        "استورد http\nhttp.خادم(٠).شغل()\n",
    ] {
        let (out, err, code, _) = code(src, "");
        assert!(err.contains("[ض٠٥٠٦]"), "{src}\n{out}{err}");
        assert_eq!(code, 1);
    }
}

#[test]
fn input_ends_politely() {
    let (_, err, ..) = code("اطبع(اقرأ(\"الاسم: \"))\nاقرأ()\n", "سلمى\n");
    assert!(err.contains("[ض٠٤١٢]"), "{err}");
}

#[test]
fn questions_about_code() {
    fresh(|| {
        assert_eq!(dad_wasm::check("اطبع(١)\n"), "[]");
        assert!(dad_wasm::check("اطبع(س)\n").contains("ض٠٣٠١"));
        assert_eq!(
            dad_wasm::format("متغير س=1").as_deref(),
            Some("متغير س = ١\n")
        );
        assert_eq!(dad_wasm::format("إذا ("), None);
        // المكان بعد رمز تعبيري، وهو وحدتان في JavaScript.
        let code = "اطبع(\"😀\")؛ أطب";
        let code = code.replace('؛', "\n");
        let end = code.encode_utf16().count();
        let found = dad_wasm::completions(&code, end);
        assert_eq!(found["items"][0]["label"], "اطبع");
        assert_eq!(found["from"], end - 3);
        assert!(dad_wasm::about(&code, 1).is_some_and(|t| t.contains("تطبع القيم")));
    });
}

/// كل ملف في مجلد وفي ما تحته.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut all = vec![];
    for e in std::fs::read_dir(dir).expect("مجلد").flatten() {
        let path = e.path();
        if path.is_dir() {
            all.extend(sources(&path));
        } else {
            all.push(path);
        }
    }
    all
}

#[test]
fn nothing_reaches_the_device() {
    fresh(|| {
        dad_wasm::put("أ.txt", b"1").expect("كتابة");
        assert!(fs::is_file(Path::new("/مشروع/أ.txt")));
        assert!(!Path::new("/مشروع/أ.txt").exists());
    });
    // ساعة Rust وخيوطها تنهار في المتصفح أو لا تعمل، فلا نستعملها مباشرة.
    let allowed = [
        "background.rs",
        "parallel.rs",
        "link.rs",
        "python.rs",
        "net.rs",
        "system.rs",
        "http.rs",
        "serial.rs",
        "server.rs", // هذه لا تُترجم في المتصفح
        "password.rs",
        "reload.rs",
        "socket.rs",
        "tests.rs",       // اختبارات الحزمة نفسها، لا تُترجم مع البرنامج
        "tensor_math.rs", // خيوطه للعمل الكبير، ومع web يعمل في خيط واحد
    ];
    for c in [
        "runtime", "std", "vm", "loader", "lsp", "compiler", "lexer", "parser", "resolver",
    ] {
        let dir = root().join(format!("crates/dad_{c}/src"));
        for path in sources(&dir) {
            let text = std::fs::read_to_string(&path).expect("ملف");
            let name = path
                .file_name()
                .expect("اسم")
                .to_string_lossy()
                .into_owned();
            let clock = [
                "Instant::now()",
                "SystemTime::now",
                "std::thread::",
                "std::fs::",
                "std::env::v",
                // تتجاوز الوضع المعزول.
                " File::open(",
                " File::create(",
                "OpenOptions",
            ];
            for bad in clock {
                let own = bad == "Instant::now()" && text.contains("dad_host::time");
                let ok = !text.contains(bad) || own || allowed.contains(&name.as_str());
                assert!(ok, "{name}: {bad}");
            }
        }
    }
}
