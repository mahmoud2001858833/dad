//! الجسر إلى بايثون. بلا بايثون على الجهاز تُتخطى الاختبارات التي تحتاجها مع سطر يقول ذلك،
//! وفي CI يجعل `DAD_TEST_PYTHON=required` غيابها فشلاً.

mod common;

use common::{finish, python, root, Ran};
use std::path::{Path, PathBuf};
use std::process::Command;

fn dad(engine: &str, args: &[&str], dir: &Path) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.args(["run", "--interp", engine]).args(args);
    c.current_dir(dir).env("NO_COLOR", "1");
    finish(&mut c, "")
}

/// برنامج يطبع ما نتوقعه، بالمحركين.
fn prints(src: &str, want: &str) {
    for engine in ["vm", "tree"] {
        let r = dad(engine, &["-c", src], &root());
        assert!(r.status.success(), "{engine}\n{}{}", r.out, r.err);
        assert_eq!(r.out, want, "{engine}\n{}", r.err);
    }
}

fn programs(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .expect("مجلد")
        .map(|e| e.expect("ملف").path())
        .filter(|p| p.extension().is_some_and(|x| x == "dad"))
        .collect();
    all.sort();
    all
}

fn golden(p: &Path, r: &Ran) {
    let expected = p.with_extension("out");
    if std::env::var_os("DAD_BLESS").is_some() {
        std::fs::write(&expected, &r.out).expect("كتابة");
    }
    let want = std::fs::read_to_string(&expected).unwrap_or_default();
    assert_eq!(
        r.out,
        want.replace("\r\n", "\n"),
        "{}\n{}",
        p.display(),
        r.err
    );
}

#[test]
fn programs_with_python() {
    if python("programs_with_python").is_none() {
        return;
    }
    let all = programs(&root().join("tests/python"));
    assert!(all.len() >= 5);
    for p in all {
        let src = std::fs::read_to_string(&p).expect("برنامج");
        for engine in ["vm", "tree"] {
            if engine == "tree" && src.starts_with("# للآلة الافتراضية فقط") {
                continue;
            }
            let r = dad(engine, &[&p.display().to_string()], &root());
            assert!(r.status.success(), "{engine} {}\n{}", p.display(), r.err);
            golden(&p, &r);
        }
    }
}

/// أمثلة `examples/بايثون`: كل مثال يذكر في سطره الأول المكتبة التي يحتاجها.
#[test]
fn examples_with_libraries() {
    let Some(python) = python("examples_with_libraries") else {
        return;
    };
    let all = programs(&root().join("examples/بايثون"));
    assert!(all.len() >= 4);
    for p in all {
        let src = std::fs::read_to_string(&p).expect("مثال");
        let need = src
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("# يحتاج: "))
            .map(|l| l.split('،').next().unwrap_or(l).trim().to_owned());
        if let Some(library) = need {
            let has = Command::new(&python)
                .args(["-c", &format!("import {library}")])
                .output()
                .is_ok_and(|o| o.status.success());
            if !has {
                let must = std::env::var_os("DAD_TEST_LIBRARIES").is_some();
                assert!(!must, "{library} مطلوبة هنا");
                common::skipped(&format!("{} يحتاج {library}", p.display()));
                continue;
            }
        }
        let folder = common::Scratch::new("بايثون");
        let r = dad("vm", &[&p.display().to_string()], &folder.0);
        assert!(r.status.success(), "{}\n{}", p.display(), r.err);
        golden(&p, &r);
    }
}

#[test]
fn works_without_python() {
    // المتغير يحدد مساراً لا وجود له، فالنتيجة واحدة كان على الجهاز بايثون أم لا.
    let run = |src: &str| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
        c.args(["run", "-c", src])
            .env("DAD_PYTHON", "/لا/يوجد/python")
            .env("NO_COLOR", "1");
        finish(&mut c, "")
    };
    let r = run("استورد بايثون\nاطبع(١ + ١، بايثون.متاحة())");
    assert_eq!((r.out.as_str(), r.err.as_str()), ("٢ خطأ\n", ""));
    let r = run("استورد بايثون\nبايثون.وحدة(\"math\")");
    assert_eq!(r.status.code(), Some(1));
    for part in ["ض٠٥٠٨", "DAD_PYTHON", "مساعدة", "السطر ٢"] {
        assert!(r.err.contains(part), "{part}\n{}", r.err);
    }
    let r = run("استورد بايثون\nحاول\n    بايثون.احسب(\"1\")\nالتقط خطأ_استيراد\n    اطبع(\"لا توجد\")\nانتهى");
    assert_eq!(r.out, "لا توجد\n", "{}", r.err);

    // ولا في PATH.
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.args(["run", "-c", "استورد بايثون\nبايثون.احسب(\"1\")"])
        .env("PATH", "")
        .env_remove("DAD_PYTHON")
        .env_remove("VIRTUAL_ENV")
        .env("NO_COLOR", "1");
    let r = finish(&mut c, "");
    if cfg!(unix) {
        assert!(r.err.contains("لم أجد بايثون على هذا الجهاز"), "{}", r.err);
    }
}

#[test]
fn python_that_dies() {
    if python("python_that_dies").is_none() {
        return;
    }
    prints(
        r#"استورد بايثون
حاول
    بايثون.نفّذ("import os; os._exit(7)")
التقط خطأ_نظام باسم خ
    اطبع(خ)
انتهى
حاول
    بايثون.احسب("1")
التقط خطأ_نظام
    اطبع("ما زالت متوقفة")
انتهى"#,
        "توقفت بايثون فجأة\nما زالت متوقفة\n",
    );
}

#[test]
fn output_keeps_its_order() {
    if python("output_keeps_its_order").is_none() {
        return;
    }
    prints(
        r#"استورد بايثون
اطبع("١")
بايثون.نفّذ("import atexit, sys; print('2'); atexit.register(lambda: print('5'))")
اطبع("٣")
بايثون.نفّذ("sys.stdout.write('4\\n')")"#,
        "١\n2\n٣\n4\n5\n",
    );
}

/// بايثون على ويندوز تحوّل `\n` إلى `\r\n` في كل ملف نصي لم يُقل له غير ذلك. نقلدها على كل الأنظمة:
/// `_pyio` نسخة io المكتوبة ببايثون، وتقرأ نهاية السطر من `os.linesep`.
#[test]
fn lines_end_the_same_everywhere() {
    if python("lines_end_the_same_everywhere").is_none() {
        return;
    }
    let folder = common::Scratch::new("نهاية_السطر");
    let windows =
        "import _pyio, io, os\nos.linesep = '\\r\\n'\nio.TextIOWrapper = _pyio.TextIOWrapper\n";
    std::fs::write(folder.0.join("sitecustomize.py"), windows).expect("كتابة");
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    let src = r#"استورد بايثون
بايثون.نفّذ("import os; print(repr(os.linesep)); print('a\\nb')")
اطبع("ج")"#;
    c.args(["run", "-c", src])
        .env("PYTHONPATH", &folder.0)
        .env("PYTHONDONTWRITEBYTECODE", "1");
    let r = finish(&mut c, "");
    assert_eq!(r.out, "'\\r\\n'\na\nb\nج\n", "{}", r.err);
}

#[test]
fn big_objects_do_not_pile_up() {
    if python("big_objects_do_not_pile_up").is_none() {
        return;
    }
    // كل كائن ٨ ميجابايت: لولا وزنه في كومتنا لبقيت كلها، فهي مقابض صغيرة هنا.
    prints(
        r#"استورد بايثون
متغير bytearray = بايثون.احسب("bytearray")
متغير الأكثر = ٠
لكل س في مدى(٢٠٠)
    متغير كبير = bytearray(٨٠٠٠٠٠٠)
    الأكثر = أكبر(الأكثر، بايثون.معلومات()["كائنات_بايثون"])
انتهى
اطبع(الأكثر < ١٠٠)"#,
        "صح\n",
    );
}

#[cfg(unix)]
#[test]
fn interrupted_inside_python() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    if python("interrupted_inside_python").is_none() {
        return;
    }
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.args([
        "run",
        "-c",
        "استورد بايثون\nمتغير time = بايثون.وحدة(\"time\")\nحاول\n    اطبع(\"بدأ\")\n    time.sleep(١٠٠)\nأخيراً\n    اطبع(\"أخيراً\")\nانتهى",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let (timed, pipes) = common::Timed::spawn(&mut c, common::LIMIT);
    let mut out = BufReader::new(pipes.out.expect("stdout"));
    let mut line = String::new();
    out.read_line(&mut line).expect("قراءة");
    assert_eq!(line, "بدأ\n");
    let sent = Command::new("kill")
        .args(["-INT", &timed.id().to_string()])
        .status();
    assert!(sent.is_ok_and(|s| s.success()));
    let mut rest = String::new();
    out.read_to_string(&mut rest).expect("قراءة");
    assert_eq!(timed.wait().code(), Some(130));
    assert!(!timed.late());
    assert_eq!(rest.trim(), "أخيراً");
}

/// الاتجاه المعاكس: برنامج بايثون يستورد وحدة ضاد.
#[test]
fn dad_from_python() {
    let Some(python) = python("dad_from_python") else {
        return;
    };
    let mut c = Command::new(python);
    c.arg(root().join("tests/python/من_بايثون.py"))
        .env("PYTHONPATH", root().join("python"))
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("DAD_EXE", env!("CARGO_BIN_EXE_dad"));
    let r = finish(&mut c, "");
    assert!(r.status.success(), "{}{}", r.out, r.err);
    assert_eq!(
        r.out.replace("\r\n", "\n"),
        "ضاد تقول: [١، {\"أ\": ٢}]\nتم\n",
        "{}",
        r.err
    );
}
