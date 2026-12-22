//! اختبارات أوامر `dad`: ما تكتبه في الملفات، ورموز خروجها، والطرفية التفاعلية.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Ran {
    out: String,
    err: String,
    code: Option<i32>,
}

fn dad(dir: &Path, args: &[&str], input: &str) -> Ran {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dad"))
        .args(args)
        .current_dir(dir)
        .env_remove("DAD_ERROR_FORMAT")
        .env("DAD_HISTORY", dir.join("history.txt"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("تعذر تشغيل dad");
    let _ = child
        .stdin
        .take()
        .map(|mut s| s.write_all(input.as_bytes()));
    let o = child.wait_with_output().expect("تعذر انتظار dad");
    Ran {
        out: String::from_utf8(o.stdout).expect("ناتج ليس UTF-8"),
        err: String::from_utf8(o.stderr).expect("ناتج ليس UTF-8"),
        code: o.status.code(),
    }
}

/// مجلد مؤقت فيه هذه الملفات. كل اختبار يعطي اسماً خاصاً به.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dad-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("مجلد مؤقت");
    for (file, src) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("مجلد")).expect("مجلد فرعي");
        std::fs::write(path, src).expect("ملف مؤقت");
    }
    dir
}

#[test]
fn run_shortcut_arguments_and_shebang() {
    let src = "#!/usr/bin/env dad\nمن نظام استورد معاملات\nاطبع(معاملات)\n";
    let dir = project("shortcut", &[("ب.dad", src)]);
    let want = "[\"أ\"، \"-x\"، \"--help\"]\n";
    assert_eq!(dad(&dir, &["ب.dad", "أ", "-x", "--help"], "").out, want);
    assert_eq!(
        dad(&dir, &["run", "ب.dad", "أ", "-x", "--help"], "").out,
        want
    );
}

#[test]
fn exit_codes() {
    let dir = project("codes", &[]);
    for (src, code) in [
        ("اطبع(١)", 0),
        ("اخرج(٧)", 7),
        ("اخرج()", 0),
        ("١ / ٠", 1),
        ("اطبع(", 1),
        ("حاول\n    اخرج(٣)\nالتقط خطأ\n    اطبع(\"لا\")\nانتهى", 3),
    ] {
        let r = dad(&dir, &["run", "-c", src], "");
        assert_eq!((r.code, r.out.contains("لا")), (Some(code), false), "{src}");
    }
}

#[test]
fn check_reports_every_file_and_runs_nothing() {
    let dir = project(
        "check",
        &[
            ("سليم.dad", "اطبع(\"لا يجب أن يُطبع\")\n"),
            ("أ.dad", "اطبع(مجهول)\n"),
            ("فرعي/ب.dad", "إذا صح\n"),
            (".مخفي/ج.dad", "غلط غلط\n"),
        ],
    );
    let r = dad(&dir, &["check"], "");
    assert_eq!(r.code, Some(1));
    assert!(
        r.err.contains("ض٠٣٠١") && r.err.contains("ض٠٢٠٥"),
        "{}",
        r.err
    );
    assert!(!r.err.contains("مخفي") && !r.out.contains("لا يجب"));
    let r = dad(&dir, &["check", "سليم.dad"], "");
    assert_eq!((r.code, r.out.as_str()), (Some(0), "لا توجد أخطاء\n"));
}

#[test]
fn fmt_check_writes_nothing_then_fmt_writes() {
    let messy = "متغير س=٥\nاطبع( س )\n";
    let dir = project("fmt", &[("أ.dad", messy), ("ب.dad", "اطبع(١\n")]);
    let read = |f| std::fs::read_to_string(dir.join(f)).expect("ملف");
    let r = dad(&dir, &["fmt", "--check", "أ.dad"], "");
    assert_eq!((r.code, read("أ.dad").as_str()), (Some(1), messy));
    let r = dad(&dir, &["fmt"], "");
    assert_eq!(r.code, Some(1), "ملف فيه خطأ لا يُنسَّق، والأمر يخبر بذلك");
    assert_eq!(read("أ.dad"), "متغير س = ٥\nاطبع(س)\n");
    assert_eq!(read("ب.dad"), "اطبع(١\n");
    assert_eq!(dad(&dir, &["fmt", "--check", "أ.dad"], "").code, Some(0));
    dad(&dir, &["fmt", "--digits", "western", "أ.dad"], "");
    assert_eq!(read("أ.dad"), "متغير س = 5\nاطبع(س)\n");
}

#[test]
fn lint_exit_code() {
    let dir = project("lint", &[]);
    let r = dad(&dir, &["lint", "-c", "اطبع(١)"], "");
    assert_eq!((r.code, r.out.as_str()), (Some(0), "لا توجد نصائح\n"));
    assert_eq!(
        dad(&dir, &["lint", "-c", "متغير س = ١\nاطبع(٢)"], "").code,
        Some(1)
    );
}

#[test]
fn test_command_isolates_and_counts() {
    let good = "استورد اختبار\nمتغير ن = ٠\n\
        دالة اختبار_أ()\n    عام ن\n    ن += ١\n    اختبار.تساوي(ن، ١)\nانتهى\n\
        دالة اختبار_ب()\n    عام ن\n    ن += ١\n    اطبع(\"مخفي\")\n    أكد ن == ١\nانتهى\n\
        دالة ليست_اختباراً()\n    ١ / ٠\nانتهى\n";
    let bad = "دالة اختبار_ج()\n    اطبع(\"ظاهر\")\n    أكد خطأ، \"السبب\"\nانتهى\n";
    let dir = project(
        "test",
        &[
            ("اختبار_سليم.dad", good),
            ("فرعي/اختبار_فاشل.dad", bad),
            ("آخر.dad", "١ / ٠\n"),
        ],
    );
    let r = dad(&dir, &["test"], "");
    let all = format!("{}{}", r.out, r.err);
    assert_eq!(r.code, Some(1), "{all}");
    assert!(all.contains("نجح ٢، وفشل ١"), "{all}");
    assert!(all.contains("ظاهر") && all.contains("السبب"), "{all}");
    assert!(!all.contains("مخفي"), "{all}");
    let r = dad(&dir, &["test", "اختبار_سليم.dad"], "");
    assert_eq!(r.code, Some(0), "{}", r.err);
}

#[test]
fn example_project_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/مكتبة");
    let r = dad(&root, &["test"], "");
    assert!(
        r.code == Some(0) && r.out.contains("نجح ٥"),
        "{}{}",
        r.out,
        r.err
    );
}

fn repl(name: &str, lines: &str) -> Ran {
    dad(
        &project(name, &[("م.dad", "ثابت من_ملف = ٤٢\n")]),
        &[],
        lines,
    )
}

#[test]
fn repl_keeps_state_after_errors() {
    let r = repl(
        "repl1",
        "متغير س = ٥\nس + مجهول\n١ / ٠\nس + ١\nمتغير س = \"جديد\"\nس\n",
    );
    assert_eq!(r.out.trim_end(), "٦\n\"جديد\"");
    assert!(
        r.err.contains("ض٠٣٠١") && r.err.contains("ض٠٤٠٢"),
        "{}",
        r.err
    );
}

#[test]
fn repl_blocks_functions_classes_and_imports() {
    let r = repl(
        "repl2",
        "دالة ضعف(س)\n    أرجع س * ٢\nانتهى\nضعف(٤)\n\
         صنف أ\n    دالة نص(ذات)\n        أرجع \"كائن\"\n    انتهى\nانتهى\nاطبع(أ())\n\
         من رياضيات استورد جذر\nجذر(٩)\nعدم\n[١،\n٢]\n.تحميل م.dad\nمن_ملف\n",
    );
    assert_eq!(r.out.trim_end(), "٨\nكائن\n٣٫٠\n[١، ٢]\n٤٢", "{}", r.err);
}

#[test]
fn repl_commands_and_exit() {
    let r = repl("repl3", "مساعدة\nخروج\nاطبع(\"بعد الخروج\")\n");
    assert!(
        r.out.contains("خروج") && !r.out.contains("بعد الخروج"),
        "{}",
        r.out
    );
    assert_eq!(r.code, Some(0));
    assert_eq!(repl("repl4", "اخرج(٥)\n").code, Some(5));
}
