//! كل مثال في الكتاب والأدلة يعمل، وناتجه المكتوب تحته هو ناتجه الحقيقي.
//!
//! الكتلة ```dad برنامج، و```output التي بعدها ما تعرضه الطرفية كاملاً. وبعد dad في السطر نفسه:
//! - `إدخال="أ|ب"` ما يكتبه المستخدم سطراً سطراً. ويظهر في الناتج مكان كتابته كما في الطرفية.
//! - `خطأ` برنامج يفشل عمداً، والناتج رسالته.
//! - `نصيحة` برنامج يعمل، لكن المدقق ينبه إليه.
//! - `ملف=اسم` ملف يبقى للبرنامج الذي بعده، ولا يُشغَّل وحده.
//! - `أمر=test` يُشغَّل بـ `dad test`.
//! - `أمر=grade` اختبارات معلم، تصحح `الحل.dad` الذي قبلها.
//! - `أمر=معزول` يُشغَّل بـ `dad run --sandbox`.
//! - `مستمر` لا ينتهي وحده، مثل خادم: يُفحص ولا يُشغَّل.
//! - `بايثون` يحتاج بايثون على الجهاز، و`بايثون=numpy` يحتاج مكتبة فيها. بدونهما يُفحص ولا يُشغَّل.
//!
//! وكتلة ```html ملف=مجلد/صفحة.html قالب يبقى للبرامج التي بعده.
//!
//! وكتل ```python و```js تُشغَّل ببايثون وnode إن وُجدا، ويُقارن ناتجها كذلك.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

struct Example {
    /// dad أو python أو js أو html.
    lang: &'static str,
    line: usize,
    flags: String,
    input: Vec<String>,
    src: String,
    output: Option<String>,
}

fn examples(text: &str) -> Vec<Example> {
    let mut all: Vec<Example> = vec![];
    let mut fresh = false;
    let mut lines = text.lines().enumerate();
    while let Some((n, l)) = lines.next() {
        let Some(info) = l.strip_prefix("```") else {
            fresh &= l.trim().is_empty();
            continue;
        };
        let body: String = lines
            .by_ref()
            .take_while(|(_, l)| *l != "```")
            .map(|(_, l)| format!("{l}\n"))
            .collect();
        match info.split_once(' ').unwrap_or((info, "")) {
            ("html", "") => {}
            (lang @ ("dad" | "python" | "js" | "html"), flags) => {
                let lang = match lang {
                    "dad" => "dad",
                    "python" => "python",
                    "html" => "html",
                    _ => "js",
                };
                let typed = flags
                    .split_once("إدخال=\"")
                    .and_then(|(_, r)| r.split_once('"'));
                all.push(Example {
                    lang,
                    line: n + 1,
                    flags: flags.split("إدخال=").next().unwrap_or("").to_owned(),
                    input: typed.map_or(vec![], |(t, _)| t.split('|').map(str::to_owned).collect()),
                    src: body,
                    output: None,
                });
                fresh = true;
                continue;
            }
            ("output", _) => {
                assert!(fresh, "السطر {}: ناتج بلا برنامج قبله", n + 1);
                all.last_mut().expect("برنامج").output = Some(body);
            }
            ("text" | "bash" | "toml" | "json", _) => {}
            (other, _) => panic!("السطر {}: كتلة من نوع مجهول «{other}»", n + 1),
        }
        fresh = false;
    }
    all
}

/// الطرفية تعرض ما يكتبه المستخدم، والأنبوب لا يعرضه. نحذفه من مكانه بالترتيب.
fn without_typed(shown: &str, input: &[String]) -> String {
    let (mut out, mut rest) = (String::new(), shown);
    for typed in input {
        // السؤال ينتهي بمسافة، ثم ما كُتب، ثم نهاية السطر.
        let echo = format!(" {typed}\n");
        let Some(at) = rest.find(&echo) else {
            return format!("لم يظهر الإدخال «{typed}» في الناتج المكتوب");
        };
        out += &rest[..=at];
        rest = &rest[at + echo.len()..];
    }
    out + rest
}

/// برنامج بلغة أخرى يقارنه الكتاب ببرنامج ضاد.
fn check_other(name: &str, e: &Example) -> Result<(), String> {
    let place = format!("{name}، السطر {}", e.line);
    let (program, flag) = match e.lang {
        "python" => (common::python(&place), "-c"),
        _ => (node(&place), "-e"),
    };
    let Some(program) = program else {
        return Ok(());
    };
    let mut c = Command::new(program);
    c.args([flag, &e.src])
        .env("PYTHONUTF8", "1")
        .env("NO_COLOR", "1");
    let r = common::finish(&mut c, "");
    let got = (r.out + &r.err).replace("\r\n", "\n");
    match &e.output {
        _ if !r.status.success() => Err(format!("{place}: فشل\n{got}")),
        Some(want) if *want != got => Err(format!("{place}: الناتج الحقيقي:\n{got}")),
        _ => Ok(()),
    }
}

fn node(place: &str) -> Option<String> {
    let ok = Command::new("node").arg("--version").output();
    if ok.is_ok_and(|o| o.status.success()) {
        return Some("node".into());
    }
    common::skipped(&format!("{place} يحتاج node"));
    None
}

/// هل نستطيع تشغيل مثال علامته `بايثون` أو `بايثون=مكتبة`؟
fn has_python(place: &str, flag: &str) -> bool {
    let Some(python) = common::python(place) else {
        return false;
    };
    let Some(library) = flag.strip_prefix("بايثون=") else {
        return true;
    };
    let found = Command::new(python)
        .args(["-c", &format!("import {library}")])
        .output()
        .is_ok_and(|o| o.status.success());
    if !found {
        let must = std::env::var_os("DAD_TEST_LIBRARIES").is_some();
        assert!(!must, "{library} مطلوبة هنا");
        common::skipped(&format!("{place} يحتاج {library}"));
    }
    found
}

/// `files` ما بقي من ملفات الصفحة نفسها قبل هذا المثال.
fn check(
    name: &str,
    e: &Example,
    dir: &Path,
    files: &mut Vec<(String, String)>,
) -> Result<(), String> {
    if e.lang == "html" {
        let name = e.flags.trim().strip_prefix("ملف=").expect("اسم الملف");
        files.push((name.to_owned(), e.src.clone()));
        return Ok(());
    }
    if e.lang != "dad" {
        return check_other(name, e);
    }
    let run = |args: &[&str], input: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
        c.args(args).current_dir(dir).env_remove("DAD_ERROR_FORMAT");
        common::finish(&mut c, input)
    };
    let word = |k: &str| e.flags.split(' ').find_map(|w| w.strip_prefix(k));
    // مجلد جديد لكل مثال: ما يكتبه برنامج لا يصل إلى الذي بعده.
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).expect("مجلد مؤقت");
    for (file, src) in files.iter() {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("مجلد")).expect("مجلد مؤقت");
        std::fs::write(path, src).expect("ملف مؤقت");
    }
    let kept = word("ملف=");
    let file = format!("{}.dad", kept.unwrap_or("برنامج"));
    let file = file.as_str();
    std::fs::write(dir.join(file), &e.src).expect("ملف مؤقت");
    if kept.is_some() {
        files.push((file.to_owned(), e.src.clone()));
    }
    let fail = |why: String| Err(format!("{name}، السطر {}: {why}\n{}", e.line, e.src));

    // قبل التشغيل: البرنامج قد يكتب ملفات.
    let fails = e.flags.contains("خطأ");
    if !fails {
        let r = run(&["fmt", "--check", file], "");
        if !r.status.success() {
            return fail(format!("ليس بالشكل القياسي\n{}{}", r.out, r.err));
        }
        let r = run(&["lint", file], "");
        if r.status.success() == e.flags.contains("نصيحة") {
            return fail(format!("النصائح ليست كما كُتب\n{}", r.err));
        }
    }
    let wants_python = e.flags.split(' ').find(|w| w.starts_with("بايثون"));
    let place = format!("{name}، السطر {}", e.line);
    let skip = wants_python.is_some_and(|f| !has_python(&place, f));
    let typed: String = e.input.iter().map(|l| format!("{l}\n")).collect();
    let r = match word("أمر=") {
        Some("grade") => run(&["grade", "الحل.dad", file], &typed),
        Some("معزول") => run(&["run", "--sandbox", file], &typed),
        Some(command) => run(&[command, file], &typed),
        None if skip || kept.is_some() || e.flags.contains("مستمر") => {
            run(&["check", file], "")
        }
        None => run(&[file], &typed),
    };
    if r.status.success() == fails {
        return fail(format!("لم ينتهِ كما كُتب\n{}{}", r.out, r.err));
    }
    let got = r.out + &r.err;
    match &e.output {
        _ if skip => Ok(()),
        Some(want) if without_typed(want, &e.input) != got => {
            fail(format!("الناتج الحقيقي:\n{got}"))
        }
        _ => Ok(()),
    }
}

fn pages(folder: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs")
        .join(folder);
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .expect("مجلد الشروح")
        .map(|e| e.expect("ملف").path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    all.sort();
    all
}

fn folder(folder: &str, at_least: usize) {
    let mut count = 0;
    let mut wrong = vec![];
    let all = pages(folder);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("docs-{folder}"));
    let index = std::fs::read_to_string(all[0].with_file_name("README.md")).expect("الفهرس");
    for page in &all {
        let name = page
            .file_name()
            .expect("اسم")
            .to_string_lossy()
            .into_owned();
        if name != "README.md" && !index.contains(&format!("({name})")) {
            wrong.push(format!("{name} ليس في الفهرس"));
        }
        let text = std::fs::read_to_string(page).expect("صفحة");
        // الروابط إلى صفحات المشروع موجودة.
        for link in text.split("](").skip(1).filter_map(|l| l.split(')').next()) {
            let link = link.split('#').next().unwrap_or("");
            if !link.starts_with("http") && !page.with_file_name(link).exists() {
                wrong.push(format!("{name}: رابط مكسور {link}"));
            }
        }
        let mut files = vec![];
        for e in examples(&text) {
            count += 1;
            wrong.extend(check(&name, &e, &dir, &mut files).err());
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n────\n"));
    assert!(count >= at_least, "عدد الأمثلة {count} أقل من {at_least}");
}

#[test]
fn the_book_is_true() {
    folder("book", 110);
}

#[test]
fn the_guides_are_true() {
    folder("guides", 20);
}

/// ما يُعطى لنماذج الذكاء الاصطناعي.
#[test]
fn the_reference_for_models_is_true() {
    folder("ai", 4);
}

/// مسائل الامتحان: مرتبة وبلا نصائح، وحل كل منها يأخذ الدرجة كاملة.
#[test]
fn the_problems_for_models_are_solvable() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("docs-problems");
    let mut count = 0;
    let mut wrong = vec![];
    for page in pages("../ai/مسائل") {
        let name = page.file_name().expect("اسم").to_string_lossy();
        let mut files = vec![];
        for e in examples(&std::fs::read_to_string(&page).expect("مسألة")) {
            wrong.extend(check(&name, &e, &dir, &mut files).err());
        }
        // آخر كتلة هي الاختبارات، وملفاتها ما زالت في المجلد.
        let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
        c.args(["grade", "--json", "الحل.dad", "برنامج.dad"])
            .current_dir(&dir);
        let report = common::finish(&mut c, "").out;
        if !report.contains("\"passed\"")
            || report.matches("\"status\"").count() != report.matches("\"passed\"").count()
        {
            wrong.push(format!("{name}: {report}"));
        }
        count += 1;
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n────\n"));
    assert_eq!(count, 40);
}
