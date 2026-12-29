//! اختبارات أوامر `dad`: ما تكتبه في الملفات، ورموز خروجها، والطرفية التفاعلية.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

struct Ran {
    out: String,
    err: String,
    code: Option<i32>,
}

fn dad(dir: &Path, args: &[&str], input: &str) -> Ran {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command
        .args(args)
        .current_dir(dir)
        .env_remove("DAD_ERROR_FORMAT")
        .env("DAD_HISTORY", dir.join("history.txt"));
    let r = common::finish(&mut command, input);
    Ran {
        out: r.out,
        err: r.err,
        code: r.status.code(),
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
fn check_finds_names_missing_from_a_module() {
    let files = [
        ("صندوق.dad", "متغير س = ١\n"),
        ("حزمة/__وحدة__.dad", "متغير أ = ١\n"),
        ("حزمة/فرعية.dad", "متغير ب = ٢\n"),
        ("خطأ.dad", "استورد صندوق\nاطبع(صندوق.ص)\n"),
        (
            "سليم.dad",
            "استورد صندوق\nاستورد حزمة.فرعية\nاطبع(صندوق.س + حزمة.أ + حزمة.فرعية.ب)\n",
        ),
    ];
    let dir = project("module-names", &files);
    let r = dad(&dir, &["check", "خطأ.dad"], "");
    assert_eq!(r.code, Some(1), "{}", r.err);
    assert!(
        r.err.contains("[ض٠٦٠٤]: الوحدة «صندوق» ليس فيها «ص»"),
        "{}",
        r.err
    );
    // ملف استورده ملف قبله في الترتيب لا يُحمَّل مرة ثانية. ويُذكر خطؤه مرة واحدة.
    std::fs::rename(dir.join("خطأ.dad"), dir.join("يستورده_غيره.dad")).expect("ملف");
    std::fs::write(dir.join("أول.dad"), "استورد يستورده_غيره\n").expect("ملف");
    let r = dad(&dir, &["check", "."], "");
    assert_eq!(r.err.matches("[ض٠٦٠٤]").count(), 1, "{}", r.err);
    let r = dad(&dir, &["check", "سليم.dad"], "");
    assert_eq!((r.code, r.err.as_str()), (Some(0), ""));
    assert_eq!(dad(&dir, &["run", "سليم.dad"], "").out, "٤\n");
}

#[test]
fn check_finds_type_errors() {
    let files = [
        ("أدوات.dad", "دالة اسم()\n    أرجع \"سلمى\"\nانتهى\n"),
        ("خطأ.dad", "استورد أدوات\nاطبع(أدوات.اسم() + ١)\n"),
        // خطأ واحد، لا خطأ نوع يتبعه.
        ("ناقص.dad", "اطبع(مجهول)\nاطبع(\"أ\" + ١)\n"),
        ("مكسور.dad", "دالة ف(\n"),
        ("يستورد_مكسوراً.dad", "استورد مكسور\nاطبع(\"أ\" + ١)\n"),
    ];
    let dir = project("check-types", &files);
    let r = dad(&dir, &["check", "خطأ.dad"], "");
    assert_eq!(r.code, Some(1), "{}", r.err);
    let want = "[ض٠٧٠٣]: العملية + لا تعمل بين نص وصحيح";
    assert!(r.err.contains(want), "{}", r.err);
    for file in ["ناقص.dad", "يستورد_مكسوراً.dad"] {
        let r = dad(&dir, &["check", file], "");
        assert!(r.code == Some(1) && !r.err.contains("ض٠٧"), "{}", r.err);
    }
    // التشغيل لا يفحص الأنواع: يعمل ما قبل السطر الخطأ.
    let r = dad(&dir, &["run", "-c", "اطبع(١)\nاطبع(\"أ\" + ١)"], "");
    assert_eq!((r.code, r.out.as_str()), (Some(1), "١\n"));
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

const FACTORIAL: &str = "دالة مضروب(ن)\n    أرجع ١ إذا ن < ٢ وإلا ن * مضروب(ن - ١)\nانتهى\n";

#[test]
fn deep_recursion_has_its_own_stack() {
    // أعمق بكثير مما يتحمله مكدس الخيط. الحساب بالباقي لأن الناتج الكامل بطيء في نسخة الفحص.
    let src = "دالة م(ن)\n    أرجع ١ إذا ن < ٢ وإلا ن * م(ن - ١) % ١٠٠٠٠٠٧\nانتهى\nاطبع(م(٥٠٠٠٠))";
    let r = dad(&project("deep", &[]), &["run", "-c", src], "");
    assert_eq!((r.code, r.err.as_str()), (Some(0), ""));
    let endless = "دالة د(ن)\n    أرجع د(ن + ١)\nانتهى\nد(٠)";
    let r = dad(&project("deep2", &[]), &["run", "-c", endless], "");
    assert_eq!(r.code, Some(1));
    assert!(
        r.err.contains("ض٠٤١١") && r.err.contains("١٠٠٠٠٠ استدعاء"),
        "{}",
        r.err
    );
}

#[test]
fn max_depth_is_adjustable() {
    let dir = project("depth", &[]);
    for engine in ["vm", "tree"] {
        let run = |n: &str| {
            let src = format!("{FACTORIAL}اطبع(مضروب({n}))");
            let args = ["run", "--interp", engine, "--max-depth", "20", "-c", &src];
            dad(&dir, &args, "")
        };
        assert_eq!(run("٢٠").out, "٢٤٣٢٩٠٢٠٠٨١٧٦٦٤٠٠٠٠\n");
        let r = run("٢١");
        assert!(r.err.contains("٢٠ استدعاء متداخل"), "{}", r.err);
    }
}

#[test]
fn repl_values_survive_collections() {
    let r = repl(
        "repl5",
        "استورد نظام\nمتغير ق = [[ع] لكل ع في مدى(٣)]\nمتغير ض = مرجع_ضعيف(ق)\n\
         نظام.اجمع()\n١ / ٠\nنظام.اجمع()\nق\nق = عدم\nنظام.اجمع()\nض.احصل() هو عدم\n\
         صنف م\n    دالة دخول(ذات)\n        أرجع ٧\n    انتهى\n    دالة خروج(ذات، أ، ب، ج)\n    انتهى\nانتهى\n\
         مع م() باسم س\n    اطبع(س)\nانتهى\n",
    );
    assert_eq!(r.out.trim_end(), "[[٠]، [١]، [٢]]\nصح\n٧", "{}", r.err);
}

#[test]
fn a_failed_task_nobody_awaited_is_reported() {
    let src = "استورد متزامن\nغير_متزامن دالة تفشل()\n    أرجع ١ / ٠\nانتهى\n\
        غير_متزامن دالة رئيسية()\n    متزامن.أنشئ_مهمة(تفشل())\n    انتظر متزامن.نم(٠)\n    أرجع \"تم\"\nانتهى\n\
        اطبع(متزامن.شغّل(رئيسية()))";
    let r = dad(&project("task", &[]), &["run", "-c", src], "");
    // تبليغ لا يوقف البرنامج.
    assert_eq!((r.code, r.out.as_str()), (Some(0), "تم\n"), "{}", r.err);
    for part in [
        "قسمة على صفر",
        "«تفشل» ولم ينتظرها أحد",
        "المهمة «تفشل» ← <سطر الأوامر>:٦",
    ] {
        assert!(r.err.contains(part), "{part}\n{}", r.err);
    }
}

/// العمّال يعملون معاً حقاً. الجهاز قد يكون مشغولاً، فنكتفي بمرة ناجحة من خمس.
#[test]
fn workers_run_in_parallel() {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if cores < 4 {
        return;
    }
    let src = "استورد توازي\nاستورد وقت\nدالة عد(ن)\n    متغير م = ٠\n    لكل س في مدى(ن)\n        م += س % ٧\n    انتهى\n    أرجع م\nانتهى\n\
        مع توازي.مجمّع_عمّال(٤) باسم م\n    م.خريطة(عد، [١] * ٤)\n    لكل _ في مدى(٥)\n        متغير ب = وقت.العداد()\n        [عد(٣٠٠٠٠٠) لكل _ في مدى(٤)]\n        متغير واحد = وقت.العداد() - ب\n        ب = وقت.العداد()\n        م.خريطة(عد، [٣٠٠٠٠٠] * ٤)\n        إذا واحد / (وقت.العداد() - ب) > ١٫٥\n            اطبع(\"أسرع\")\n            توقف\n        انتهى\n    انتهى\nانتهى";
    let r = dad(&project("speed", &[]), &["run", "-c", src], "");
    assert_eq!(r.out, "أسرع\n", "{}", r.err);
}

/// الاقتراح «اكتب في أول الملف: استورد …» يجب أن يعمل كما كُتب، ولا تنقص وحدة.
#[test]
fn library_hints_are_true() {
    let std = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    for e in std::fs::read_dir(std).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().into_owned();
        let name = dad_lexer::normalize_ident(name.trim_end_matches(".dad"));
        let known = dad_diagnostics::LIBRARY
            .iter()
            .any(|m| dad_lexer::normalize_ident(m) == name);
        assert!(known || name.starts_with('_'), "{name}");
    }
    let mut src: String = dad_diagnostics::LIBRARY
        .iter()
        .map(|m| format!("استورد {m}\n"))
        .collect();
    for (f, m) in dad_diagnostics::IN_LIBRARY {
        src += &format!("من {m} استورد {f}\n");
    }
    let r = dad(&project("hints", &[]), &["run", "-c", &src], "");
    assert!(r.code == Some(0) && r.err.is_empty(), "{}", r.err);
}

/// الأقرب أولاً، بلا فرق في الهمزات و«ال»، وكل الكلمات مطلوبة.
#[test]
fn find_searches_the_library() {
    let dir = project("find", &[]);
    let find = |words: &[&str]| dad(&dir, &[&["find"], words].concat(), "");
    let root = find(&["الجذر"]);
    assert!(root.out.starts_with("رياضيات.جذر("), "{}", root.out);
    assert!(root.out.contains("مثال: رياضيات.جذر(٩) ← ٣٫٠"));
    let every = find(&["الجذر", "--all"]);
    assert!(every.out.contains("نصوص.جذر_الكلمة"));
    let circle = find(&["مساحة", "دائرة"]);
    assert!(circle.out.starts_with("هندسة.مساحة_دائرة("));
    assert!(!circle.out.contains("مساحة_مثلث"), "{}", circle.out);
    let (some, all) = (find(&["عدد"]), find(&["عدد", "--all"]));
    assert!(some.out.contains("--all") && all.out.len() > some.out.len());
    let none = find(&["ززز"]);
    assert!(none.code == Some(1) && none.err.contains("«ززز»"));
}

/// برنامج معلّق يفشل اختباره باسمه، ولا يوقف الفحص.
#[test]
#[should_panic(expected = "لم ينتهِ خلال")]
fn a_stuck_program_is_killed() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    command.args(["run", "-c", "طالما صح\n    تجاوز\nانتهى"]);
    common::finish_in(&mut command, "", std::time::Duration::from_millis(300));
}
