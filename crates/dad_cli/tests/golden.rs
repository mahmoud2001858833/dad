//! الاختبارات الذهبية: برنامج `.dad` بجانبه الناتج المتوقع، ونشغّل الأمر `dad` الحقيقي ونقارن.
//!
//! - tests/lexer    `dad tokens`  والناتج في .tokens
//! - tests/parser   `dad ast`     والناتج في .ast
//! - tests/dis      `dad dis`     والتعليمات في .dis
//! - tests/run      `dad run`     والناتج في .out، والإدخال اختيارياً في .in
//! - tests/errors   `dad run`     ورسالة الخطأ في .err (ومعها .simple و.json إن وُجدا)
//! - tests/{functions,data,exceptions,classes}  مجلدا run وerrors لكل موضوع
//! - tests/lint     `dad lint`    والنصائح في .lint
//! - tests/fmt      `dad fmt`     والشكل القياسي في .منسق
//! - tests/modules  مشاريع من عدة ملفات
//! - examples       `dad run`     والناتج في tests/examples
//!
//! DAD_BLESS=1 يحدّث الملفات المتوقعة. راجع الفرق قبل اعتماده.
//! DAD_TEST=كلمة يشغّل ما يحتوي اسمه على الكلمة فقط.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    let mut child = Command::new(env!("CARGO_BIN_EXE_dad"))
        .args(args)
        .current_dir(dir)
        .env_remove("DAD_ERROR_FORMAT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("تعذر تشغيل dad");
    // برنامج لا يقرأ الإدخال قد يغلقه قبل أن نكتب، وهذا مقبول.
    let _ = child
        .stdin
        .take()
        .map(|mut s| s.write_all(input.as_bytes()));
    let o = child.wait_with_output().expect("تعذر انتظار dad");
    let text = |b| String::from_utf8(b).expect("ناتج ليس UTF-8");
    Ran {
        out: text(o.stdout),
        err: text(o.stderr),
        ok: o.status.success(),
        code: o.status.code().unwrap_or(-1),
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
            Ok(want) if want == got => {}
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
        let mut shown = format!("{}--- الرسائل ---\n{}", r.out, r.err);
        if cfg!(windows) {
            shown = shown.replace('\\', "/"); // المسارات هناك بشرطة أخرى
        }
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
        let mut heading = "";
        let mut lines = text.lines();
        let (mut wrong, mut right) = (0, 0);
        while let Some(l) = lines.next() {
            if let Some(h) = l.strip_prefix("## ") {
                heading = h;
            }
            if l != "```dad" {
                continue;
            }
            let src: String = lines
                .by_ref()
                .take_while(|l| *l != "```")
                .map(|l| format!("{l}\n"))
                .collect();
            // رموز المدقق «ق» نصائح يعطيها dad lint، والمثال الصحيح يخلو منها ويعمل.
            let lint = code.starts_with('ق');
            let r = match (lint, heading.contains("خاطئ")) {
                (true, true) => dad(&dir, &["lint", "-c", &src], ""),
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
            "0411" | "0412" | "0421" | "0423" | "0501" | "0502" | "0602" | "0603" | "0606"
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
