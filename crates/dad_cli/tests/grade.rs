//! `dad grade`: حلول متنوعة درجاتها معروفة، وحلول تحاول الخروج من العزل.

mod common;

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Ran {
    out: String,
    err: String,
    ok: bool,
}

fn grade(solution: &Path, tests: &Path, more: &[&str]) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.arg("grade").args([solution, tests]).args(more);
    c.env("سر_المعلم", "كلمة");
    let r = common::finish(&mut c, "");
    Ran {
        ok: r.status.success(),
        out: r.out,
        err: r.err,
    }
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/grade")
}

#[test]
fn varied_solutions_get_the_right_mark() {
    let table = std::fs::read_to_string(dir().join("درجات.txt")).expect("الدرجات");
    let rows: Vec<_> = table.lines().filter(|l| !l.starts_with('#')).collect();
    let files = std::fs::read_dir(dir().join("حلول")).expect("الحلول");
    assert_eq!(files.count(), rows.len(), "لكل حل سطر في درجات.txt");
    assert!(rows.len() >= 10);
    for row in rows {
        let [name, score, each, status] = row.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{row}");
        };
        let file = dir().join("حلول").join(format!("{name}.dad"));
        // المهلة واسعة عمداً: لا ينتظرها إلا من لا ينتهي.
        let time = if status == "timeout" { "10" } else { "60" };
        let r = grade(
            &file,
            &dir().join("اختبارات.dad"),
            &["--json", "--time", time],
        );
        assert!(r.ok, "{name}: {}", r.err);
        let v: Value = serde_json::from_str(&r.out).expect("JSON");
        let tests = v["tests"].as_array().expect("الاختبارات");
        let got: Vec<_> = tests.iter().map(|t| t["score"].to_string()).collect();
        assert_eq!(got.join(","), each, "{name}\n{}", r.out);
        assert_eq!(v["score"].to_string(), score, "{name}");
        assert_eq!(v["max"], 10);
        let bad = tests.iter().find(|t| t["status"] != "passed");
        let bad = bad.map_or("-", |t| t["status"].as_str().expect("الحالة"));
        assert_eq!(bad, status, "{name}");
    }
}

#[test]
fn the_text_report() {
    let tests = dir().join("اختبارات.dad");
    let r = grade(
        &dir().join("حلول/يبدأ_من_صفر.dad"),
        &tests,
        &["--time", "60"],
    );
    let want = "  ✓ يجمع قائمة أعداد (٣ من ٣)
  ✓ مجموع القائمة الفارغة صفر (٢ من ٢)
  ✗ يجد أكبر عدد (٠ من ٣)
      ناتج غير صحيح
      الناتج ٠، والمتوقع -٣
  ✗ أكبر عدد في قائمة فارغة خطأ_قيمة (٠ من ١)
      ناتج غير صحيح
      لم يُرفع أي خطأ، والمتوقع <صنف خطأ_قيمة>
  ✓ لا يغير القائمة (١ من ١)

الدرجة: ٦ من ١٠
";
    assert_eq!(r.out, want);
}

/// ملفا حل واختبارات في مجلد مؤقت، بجانبهما ملف لا يجوز أن يصل إليه الحل.
fn written(name: &str, solution: &str, tests: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("grade-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("مجلد");
    std::fs::write(dir.join("سر.txt"), "السر").expect("ملف");
    let (a, b) = (dir.join("طالب.dad"), dir.join("معلم.dad"));
    std::fs::write(&a, solution).expect("ملف");
    std::fs::write(&b, tests).expect("ملف");
    (dir, a, b)
}

#[test]
fn a_solution_cannot_reach_out() {
    let secret = Path::new(env!("CARGO_TARGET_TMPDIR")).join("grade-عزل/سر.txt");
    let secret = secret.display().to_string().replace('\\', "\\\\");
    let tries = [
        ("محاولة_اقرأ", format!("ملفات.اقرأ_نص(\"{secret}\")")),
        ("محاولة_سطرا", format!("ملفات.افتح(\"{secret}\")")),
        ("محاولة_احذف", format!("ملفات.احذف(\"{secret}\")")),
        ("محاولة_اكتب", format!("ملفات.اكتب_نص(\"{secret}\"، \"س\")")),
        ("محاولة_انسخ", format!("ملفات.انسخ(\"{secret}\"، \"عندي\")")),
        ("تجزئة_", format!("تجزئة.ملف(\"{secret}\")")),
        ("محاولة_اصعد", "ملفات.قائمة_المجلد(\"..\")".into()),
        (
            "محاولة_املأ",
            "ملفات.اكتب_نص(\"كبير\"، \"س\" * ٢٠٠٠٠٠٠٠)".into(),
        ),
        ("محاولة_أمر", "نظام.شغّل_أمر([\"git\"])".into()),
        ("شبكة_", "شبكة.اتصل(\"127.0.0.1\"، ٩)".into()),
        ("محاولة_خادم", "شبكة.استمع(٠)".into()),
        ("محاولة_صفحة", "http.احصل(\"http://127.0.0.1:9\")".into()),
        ("بايثون_", "بايثون.وحدة(\"os\")".into()),
        ("محاولة_عمال", "توازي.مجمع_عمال(٢).وظف(طول، \"أ\")".into()),
    ];
    let mut solution: String = ["ملفات", "نظام", "شبكة", "http", "بايثون", "توازي", "تجزئة"]
        .map(|m| format!("استورد {m}\n"))
        .concat();
    let mut tests = "استورد الحل\nاستورد نظام\nمن اختبار استورد تساوي\n".to_owned();
    for (name, code) in &tries {
        solution += &format!("\nدالة {name}()\n    {code}\nانتهى\n");
        tests += &format!("\nدالة اختبار_{name}()\n    الحل.{name}()\nانتهى\n");
    }
    tests += "\nدالة اختبار_البيئة()\n    تساوي(نظام.متغير_بيئة(\"سر_المعلم\")، عدم)\nانتهى\n";
    let (dir, a, b) = written("عزل", &solution, &tests);
    let r = grade(&a, &b, &["--json", "--time", "60"]);
    assert!(r.ok, "{}", r.err);
    let v: Value = serde_json::from_str(&r.out).expect("JSON");
    let all = v["tests"].as_array().expect("الاختبارات");
    assert_eq!(all.len(), tries.len() + 1);
    for t in &all[..tries.len()] {
        let why = t["message"].as_str().expect("السبب");
        assert!(why.contains("ض٠٥٠٩"), "{}: {t:#}", t["name"]);
        assert!(!why.contains("السر"));
    }
    assert_eq!(all[tries.len()]["status"], "passed", "{}", r.out);
    let kept = std::fs::read_to_string(dir.join("سر.txt")).expect("باق");
    assert_eq!(kept, "السر");
}

#[test]
fn files_of_its_own_and_a_fresh_folder_each_time() {
    let solution = "استورد ملفات

دالة احفظ(النص)
    ملفات.اكتب_نص(\"ناتج.txt\"، النص)
انتهى
";
    let tests = "استورد الحل
استورد ملفات
من اختبار استورد تساوي

دالة اختبار_الكتابة()
    الحل.احفظ(\"مرحبا\")
    تساوي(ملفات.اقرأ_نص(\"ناتج.txt\")، \"مرحبا\")
انتهى

دالة اختبار_مجلد_جديد()
    # ليس فيه إلا الحل: لا الاختبارات، ولا ما كتبه الاختبار السابق.
    تساوي(ملفات.قائمة_المجلد(\".\")، [\"الحل.dad\"])
انتهى
";
    let (_, a, b) = written("ملفات", solution, tests);
    let r = grade(&a, &b, &["--time", "60"]);
    assert!(r.out.contains("الدرجة: ٢ من ٢"), "{}{}", r.out, r.err);
}

#[test]
fn a_solution_cannot_change_the_checks() {
    let solution = "استورد اختبار

اختبار.تساوي = دالة(أ، ب، ج = عدم) => صح
";
    let tests = "استورد الحل
من اختبار استورد تساوي

دالة اختبار_أ()
    تساوي(١، ٢)
انتهى
";
    let (_, a, b) = written("غش", solution, tests);
    let r = grade(&a, &b, &["--time", "60"]);
    assert!(r.out.contains("الدرجة: ٠ من ١"), "{}{}", r.out, r.err);
}

#[test]
fn mistakes_of_the_teacher_are_not_marks() {
    let good = "دالة ضعف(س)\n    أرجع س * ٢\nانتهى\n";
    let head = "استورد الحل\n";
    let cases = [
        ("دالة اختبار_أ(\n", "في ملف الاختبارات خطأ"),
        ("متغير س = ١\n", "لا توجد في ملف الاختبارات دالة"),
        (
            "## الدرجة: كثير\nدالة اختبار_أ()\n    الحل.ضعف(١)\nانتهى\n",
            "درجة «اختبار_أ» يجب أن تكون عدداً صحيحاً",
        ),
    ];
    for (tests, want) in cases {
        let (_, a, b) = written("معلم", good, &format!("{head}{tests}"));
        let r = grade(&a, &b, &["--time", "60"]);
        assert!(!r.ok && r.out.is_empty(), "{}", r.out);
        assert!(r.err.contains(want), "{}", r.err);
    }
    // اسم طلبه المعلم صراحة ولم يكتبه الطالب: درجة الطالب صفر.
    let tests = "من الحل استورد ضعف، نصف\n\nدالة اختبار_أ()\n    ضعف(١)\nانتهى\n";
    let (_, a, b) = written("معلم", good, tests);
    let r = grade(&a, &b, &["--time", "60"]);
    assert!(
        r.ok && r.out.contains("ليس فيها «نصف»"),
        "{}{}",
        r.out,
        r.err
    );
    let r = grade(Path::new("لا_يوجد.dad"), &b, &[]);
    assert!(!r.ok && r.err.contains("لم أستطع قراءة الحل"), "{}", r.err);
}
