//! الاختبارات الذهبية: برنامج `.dad` بجانبه الناتج المتوقع، ونشغّل الأمر `dad` الحقيقي ونقارن.
//!
//! - tests/lexer    `dad tokens`  والناتج في .tokens
//! - tests/parser   `dad ast`     والناتج في .ast
//! - tests/dis      `dad dis`     والتعليمات في .dis
//! - tests/run      `dad run`     والناتج في .out، والإدخال اختيارياً في .in
//! - tests/errors   `dad run`     ورسالة الخطأ في .err (ومعها .simple و.json إن وُجدا)
//! - tests/{functions,data,exceptions,classes,advanced}  مجلدا run وerrors لكل موضوع
//! - tests/lint     `dad lint`    والنصائح في .lint
//! - tests/fmt      `dad fmt`     والشكل القياسي في .منسق
//! - tests/modules  مشاريع من عدة ملفات
//! - tests/stdlib   وحدات المكتبة، في مجلد مؤقت
//! - examples       `dad run`     والناتج في tests/examples
//!
//! DAD_BLESS=1 يحدّث الملفات المتوقعة. راجع الفرق قبل اعتماده.
//! DAD_TEST=كلمة يشغّل ما يحتوي اسمه على الكلمة فقط.

mod common;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Ran {
    out: String,
    err: String,
    ok: bool,
    code: i32,
}

/// يعمل من مجلد الاختبار نفسه حتى لا تظهر مسارات الجهاز في الرسائل.
fn dad(dir: &Path, args: &[&str], input: &str) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command
        .args(args)
        .current_dir(dir)
        .env_remove("DAD_ERROR_FORMAT")
        .env_remove("DAD_REGISTRY");
    let r = common::finish(&mut command, input);
    Ran {
        out: r.out,
        err: r.err,
        ok: r.status.success(),
        code: r.status.code().unwrap_or(-1),
    }
}

/// مسارات ويندوز بشرطة أخرى، ومضاعفة داخل النصوص. لا فرق غيرها.
fn slashes(text: &str) -> String {
    if cfg!(windows) {
        text.replace("\\\\", "/").replace('\\', "/")
    } else {
        text.to_owned()
    }
}

/// الفرق سطراً سطراً حول أول اختلاف.
fn diff(want: &str, got: &str) -> String {
    let (w, g): (Vec<_>, Vec<_>) = (want.lines().collect(), got.lines().collect());
    let first = w.iter().zip(&g).take_while(|(a, b)| a == b).count();
    let mut s = String::new();
    for l in &w[first.saturating_sub(2)..first] {
        let _ = writeln!(s, "    {l}");
    }
    for l in w.iter().skip(first).take(8) {
        let _ = writeln!(s, "  - {l}");
    }
    for l in g.iter().skip(first).take(8) {
        let _ = writeln!(s, "  + {l}");
    }
    if s.is_empty() || w == g {
        s.push_str("  (الفرق في المسافات أو نهاية الملف)\n");
    }
    s
}

/// يشغّل البرنامج بالآلة الافتراضية ثم بالمفسّر الشجري، ويجب ألا يختلفا في حرف.
///
/// الحد الأقصى للتداخل واحد للطريقتين، لأن رسالته تذكره.
fn run_both(dir: &Path, args: &[&str], input: &str, s: &mut Suite) -> Ran {
    let with = |engine: &str| {
        let mut all = vec!["run", "--max-depth", "10000", "--interp", engine];
        all.extend_from_slice(args);
        dad(dir, &all, input)
    };
    let (vm, tree) = (with("vm"), with("tree"));
    // ما يتجاوز النواة يرفضه المفسّر الشجري قبل أن يبدأ. الملف يصرّح بذلك في أوله.
    let last = args.last().copied().unwrap_or_default();
    let src = std::fs::read_to_string(dir.join(last)).unwrap_or_default();
    let refused = tree.out.is_empty() && tree.err.contains("[ض٠٢١٥]");
    if vm_only(&src) || args.first() == Some(&"-c") && refused {
        if !refused && vm.out == tree.out {
            s.fail(last, "  المحركان متفقان، فاحذف منه «# للآلة الافتراضية فقط»");
        }
        return vm;
    }
    let shown = |r: &Ran| format!("{}--- {}\n{}", r.out, r.code, r.err);
    if shown(&vm) != shown(&tree) {
        let why = format!(
            "  - المفسّر الشجري، + الآلة الافتراضية\n{}",
            diff(&shown(&tree), &shown(&vm))
        );
        s.fail(&args.join(" "), &why);
    }
    vm
}

#[derive(Default)]
struct Suite {
    count: usize,
    failures: String,
}

impl Suite {
    fn fail(&mut self, name: &str, why: &str) {
        let _ = writeln!(self.failures, "✗ {name}\n{why}");
    }

    fn compare(&mut self, name: &str, expected: &Path, got: &str) {
        self.count += 1;
        if std::env::var_os("DAD_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(expected, got).expect("تعذرت كتابة الملف المتوقع");
            return;
        }
        match std::fs::read_to_string(expected) {
            Ok(want) if slashes(&want) == slashes(got) => {}
            Ok(want) => self.fail(name, &diff(&want, got)),
            Err(_) => self.fail(
                name,
                &format!(
                    "  الملف {} غير موجود. أنشئه بـ DAD_BLESS=1",
                    expected.display()
                ),
            ),
        }
    }

    fn done(self, at_least: usize) {
        assert!(self.failures.is_empty(), "\n{}", self.failures);
        if std::env::var_os("DAD_TEST").is_none() {
            assert!(
                self.count >= at_least,
                "عدد الاختبارات {} أقل من {at_least}",
                self.count
            );
        }
    }
}

/// ملفات `.dad` في المجلد: (الاسم بلا امتداد، المسار).
fn programs(dir: &Path) -> Vec<(String, PathBuf)> {
    let only = std::env::var("DAD_TEST").unwrap_or_default();
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .expect("مجلد الاختبارات غير موجود")
        .map(|e| e.expect("تعذرت قراءة المجلد").path())
        .filter(|p| p.extension().is_some_and(|x| x == "dad"))
        .map(|p| {
            (
                p.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                p,
            )
        })
        // macOS قد يخزن الأسماء مفككة، فلا نعتمد على المقارنة الحرفية في غير الترشيح.
        .filter(|(n, _)| n.contains(&only))
        .collect();
    all.sort();
    all
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn lexer() {
    let (dir, mut s) = (root().join("tests/lexer"), Suite::default());
    for (name, path) in programs(&dir) {
        let r = dad(&dir, &["tokens", &file_name(&path)], "");
        s.compare(&name, &path.with_extension("tokens"), &(r.out + &r.err));
    }
    s.done(10);
}

#[test]
fn parser() {
    let (dir, mut s) = (root().join("tests/parser"), Suite::default());
    for (name, path) in programs(&dir) {
        let r = dad(&dir, &["ast", &file_name(&path)], "");
        s.compare(&name, &path.with_extension("ast"), &(r.out + &r.err));
    }
    s.done(10);
}

#[test]
fn dis() {
    let (dir, mut s) = (root().join("tests/dis"), Suite::default());
    for (name, path) in programs(&dir) {
        let r = dad(&dir, &["dis", &file_name(&path)], "");
        s.compare(&name, &path.with_extension("dis"), &(r.out + &r.err));
    }
    s.done(20);
}

fn run_dir(dir: &Path, expected: &Path, s: &mut Suite) {
    for (name, path) in programs(dir) {
        let input =
            std::fs::read_to_string(expected.join(format!("{name}.in"))).unwrap_or_default();
        let r = run_both(dir, &[&file_name(&path)], &input, s);
        if r.ok && r.err.is_empty() {
            s.compare(&name, &expected.join(format!("{name}.out")), &r.out);
        } else {
            s.count += 1;
            s.fail(&name, &format!("  كان يجب أن ينجح، لكن:\n{}", r.err));
        }
    }
}

#[test]
fn run() {
    let (dir, mut s) = (root().join("tests/run"), Suite::default());
    run_dir(&dir, &dir, &mut s);
    s.done(50);
}

#[test]
fn examples() {
    let mut s = Suite::default();
    run_dir(
        &root().join("examples"),
        &root().join("tests/examples"),
        &mut s,
    );
    for project in ["درجات", "مكتبة"] {
        let dir = root().join("examples").join(project);
        let r = run_both(&dir, &["رئيسي.dad"], "", &mut s);
        let expected = root().join("tests/examples").join(format!("{project}.out"));
        s.compare(project, &expected, &format!("{}{}", r.out, r.err));
    }
    s.done(16);
}

#[test]
fn errors() {
    let mut s = Suite::default();
    errors_dir(&root().join("tests/errors"), &mut s);
    s.done(20);
}

/// مجلد موضوع واحد: run لما ينجح، وerrors لما يفشل.
fn topic(name: &str, at_least: usize) {
    let (dir, mut s) = (root().join("tests").join(name), Suite::default());
    run_dir(&dir.join("run"), &dir.join("run"), &mut s);
    errors_dir(&dir.join("errors"), &mut s);
    s.done(at_least);
}

#[test]
fn functions() {
    topic("functions", 50);
}

#[test]
fn data() {
    topic("data", 60);
}

#[test]
fn exceptions() {
    topic("exceptions", 40);
}

#[test]
fn with() {
    topic("with", 13);
}

#[test]
fn memory() {
    topic("memory", 4);
}

#[test]
fn classes() {
    topic("classes", 50);
}

/// المولدات والمزخرفات والمطابقة والبرمجة غير المتزامنة.
#[test]
fn advanced() {
    topic("advanced", 30);
}

/// وحدات المكتبة. كل برنامج يعمل في مجلد مؤقت فارغ، فيقرأ ويكتب بحرية، ومساره لا يظهر في الناتج.
#[test]
fn stdlib() {
    let mut s = Suite::default();
    let base = root().join("tests/stdlib");
    for (dir, fails) in [("run", false), ("errors", true)] {
        let dir = common::real(base.join(dir));
        stdlib_dir(&dir, &dir, fails, &mut s);
    }
    let examples = common::real(root().join("examples/stdlib"));
    stdlib_dir(
        &examples,
        &root().join("tests/examples/stdlib"),
        false,
        &mut s,
    );
    s.done(40);
}

fn stdlib_dir(dir: &Path, expected: &Path, fails: bool, s: &mut Suite) {
    let shown = |r: &Ran, temp: &Path| {
        let text = match (r.out.is_empty(), r.err.is_empty()) {
            (_, true) => r.out.clone(),
            (true, _) => r.err.clone(),
            _ => format!("{}--- ثم الخطأ ---\n{}", r.out, r.err),
        };
        let text = slashes(&text).replace(&slashes(&temp.display().to_string()), "<المؤقت>");
        text.replace(&format!("{}/", slashes(&dir.display().to_string())), "")
    };
    let mut all = programs(dir);
    // الجامع بعد كل تخصيص يجعل تدريب شبكة ساعات، وعملياتها نفسها مفحوصة في ملفات أخرى.
    if cfg!(feature = "gc-stress") {
        all.retain(|(_, path)| !long_training(&std::fs::read_to_string(path).unwrap()));
    }
    let results = in_parallel(&all, |(name, path)| {
        let input =
            std::fs::read_to_string(expected.join(format!("{name}.in"))).unwrap_or_default();
        let run = |engine: &str| {
            let temp =
                Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("stdlib-{engine}-{name}"));
            let _ = std::fs::remove_dir_all(&temp);
            std::fs::create_dir_all(&temp).unwrap();
            let temp = common::real(&temp);
            let file = path.display().to_string();
            let args = ["run", "--max-depth", "10000", "--interp", engine, &file];
            let r = dad(&temp, &args, &input);
            (shown(&r, &temp), r.ok && r.err.is_empty())
        };
        let vm = run("vm");
        let src = std::fs::read_to_string(path).unwrap();
        let tree = (!vm_only(&src)).then(|| run("tree"));
        // الأمثلة يقرؤها المتعلم، فلا نضع في أولها علامة للاختبار.
        let refused = |t: &(String, bool)| t.0.contains("[ض٠٢١٥]") && src.contains("غير_متزامن");
        (vm, tree.filter(|t| !refused(t)))
    });
    for ((name, path), ((text, ok), tree)) in all.iter().zip(results) {
        if tree.is_some_and(|t| t.0 != text) {
            s.fail(name, "  المحركان اختلفا");
        }
        if ok == fails {
            s.count += 1;
            s.fail(name, &format!("  لم ينتهِ كما يجب:\n{text}"));
            continue;
        }
        let file = expected.join(path.file_name().unwrap());
        s.compare(
            name,
            &file.with_extension(if fails { "err" } else { "out" }),
            &text,
        );
    }
}

/// برنامج يستعمل ما يتجاوز نواة اللغة (SPEC)، فلا يعمل في المفسّر الشجري.
fn long_training(src: &str) -> bool {
    src.lines()
        .take(2)
        .any(|l| l.starts_with("# بلا فحص الجامع"))
}

fn vm_only(src: &str) -> bool {
    src.lines().next() == Some("# للآلة الافتراضية فقط")
}

/// ينفذ العمل على كل العناصر في عدة خيوط، ويرجع النتائج بترتيبها.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = work(item);
                done.lock().unwrap().push((i, r));
            });
        }
    });
    let mut all = done.into_inner().unwrap();
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, r)| r).collect()
}

/// كل «مثال:» في شرح المكتبة: ما له ناتج بعد ← يعطيه حقاً، وغيره على الأقل بلا أخطاء.
/// `dad typecheck` و`dad check`: كل ملف في tests/types/errors فيه خطأ نوع. وما يعمل بلا خطأ
/// لا إنذار فيه.
#[test]
fn types() {
    let mut s = Suite::default();
    let dir = root().join("tests/types/errors");
    let results = in_parallel(&programs(&dir), |(_, path)| {
        let file = path.file_name().unwrap().to_str().unwrap();
        dad(&dir, &["typecheck", file], "")
    });
    for ((name, path), r) in programs(&dir).iter().zip(results) {
        // ض٠٦٠٤: اسم ليس في الوحدة. يجده هذا الفحص و`dad check` معاً.
        let found = ["[ض٠٧", "[ض٠٦٠٤]"].iter().any(|c| r.err.contains(c));
        if r.ok || !found {
            s.fail(name, "  لم يجد فيه خطأ نوع");
        }
        s.compare(name, &path.with_extension("err"), &r.err);
    }
    let clean = root().join("tests/types/clean");
    for (name, _) in programs(&clean) {
        let r = dad(&clean, &["run", &format!("{name}.dad")], "");
        if !r.ok {
            s.fail(&name, &r.err);
        }
    }
    for path in ["tests/types/clean", "examples", "std", "benches"] {
        for command in ["typecheck", "check"] {
            s.count += 1;
            let r = dad(&root(), &[command, path], "");
            // وحدات std/ تستورد أخواتها، فيحذّر `check` من تشابه الأسماء.
            if !r.ok || r.err.contains("خطأ[") {
                s.fail(path, &format!("  إنذار كاذب:\n{}", r.err));
            }
        }
    }
    s.done(24);
}

#[test]
fn library_examples_are_true() {
    let mut s = Suite::default();
    let modules = dad_doc::library();
    let results = in_parallel(&modules, |m| {
        let members = m
            .items
            .iter()
            .flat_map(|i| std::iter::once(i).chain(&i.members));
        let examples: Vec<_> = members.flat_map(|i| &i.doc.examples).collect();
        // المثال قد يستعين بوحدة أخرى، مثل: رياضيات.قرب(فيزياء.زاوية_حرجة(٢، ١)، ٦)
        let mentions = |name: &str| {
            let call = format!("{name}.");
            examples.iter().any(|(code, _)| {
                code.match_indices(&call).any(|(at, _)| {
                    let before = code[..at].chars().next_back();
                    !before.is_some_and(|c| c.is_alphanumeric() || "_.\"".contains(c))
                })
            })
        };
        let mut src = String::new();
        for other in modules.iter().map(|o| &o.name) {
            // استيراد «أ.ب» يعرّف «أ» أيضاً.
            let parent = m.name.starts_with(&format!("{other}."));
            if *other == m.name || mentions(other) && !parent {
                src += &format!("استورد {other}\n");
            }
        }
        let mut want = vec![];
        for (n, (code, result)) in examples.into_iter().enumerate() {
            match result {
                Some(r) => {
                    src += &format!("اطبع(تمثيل({code}))\n");
                    want.push(r.clone());
                }
                None => src += &format!("متغير _م{n} = دالة() => {code}\n"),
            }
        }
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let runs = ["vm", "tree"].map(|e| dad(dir, &["run", "--interp", e, "-c", &src], ""));
        (want, runs)
    });
    for (m, (want, runs)) in modules.iter().zip(results) {
        for r in runs {
            s.count += 1;
            let want: String = want.iter().map(|w| format!("{w}\n")).collect();
            // «متزامن» و«توازي» خارج نواة اللغة، فلا يشغلهما المفسّر الشجري.
            if r.err.contains("[ض٠٢١٥]") {
                continue;
            }
            if r.out != want || !r.ok {
                s.fail(&m.name, &(diff(&want, &r.out) + &r.err));
            }
        }
    }
    s.done(10);
}

/// كل مجلد مشروع من عدة ملفات يبدأ من رئيسي.dad، والناتج والأخطاء معاً في «متوقع.out».
#[test]
fn modules() {
    let (dir, mut s) = (root().join("tests/modules"), Suite::default());
    let only = std::env::var("DAD_TEST").unwrap_or_default();
    let mut all: Vec<_> = std::fs::read_dir(&dir)
        .expect("مجلد الاختبارات غير موجود")
        .map(|e| e.expect("تعذرت قراءة المجلد").path())
        .filter(|p| p.join("رئيسي.dad").exists() && file_name(p).contains(&only))
        .collect();
    all.sort();
    for project in all {
        let r = run_both(&project, &["رئيسي.dad", "أ", "٢"], "", &mut s);
        let shown = format!("{}--- الرسائل ---\n{}", r.out, r.err);
        s.compare(&file_name(&project), &project.join("متوقع.out"), &shown);
    }
    s.done(30);
}

#[test]
fn lint() {
    let (dir, mut s) = (root().join("tests/lint"), Suite::default());
    for (name, path) in programs(&dir) {
        let args = ["lint", "--error-format", "simple", &file_name(&path)];
        let r = dad(&dir, &args, "");
        let shown = format!("{}{}", r.err, r.out);
        s.compare(&name, &path.with_extension("lint"), &shown);
    }
    s.done(3);
}

/// `.dad` مكتوب بأي شكل، و`.منسق` شكله القياسي. وتنسيق المنسّق لا يغيّره.
#[test]
fn fmt() {
    let (dir, mut s) = (root().join("tests/fmt"), Suite::default());
    for (name, path) in programs(&dir) {
        let src = std::fs::read_to_string(&path).expect("ملف اختبار");
        let once = dad(&dir, &["fmt", "-c", &src], "");
        s.compare(&name, &path.with_extension("منسق"), &once.out);
        let twice = dad(&dir, &["fmt", "-c", &once.out], "");
        if once.out != twice.out {
            s.fail(&name, &diff(&once.out, &twice.out));
        }
    }
    s.done(1);
}

fn errors_dir(dir: &Path, s: &mut Suite) {
    let bless_all = |p: &Path| p.exists();
    for (name, path) in programs(dir) {
        let file = file_name(&path);
        let r = run_both(dir, &[&file], "", s);
        if r.ok {
            s.count += 1;
            s.fail(&name, "  كان يجب أن يفشل، لكنه نجح");
            continue;
        }
        let shown = if r.out.is_empty() {
            r.err
        } else {
            format!("{}--- ثم الخطأ ---\n{}", r.out, r.err)
        };
        s.compare(&name, &path.with_extension("err"), &shown);
        for format in ["simple", "json"] {
            let expected = path.with_extension(format);
            if bless_all(&expected) {
                let r = run_both(dir, &["--error-format", format, &file], "", s);
                if format == "json" {
                    serde_json::from_str::<serde_json::Value>(&r.err).expect("JSON غير صالح");
                }
                s.compare(&format!("{name} ({format})"), &expected, &r.err);
            }
        }
    }
}

/// كل كتلة ```dad في الشروح: ما تحت «مثال خاطئ» يعطي الرمز نفسه، وما تحت «مثال صحيح» يعمل.
/// `dad install` لمشروع بجانبه الحزم التي تذكرها أمثلة الأخطاء ٠٨xx.
fn install_example(manifest: &str) -> Ran {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("manifest-example");
    let _ = std::fs::remove_dir_all(&base);
    let package = |dir: &str, name: &str, deps: &str| {
        let dir = base.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let head = format!("[حزمة]\nالاسم = \"{name}\"\nالإصدار = \"1.0.0\"\n[اعتماديات]\n");
        std::fs::write(dir.join("ضاد.toml"), head + deps).unwrap();
        std::fs::write(dir.join(format!("{name}.dad")), "ثابت أ = ١\n").unwrap();
    };
    package("أدوات", "أدوات", "");
    package("أدوات_قديمة", "أدوات", "");
    package("تقارير", "تقارير", "أدوات = { مسار = \"../أدوات\" }\n");
    let project = base.join("مشروع");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("ضاد.toml"), manifest).unwrap();
    dad(&project, &["install"], "")
}

#[test]
fn explanations_are_true() {
    let dir = root().join("docs/errors");
    let mut s = Suite::default();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for path in files {
        let name = file_name(&path);
        let text = std::fs::read_to_string(&path).unwrap();
        let code = text
            .lines()
            .next()
            .unwrap_or("")
            .trim_start_matches("# ")
            .split(':')
            .next()
            .unwrap_or("")
            .to_owned();
        // لا يقع إلا في المتصفح، ويختبره crates/dad_wasm.
        if code == "ض٠٥٠٦" {
            continue;
        }
        if code == "ض٠٥٠٧" && common::python("explanations_are_true: ض٠٥٠٧").is_none() {
            continue;
        }
        let mut heading = "";
        let mut lines = text.lines();
        let (mut wrong, mut right) = (0, 0);
        while let Some(l) = lines.next() {
            if let Some(h) = l.strip_prefix("## ") {
                heading = h;
            }
            if l != "```dad" && l != "```toml" {
                continue;
            }
            let manifest = l == "```toml";
            let src: String = lines
                .by_ref()
                .take_while(|l| *l != "```")
                .map(|l| format!("{l}\n"))
                .collect();
            // رموز المدقق «ق» نصائح يعطيها dad lint، والمثال الصحيح يخلو منها ويعمل.
            let lint = code.starts_with('ق');
            let types = code.starts_with("ض٠٧");
            let board = code.starts_with("ض٠٩");
            let r = match (lint, heading.contains("خاطئ")) {
                _ if manifest => install_example(&src),
                (_, true) if types => dad(&dir, &["typecheck", "-c", &src], ""),
                _ if board => dad(&dir, &["board", "-c", &src], ""),
                (true, true) => dad(&dir, &["lint", "-c", &src], ""),
                // يقع في الوضع المعزول وحده.
                (_, true) if code == "ض٠٥٠٩" => {
                    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sandbox-example");
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join("حل.dad"), &src).unwrap();
                    let tests = "استورد الحل\n\nدالة اختبار_أ()\n    تجاوز\nانتهى\n";
                    std::fs::write(dir.join("اختبارات.dad"), tests).unwrap();
                    let mut r = dad(&dir, &["grade", "حل.dad", "اختبارات.dad"], "");
                    r.err += &r.out;
                    r
                }
                (_, true) if code == "ض٠٥١٠" => {
                    dad(&dir, &["run", "--max-steps=1000", "-c", &src], "")
                }
                (_, true) if code == "ض٠٢١٥" => {
                    dad(&dir, &["run", "--interp", "tree", "-c", &src], "")
                }
                _ => run_both(&dir, &["-c", &src], "٥\n٥\n٥\n", &mut s),
            };
            s.count += 1;
            if heading.contains("خاطئ") {
                wrong += 1;
                if !r.err.contains(&format!("[{code}]")) {
                    s.fail(
                        &name,
                        &format!("  المثال الخاطئ لم يعطِ {code}:\n{src}{}", r.err),
                    );
                }
            } else {
                right += 1;
                let advice = if lint {
                    dad(&dir, &["lint", "-c", &src], "").err
                } else {
                    String::new()
                };
                if !r.ok || !r.err.is_empty() || !advice.is_empty() {
                    s.fail(&name, &format!("  المثال الصحيح لم يعمل:\n{src}{}", r.err));
                }
            }
        }
        // أخطاء الملفات والإدخال و Ctrl+C لا تُمثَّل بشيفرة وحدها، وض٠٤١١ له اختبار مستقل لطول مثاله.
        if !matches!(
            &name[..4],
            "0411"
                | "0412"
                | "0421"
                | "0423"
                | "0501"
                | "0502"
                | "0602"
                | "0603"
                | "0606"
                | "0807"
                | "0808"
                | "0809"
        ) && (wrong == 0 || right == 0)
        {
            s.fail(&name, "  ينقص مثال خاطئ أو مثال صحيح");
        }
    }
    s.done(90);
}

/// تعبير من ٢٠٠ ألف عملية: رسالة قصيرة، لا انهيار ولا سطر بطول الملف.
#[test]
fn huge_expression_is_a_short_error() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::write(
        dir.join("huge.dad"),
        format!("اطبع(١{})\n", " + ١".repeat(200_000)),
    )
    .unwrap();
    for format in ["full", "simple"] {
        let r = dad(dir, &["run", "--error-format", format, "huge.dad"], "");
        assert!(
            !r.ok && r.err.contains("[ض٠٤١١]"),
            "{}",
            r.err.chars().take(300).collect::<String>()
        );
        assert!(r.err.lines().all(|l| l.chars().count() < 200));
    }
}

#[test]
fn command_line_code_and_exit_codes() {
    let dir = root();
    assert_eq!(
        dad(&dir, &["run", "-c", "اطبع(طول(\"مرحبا\"))"], "").out,
        "٥\n"
    );
    assert!(
        dad(&dir, &["run", "-c", "-٥"], "").ok,
        "شيفرة تبدأ بإشارة ليست خياراً"
    );
    let missing = dad(&dir, &["run", "examples/٠١_مرحبا"], "");
    assert!(
        !missing.ok && missing.err.contains("هل تقصد «examples/٠١_مرحبا.dad»؟"),
        "{}",
        missing.err
    );
    assert!(dad(&dir, &["explain", "0402"], "")
        .out
        .starts_with("# ض٠٤٠٢"));
    assert!(dad(&dir, &["نفذ"], "").err.contains("غير معروف"));
}
