//! مدخلات فاسدة لكل ما يقرأ شيئاً من الخارج: لا انهيار، ولا رسالة تشير إلى خارج النص، وما قُبل يبقى
//! كما هو حين نكتبه ونقرؤه ثانية.
//!
//! `DAD_FUZZ` عدد المدخلات لكل هدف، و`DAD_SEED` أول بذرة. ما يفشل يُكتب في `tests/fuzz/<الهدف>/`،
//! ويُجرَّب من هناك في كل مرة بعد ذلك، فأضفه إلى git مع الإصلاح.

mod common;
#[path = "common/mutate.rs"]
mod mutate;

use common::{root, Scratch};
use dad_diagnostics::{render_all, Diagnostic, SimpleRenderer};
use dad_loader::{Loader, Shared};
use dad_project::{Lock, Manifest};
use dad_runtime::{Engine, Runtime, Stop};
use dad_span::{SourceMap, Span};
use mutate::Dice;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// نسخة الفحص بطيئة، والعدد الكامل في نسخة الإصدار.
const USUAL: u64 = if cfg!(feature = "gc-stress") {
    20
} else if cfg!(debug_assertions) {
    300
} else {
    5_000
};

fn number(name: &str, default: u64) -> u64 {
    let v = std::env::var(name).ok();
    v.and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// يحفظ المدخل إن انهار الفحص.
struct Case<'a> {
    target: &'a str,
    seed: Option<u64>,
    input: &'a [u8],
}

impl Drop for Case<'_> {
    fn drop(&mut self) {
        let (true, Some(seed)) = (std::thread::panicking(), self.seed) else {
            return;
        };
        let dir = root().join("tests/fuzz").join(self.target);
        let file = dir.join(format!("بذرة_{seed}.txt"));
        let kept = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, self.input));
        eprintln!(
            "الهدف {}، البذرة {seed}، حُفظ في {}: {kept:?}\n{}",
            self.target,
            file.display(),
            String::from_utf8_lossy(self.input)
        );
    }
}

/// كل ما حُفظ من قبل، ثم `share` من العدد المعتاد من المدخلات الجديدة.
fn fuzz(
    target: &'static str,
    share: u64,
    make: impl Fn(&mut Dice) -> Vec<u8> + Send + 'static,
    check: impl Fn(&[u8]) + Send + 'static,
) {
    let work = move || {
        let kept = std::fs::read_dir(root().join("tests/fuzz").join(target));
        for e in kept.into_iter().flatten() {
            let path = e.expect("ملف").path();
            println!("محفوظ: {}", path.display());
            check(&std::fs::read(path).expect("ملف"));
        }
        let first = number("DAD_SEED", 1);
        for seed in first..first + number("DAD_FUZZ", USUAL).div_ceil(share) {
            let input = make(&mut Dice(seed));
            let _case = Case {
                target,
                seed: Some(seed),
                input: &input,
            };
            check(&input);
        }
    };
    let worker = std::thread::Builder::new()
        .stack_size(dad_runtime::STACK_SIZE)
        .spawn(work);
    if let Err(e) = worker.expect("تعذر إنشاء خيط").join() {
        std::panic::resume_unwind(e);
    }
}

fn texts(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| (*s).to_owned()).collect()
}

fn blobs(all: &[&str]) -> Vec<Vec<u8>> {
    all.iter().map(|s| s.as_bytes().to_vec()).collect()
}

/// كل ملفات ضاد تحت هذه المجلدات.
fn programs(dirs: &[&str]) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).expect("مجلد") {
            let p = e.expect("ملف").path();
            match p.is_dir() {
                true => walk(&p, out),
                false if p.extension().is_some_and(|x| x == "dad") => out.push(p),
                false => {}
            }
        }
    }
    let mut files = vec![];
    for d in dirs {
        walk(&root().join(d), &mut files);
    }
    files.sort();
    let all = files.iter().filter_map(|p| std::fs::read_to_string(p).ok());
    // الملفات الكبيرة تبطئ كل محاولة ولا تزيد شيئاً.
    all.filter(|s| s.len() < 6_000).collect()
}

const WORDS: &[&str] = &[
    "دالة ",
    "صنف ",
    "إذا ",
    "وإلا",
    "انتهى\n",
    "لكل ",
    "طالما ",
    " في ",
    "حاول\n",
    "التقط ",
    "أخيراً\n",
    "أرجع ",
    "أنتج ",
    "طابق ",
    "حالة ",
    "مع ",
    " باسم ",
    "استورد ",
    "من ",
    "متغير ",
    "ثابت ",
    "ليس ",
    " و ",
    " أو ",
    " هو ",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "\"",
    "\"\"\"",
    "'",
    ":",
    "،",
    ",",
    "؛",
    "=",
    "=>",
    "**",
    "//",
    "...",
    "@",
    ".",
    "٠",
    "٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩",
    "١٫٥",
    "0x",
    "1e999",
    "#",
    "##",
    "\\",
    "\\u{",
    "\n",
    "\t",
    "\r\n",
    "\u{202e}",
    "\u{200f}",
    "ـ",
    "ً",
    "\u{0}",
    "🙂",
    "_",
];

#[derive(Clone, Default)]
struct Out(Rc<RefCell<Vec<u8>>>);

impl std::io::Write for Out {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn runtime(engine: &'static dyn Engine, out: &Out, args: Vec<String>) -> (Runtime, Loader) {
    let mut rt = Runtime::new(
        Box::new(out.clone()),
        Box::new(|_| Ok(0)),
        Default::default(),
        args,
        engine,
    );
    rt.max_calls = 100;
    let loader = Loader::new(rt.builtin_ids(), rt.install(dad_std::MODULES));
    (rt, loader)
}

fn shown(all: &[Diagnostic], sm: &SourceMap) -> String {
    // العرض يقطع النص عند الأماكن، فالمكان الخاطئ ينهار هنا.
    let _ = render_all(
        all,
        sm,
        &dad_diagnostics::FullRenderer { color: false },
        false,
    );
    render_all(all, sm, &SimpleRenderer, false)
}

/// المحلل، والمحمّل، والمنسّق، والنصائح، والأنواع، والمترجم مع مدققه، وعارض التعليمات.
#[test]
fn sources() {
    let all = programs(&[
        "tests/run",
        "tests/functions",
        "tests/classes",
        "tests/advanced",
        "examples",
    ]);
    fuzz(
        "شيفرة",
        1,
        move |d| mutate::text(d, &all, WORDS).into_bytes(),
        |input| {
            let src = String::from_utf8_lossy(input);
            let (mut rt, mut loader) = runtime(&dad_vm::VmEngine, &Out::default(), vec![]);
            let file = rt.sm.add("فاسد", src.as_ref());
            let mut shared = Shared {
                sm: &mut rt.sm,
                names: &mut rt.names,
            };
            let loaded = loader.load(&mut shared, file, None);
            shown(&loaded.diags, &rt.sm);
            let src = rt.sm.file(file).src.clone();
            if let Some(before) = dad_fmt::tree(&src) {
                let digits = dad_fmt::Options::default();
                let once = dad_fmt::format(&src, digits, &HashMap::new()).expect("صياغة صحيحة");
                assert_eq!(
                    Some(&before),
                    dad_fmt::tree(&once).as_ref(),
                    "تغيّر المعنى:\n{once}"
                );
            }
            if loaded.diags.iter().any(Diagnostic::is_error) {
                return;
            }
            let module = &loader.modules[loaded.id.0 as usize];
            let advice = dad_lint::lint(
                &dad_lint::File {
                    src: &src,
                    tokens: &loaded.tokens,
                    program: &module.program,
                    facts: &loaded.facts,
                    exports: &module.exports,
                    package: false,
                },
                &rt.sm,
                &rt.names,
            );
            shown(&advice, &rt.sm);
            let modules = loader.modules.iter().map(|m| dad_types::Module {
                name: m.name.clone(),
                program: (!m.native).then(|| m.program.clone()),
                broken: m.broken,
                standard: m.standard,
                exports: m.known_exports(),
            });
            let modules: Vec<_> = modules.collect();
            let methods = rt.builtin_methods().into_iter();
            let methods: Vec<_> = methods
                .map(|(ty, names)| dad_types::Methods { ty, names })
                .collect();
            let cx = dad_types::Context {
                sm: &rt.sm,
                names: &rt.names,
                modules: &modules,
                methods: &methods,
                errors: dad_runtime::HIERARCHY,
                returns: &Default::default(),
            };
            shown(&dad_types::check(loaded.id, &cx), &rt.sm);
            let at = Span::new(file, 0, 0);
            let code = dad_compiler::compile(
                &module.program,
                &module.name,
                at,
                &rt.names,
                200,
                dad_compiler::Mode::Normal,
            );
            code.each(&mut |c| {
                dad_bytecode::verify(c).expect("المدقق رفض ما كتبه المترجم");
            });
            dad_bytecode::disassemble(&code, &rt.sm, &rt.names, &rt.builtin_names());
        },
    );
}

enum Ended {
    /// رفضه الفحص قبل التشغيل.
    Rejected(String),
    /// بلغ حد الخطوات. عدّ المحركين لا يتطابق تماماً، فلا نقارن ناتجه.
    Long,
    /// ما طبعه ثم خطؤه.
    Said(String),
}

fn run(src: &str, engine: &'static dyn Engine, args: Vec<String>) -> Ended {
    let out = Out::default();
    let (mut rt, mut loader) = runtime(engine, &out, args);
    let file = rt.sm.add("برنامج", src);
    let mut shared = Shared {
        sm: &mut rt.sm,
        names: &mut rt.names,
    };
    let loaded = loader.load(&mut shared, file, None);
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return Ended::Rejected(shown(&loaded.diags, &rt.sm));
    }
    rt.take_modules(&loader.modules);
    rt.limit_steps(20_000);
    let error = match rt.run(loaded.id) {
        Ok(()) => String::new(),
        Err(Stop::Error(d)) => shown(&[*d], &rt.sm),
        Err(_) => "توقف".to_owned(),
    };
    if rt.exhausted().is_some() {
        return Ended::Long;
    }
    let printed = String::from_utf8_lossy(&out.0.borrow()).into_owned();
    Ended::Said(printed + &error)
}

/// برامج الاختبارات بعد إفسادها، بالمحركين. يكمل `fuzz_diff` الذي يكتب برامجه من الصفر.
#[test]
fn engines_agree() {
    let all = programs(&[
        "tests/run",
        "tests/functions",
        "tests/classes",
        "tests/data",
        "tests/exceptions",
    ]);
    // ما ينتظر أو يصل إلى الجهاز أو يعرض عنواناً في الذاكرة لا يُقارَن.
    let away = ["استورد", "اقرأ", "هوية", "الآلة الافتراضية فقط"];
    let quiet = move |s: &str| away.iter().all(|w| !s.contains(w));
    let all: Vec<_> = all.into_iter().filter(|s| quiet(s)).collect();
    assert!(all.len() > 50, "{}", all.len());
    fuzz(
        "محركان",
        2,
        move |d| mutate::text(d, &all, WORDS).into_bytes(),
        move |input| {
            let src = String::from_utf8_lossy(input);
            if !quiet(&src) || src.contains("أنتج") || src.contains("طابق") {
                return;
            }
            let vm = run(&src, &dad_vm::VmEngine, vec![]);
            let tree = run(&src, &dad_interp::TreeEngine, vec![]);
            if let (Ended::Said(vm), Ended::Said(tree)) = (vm, tree) {
                assert_eq!(tree, vm, "الشجري ثم الآلة");
            }
        },
    );
}

/// ملفات المشروع: ضاد.toml وضاد.lock. وما قُبل من القفل يُكتب ويُقرأ كما هو.
#[test]
fn project_files() {
    let all = texts(&[
        "[مشروع]\nالاسم = \"تجربة\"\nالإصدار = \"1.2.3\"\nضاد = \">=0.1\"\n\n[اعتماديات]\nحروف = \"^1.0\"\nأرقام = { مسار = \"../أرقام\" }\nنص = { git = \"https://example.com/a.git\", وسم = \"v1\" }\n\n[بايثون]\nnumpy = \">=1.20\"\n",
        "نسخة = 1\n\n[[حزمة]]\nالاسم = \"حروف\"\nالإصدار = \"1.0.0\"\nمسار = \"../حروف\"\nبصمة = \"sha256:00\"\nاعتماديات = [\"أرقام\"]\n\n[[حزمة]]\nالاسم = \"أرقام\"\nالإصدار = \"2.1.0\"\ngit = \"https://example.com/a.git\"\nطلب = \"وسم:v1\"\nإيداع = \"0123456789abcdef0123456789abcdef01234567\"\nبصمة = \"sha256:11\"\n\n[بايثون]\nnumpy = \"2.0.0\"\n",
    ]);
    const PARTS: &[&str] = &[
        "[",
        "]",
        "[[",
        "{",
        "}",
        "\"",
        "\"\"\"",
        "'",
        "=",
        ",",
        "،",
        "\n",
        "#",
        "\\",
        "\\u",
        "1.0.0",
        "^",
        "*",
        ">=",
        "../",
        "/",
        "C:\\",
        "\u{0}",
        "٣",
        "صح",
        "\u{202e}",
        "99999999999999999999",
    ];
    fuzz(
        "مشروع",
        1,
        move |d| mutate::text(d, &all, PARTS).into_bytes(),
        |input| {
            let src = String::from_utf8_lossy(input);
            let mut sm = SourceMap::new();
            let file = sm.add("ضاد.toml", src.as_ref());
            let src = sm.file(file).src.clone();
            if let Err(d) = Manifest::read(&src, file) {
                shown(&[*d], &sm);
            }
            match Lock::read(&src, file) {
                Err(d) => drop(shown(&[*d], &sm)),
                Ok(lock) => {
                    let once = lock.write();
                    let again = Lock::read(&once, file).expect("ما كتبناه لا يُقرأ");
                    assert_eq!(once, again.write());
                }
            }
        },
    );
}

fn quiet(e: Ended) {
    match e {
        Ended::Rejected(why) => panic!("برنامج الاختبار نفسه خاطئ:\n{why}"),
        Ended::Said(said) => assert_eq!(said, ""),
        Ended::Long => {}
    }
}

/// يشغّل برنامج ضاد ومعامله المدخل الفاسد. لا يطبع إلا إن وجد خللاً، ولا يخرج منه خطأ.
fn library(code: &'static str) -> impl Fn(&[u8]) + Send + 'static {
    move |input| {
        let text = String::from_utf8_lossy(input).into_owned();
        quiet(run(code, &dad_vm::VmEngine, vec![text]));
    }
}

#[test]
fn json() {
    let all = texts(&[
        r#"{"الاسم": "سارة", "العمر": 30, "درجات": [1, 2.5, -3e10], "نشط": true, "لا": null}"#,
        r#"[[], {}, "", "\u0633\ud83d\ude42\n", 0, -0.0, 1e308, 123456789012345678901234567890]"#,
    ]);
    const PARTS: &[&str] = &[
        "{",
        "}",
        "[",
        "]",
        "\"",
        ":",
        ",",
        "\\",
        "\\u",
        "\\ud83d",
        "1e999",
        "-",
        "0",
        ".",
        "null",
        "tru",
        "[[[[[[[[[[[[[[[[",
        "NaN",
        " ",
        "\u{feff}",
        "\u{0}",
        "٣",
    ];
    fuzz(
        "json",
        2,
        move |d| mutate::text(d, &all, PARTS).into_bytes(),
        library(
            "استورد json
من نظام استورد معاملات
حاول
    متغير القيمة = json.حلل(معاملات[٠])
    متغير مرة = json.حول_لنص(القيمة)
    إذا json.حول_لنص(json.حلل(مرة)) != مرة
        اطبع(\"تغير\"، مرة)
    انتهى
التقط (خطأ_قيمة، خطأ_نوع)
    تجاوز
انتهى
",
        ),
    );
}

#[test]
fn csv() {
    let all = texts(&[
        "الاسم,العمر\nسارة,٣٠\n\"خالد، الكبير\",\"قال \"\"نعم\"\"\"\n",
        "أ;ب\r\n1;\"سطر\nثان\"\r\n;\r\n",
        "أ\tب\n\n١\t٢\n",
    ]);
    const PARTS: &[&str] = &[
        "\"", "\"\"", ",", "،", ";", "\t", "\r", "\n", "\r\n", " ", "\u{feff}", "'",
    ];
    fuzz(
        "csv",
        2,
        move |d| mutate::text(d, &all, PARTS).into_bytes(),
        library(
            "استورد csv
من نظام استورد معاملات
حاول
    متغير الصفوف = csv.حلل(معاملات[٠]، \",\")
    إذا csv.حلل(csv.حول_لنص(الصفوف)، \",\") != الصفوف
        اطبع(\"تغير\"، الصفوف)
    انتهى
    csv.حلل(معاملات[٠])
    csv.حلل_قواميس(معاملات[٠])
التقط (خطأ_قيمة، خطأ_نوع)
    تجاوز
انتهى
",
        ),
    );
}

#[test]
fn dates() {
    let all = texts(&[
        "2024-02-29",
        "2024-02-29T23:59:59+03:00",
        "٢٠٢٤/٢/٢٩ ١٣:٠٥",
        "1999-12-31T00:00:00.123456Z",
        "الخميس ٢٩ فبراير ٢٠٢٤",
    ]);
    const PARTS: &[&str] = &[
        "-",
        ":",
        "/",
        "T",
        "Z",
        "+",
        "٠",
        "9999",
        "0000",
        "-1",
        "13",
        "60",
        "24",
        " ",
        ".",
        "٫",
        "فبراير",
        "99999999999999999999",
        "+99:99",
    ];
    fuzz(
        "تاريخ",
        2,
        move |d| mutate::text(d, &all, PARTS).into_bytes(),
        library(
            "استورد تاريخ
من نظام استورد معاملات
حاول
    متغير اليوم = تاريخ.حلل(معاملات[٠])
    إذا تاريخ.حلل(اليوم.نص_دولي()) != اليوم
        اطبع(\"تغير\"، اليوم)
    انتهى
    نص(اليوم)
    اليوم.هجري()
التقط (خطأ_قيمة، خطأ_نوع)
    تجاوز
انتهى
",
        ),
    );
}

#[test]
fn patterns() {
    let all = texts(&[
        r"(\d+)-(\w+)",
        r"^(?P<الاسم>[أ-ي]+)\s*(?:،|,)\s*(?P<رقم>[٠-٩]+)$",
        r"(a|b)*c{2,5}?[^x-z]\b",
        r"(?i)س.*?[[:alpha:]]\p{Arabic}+",
    ]);
    const PARTS: &[&str] = &[
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        "*",
        "+",
        "?",
        "|",
        "\\",
        "^",
        "$",
        ".",
        "{9999}",
        "{1,99999999}",
        "(?",
        "(?<",
        "\\p{",
        "\\1",
        "-",
        "((((((((((",
        "[^",
        "$1",
        "${",
    ];
    fuzz(
        "تعابير",
        2,
        move |d| mutate::text(d, &all, PARTS).into_bytes(),
        library(
            "استورد تعابير
من نظام استورد معاملات
متغير النص = \"سارة، ٣٠ - aabcc 12-xy\" * ٢٠
حاول
    لكل م في تعابير.ابحث_الكل(معاملات[٠]، النص)
        إذا النص[م.البداية():م.النهاية()] != م.النص()
            اطبع(\"مكان خاطئ\"، م)
        انتهى
    انتهى
    تعابير.قسم(معاملات[٠]، النص)
    تعابير.استبدل(معاملات[٠]، النص، معاملات[٠])
    إذا تعابير.ابحث(تعابير.حرفي(معاملات[٠])، معاملات[٠]) هو عدم
        اطبع(\"الحرفي لا يجد نفسه\")
    انتهى
التقط (خطأ_قيمة، خطأ_نوع)
    تجاوز
انتهى
",
        ),
    );
}

fn archives() -> Vec<Vec<u8>> {
    let mut one = dad_pkg::Tree::default();
    one.add("ضاد.toml", b"[\xd9\x85]".to_vec()).expect("ملف");
    one.add("م/أ.dad", vec![b'x'; 3000]).expect("ملف");
    let mut two = dad_pkg::Tree::default();
    two.add("a.txt", b"hello".to_vec()).expect("ملف");
    let mut all = vec![one.to_zip().expect("أرشيف"), two.to_zip().expect("أرشيف")];
    // اسم بالطول نفسه يصعد من المجلد، فيبقى الأرشيف صالحاً.
    let mut up = all[1].clone();
    for i in 0..up.len() - 5 {
        if up[i..].starts_with(b"a.txt") {
            up[i..i + 5].copy_from_slice(b"../xt");
        }
    }
    all.push(up);
    all
}

/// حزمة من المستودع العام: كل اسم قُبل يبقى داخل المجلد.
#[test]
fn package_archives() {
    let all = archives();
    fuzz(
        "حزمة",
        1,
        move |d| mutate::bytes(d, &all),
        |input| {
            if let Ok(tree) = dad_pkg::Tree::from_zip(input) {
                for (name, _) in tree.files() {
                    let inside = Path::new(name).components();
                    let plain = |c| matches!(c, std::path::Component::Normal(_));
                    assert!(
                        inside.clone().count() > 0 && { inside }.all(plain),
                        "{name}"
                    );
                }
                let again = dad_pkg::Tree::from_zip(&tree.to_zip().expect("ضغط")).expect("فك");
                assert_eq!(tree.hash(), again.hash());
            }
        },
    );
}

/// `ضغط` في المكتبة: لا يُكتب شيء خارج مجلد الفك.
#[test]
fn library_archives() {
    let all = archives();
    let scratch = Scratch::new("fuzz-zip");
    let dir = scratch.0.clone();
    fuzz(
        "ضغط",
        4,
        move |d| mutate::bytes(d, &all),
        move |input| {
            let (zip, deep) = (dir.join("م.zip"), dir.join("أ/ب"));
            std::fs::write(&zip, input).expect("ملف");
            std::fs::create_dir_all(&deep).expect("مجلد");
            let code = "استورد ضغط
من نظام استورد معاملات
لكل عمل في [ضغط.قائمة_zip، ضغط.فك_gzip]
    حاول
        عمل(معاملات[٠])
    التقط (خطأ_قيمة، خطأ_نوع، خطأ_نظام)
        تجاوز
    انتهى
انتهى
حاول
    ضغط.فك_zip(معاملات[٠]، معاملات[١])
التقط (خطأ_قيمة، خطأ_نوع، خطأ_نظام)
    تجاوز
انتهى
";
            let text = |p: &Path| p.display().to_string();
            let args = vec![text(&zip), text(&deep)];
            quiet(run(code, &dad_vm::VmEngine, args));
            let names = |p: &Path| {
                let all = std::fs::read_dir(p).expect("مجلد");
                let mut all: Vec<_> = all.map(|e| e.expect("ملف").file_name()).collect();
                all.sort();
                all
            };
            assert_eq!(names(&dir.join("أ")), ["ب"], "كُتب خارج المجلد");
            assert_eq!(names(&dir).len(), 2, "كُتب خارج المجلد");
            std::fs::remove_dir_all(dir.join("أ")).expect("حذف");
        },
    );
    drop(scratch);
}

/// المدقق أمام بايتات فاسدة: يرفض أو يقبل، ولا ينهار. ما يقبله يُعرض.
#[test]
fn bytecode() {
    let src = "دالة ف(أ، ب = ٢)\n    حاول\n        لكل س في [أ، ب]\n            أرجع س + ١\n        انتهى\n    التقط خطأ_نوع باسم خ\n        اطبع(خ)\n    أخيراً\n        أ = {\"س\": أ}\n    انتهى\n    أرجع دالة() => أ\nانتهى\nاطبع(ف(١، ب=٣))\n";
    let make = move |d: &mut Dice| {
        let seed = d.next();
        seed.to_le_bytes().to_vec()
    };
    fuzz("بايتكود", 1, make, move |input| {
        let (mut rt, mut loader) = runtime(&dad_vm::VmEngine, &Out::default(), vec![]);
        let file = rt.sm.add("برنامج", src);
        let mut shared = Shared {
            sm: &mut rt.sm,
            names: &mut rt.names,
        };
        let loaded = loader.load(&mut shared, file, None);
        assert!(loaded.diags.is_empty(), "{}", shown(&loaded.diags, &rt.sm));
        let module = &loader.modules[loaded.id.0 as usize];
        let at = Span::new(file, 0, 0);
        let mut code = dad_compiler::compile(
            &module.program,
            &module.name,
            at,
            &rt.names,
            200,
            dad_compiler::Mode::Normal,
        );
        let mut d = Dice(input.iter().fold(0, |a, b| a << 8 | u64::from(*b)));
        let whole = std::mem::take(&mut code.code);
        code.code = mutate::bytes(&mut d, &[whole]);
        for f in &mut code.functions {
            f.code = mutate::bytes(&mut d, &[std::mem::take(&mut f.code)]);
        }
        let mut fine = true;
        code.each(&mut |c| fine &= dad_bytecode::verify(c).is_ok());
        if fine {
            dad_bytecode::disassemble(&code, &rt.sm, &rt.names, &rt.builtin_names());
        }
    });
}

#[test]
fn blobs_are_deterministic() {
    let all = blobs(&["مرحبا", "abc"]);
    let once = mutate::bytes(&mut Dice(7), &all);
    assert_eq!(once, mutate::bytes(&mut Dice(7), &all));
}
