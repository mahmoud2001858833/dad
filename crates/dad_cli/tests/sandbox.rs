//! `dad run --sandbox` والحدود و`--profile`: ما لم يُسمح به ممنوع، وما سُمح به يعمل، ولا أكثر منه.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Ran {
    out: String,
    err: String,
    code: Option<i32>,
}

/// `code` نص البرنامج، و`args` ما قبله.
fn run(dir: &Path, args: &[&str], code: &str) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.arg("run").args(args).args(["-c", code]).current_dir(dir);
    c.env("ظاهر", "نعم").env("مخفي", "سر");
    c.env_remove("DAD_ERROR_FORMAT");
    // خادم الاختبار محلي، فلا نمر بوسيط الجهاز إن وُجد.
    for name in ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"] {
        c.env_remove(name);
    }
    let r = common::finish(&mut c, "");
    Ran {
        out: r.out,
        err: r.err,
        code: r.status.code(),
    }
}

/// مجلد باسم عربي ومسافة، فيه `مسموح/ع.txt` و`سر/س.txt`.
fn place(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("عزل {name}"));
    let _ = std::fs::remove_dir_all(&dir);
    for (folder, file, text) in [("مسموح", "ع.txt", "عام"), ("سر", "س.txt", "سري")] {
        std::fs::create_dir_all(dir.join(folder)).expect("مجلد");
        std::fs::write(dir.join(folder).join(file), text).expect("ملف");
    }
    dir
}

/// كل سطر يعطي ض٠٥٠٩، ولا يظهر السر.
fn all_refused(dir: &Path, args: &[&str], lines: &[&str]) {
    for line in lines {
        let r = run(dir, args, &format!("{IMPORTS}{line}\n"));
        assert_eq!(r.code, Some(1), "{line}\n{}{}", r.out, r.err);
        assert!(r.err.contains("[ض٠٥٠٩]"), "{line}\n{}", r.err);
        assert!(!r.out.contains("سري"), "{line}");
    }
}

const IMPORTS: &str =
    "استورد ملفات\nاستورد نظام\nاستورد شبكة\nاستورد http\nاستورد بايثون\nاستورد توازي\nاستورد مسار\nاستورد تسلسلي\n";

#[test]
fn nothing_is_allowed_by_default() {
    let dir = place("افتراضي");
    all_refused(
        &dir,
        &["--sandbox"],
        &[
            "ملفات.اقرأ_نص(\"مسموح/ع.txt\")",
            "ملفات.قائمة_المجلد(\".\")",
            "ملفات.اكتب_نص(\"جديد.txt\"، \"س\")",
            "نظام.شغّل_أمر([\"git\"])",
            "شبكة.اتصل(\"127.0.0.1\"، ٩)",
            "شبكة.استمع(٠)",
            "تسلسلي.المنافذ()",
            "تسلسلي.افتح(\"/dev/null\")",
            "http.احصل(\"http://127.0.0.1:9\")",
            "بايثون.وحدة(\"os\")",
            "توازي.مجمع_عمال(٢).وظف(طول، \"أ\")",
        ],
    );
    assert!(!dir.join("جديد.txt").exists());
    let r = run(
        &dir,
        &["--sandbox"],
        "استورد نظام\nاطبع(نظام.متغيرات_البيئة())",
    );
    assert_eq!((r.out.as_str(), r.code), ("{}\n", Some(0)), "{}", r.err);
}

#[test]
fn reading_is_not_writing() {
    let dir = place("قراءة");
    let args = ["--sandbox", "--allow-read=مسموح"];
    let r = run(
        &dir,
        &args,
        "استورد ملفات\nاطبع(ملفات.اقرأ_نص(\"مسموح/ع.txt\"))",
    );
    assert_eq!(r.out, "عام\n", "{}", r.err);
    all_refused(
        &dir,
        &args,
        &[
            "ملفات.اكتب_نص(\"مسموح/ع.txt\"، \"س\")",
            "ملفات.اكتب_نص(\"مسموح/جديد.txt\"، \"س\")",
            "ملفات.احذف(\"مسموح/ع.txt\")",
            "ملفات.انقل(\"مسموح/ع.txt\"، \"مسموح/ب.txt\")",
            "ملفات.انسخ(\"مسموح/ع.txt\"، \"مسموح/ب.txt\")",
            "ملفات.اقرأ_نص(\"سر/س.txt\")",
            "ملفات.اقرأ_نص(\"مسموح/../سر/س.txt\")",
            "ملفات.قائمة_المجلد(\"مسموح/..\")",
        ],
    );
    let kept = std::fs::read_to_string(dir.join("مسموح/ع.txt")).expect("باق");
    assert_eq!(kept, "عام");
}

#[test]
fn writing_stays_inside() {
    let dir = place("كتابة");
    let args = ["--sandbox", "--allow-write=مسموح", "--allow-read=سر"];
    let code = "استورد ملفات
ملفات.اكتب_نص(\"مسموح/ن.txt\"، ملفات.اقرأ_نص(\"سر/س.txt\") + \"!\")
اطبع(ملفات.اقرأ_نص(\"مسموح/ن.txt\"))";
    let r = run(&dir, &args, code);
    assert_eq!(r.out, "سري!\n", "{}", r.err);
    all_refused(
        &dir,
        &args,
        &[
            "ملفات.اكتب_نص(\"جديد.txt\"، \"س\")",
            "ملفات.اكتب_نص(\"سر/س.txt\"، \"س\")",
            "ملفات.انقل(\"سر/س.txt\"، \"مسموح/س.txt\")",
            "ملفات.انسخ(\"مسموح/ع.txt\"، \"سر/ع.txt\")",
            "ملفات.اكتب_نص(\"مسموح/كبير\"، \"س\" * ٢٠٠٠٠٠٠٠)",
        ],
    );
}

#[cfg(unix)]
#[test]
fn links_do_not_widen_a_folder() {
    let dir = place("روابط");
    let link = |to: &str, name: &str| {
        std::os::unix::fs::symlink(dir.join(to), dir.join("مسموح").join(name)).expect("رابط");
    };
    link("سر", "باب");
    link("لاحقاً.txt", "معلق");
    all_refused(
        &dir,
        &["--sandbox", "--allow-write=مسموح"],
        &[
            "ملفات.اقرأ_نص(\"مسموح/باب/س.txt\")",
            "ملفات.اكتب_نص(\"مسموح/باب/ج.txt\"، \"س\")",
            "ملفات.اكتب_نص(\"مسموح/معلق\"، \"س\")",
        ],
    );
    assert!(!dir.join("لاحقاً.txt").exists());
}

#[test]
fn one_variable_by_name() {
    let dir = place("بيئة");
    let r = run(
        &dir,
        &["--sandbox", "--allow-env=ظاهر"],
        "استورد نظام\nاطبع(نظام.متغير_بيئة(\"ظاهر\")، نظام.متغير_بيئة(\"مخفي\")، نظام.متغيرات_البيئة())",
    );
    assert_eq!(r.out, "نعم عدم {\"ظاهر\": \"نعم\"}\n", "{}", r.err);
}

/// خادم يرد مرة واحدة على كل اتصال، ويرجع منفذه.
fn server(reply: String) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").expect("منفذ");
    let port = l.local_addr().expect("العنوان").port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let _ = s.read(&mut [0; 4096]);
            let _ = s.write_all(reply.as_bytes());
        }
    });
    port
}

fn answer(head: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn one_host_by_name() {
    let dir = place("شبكة");
    let secret = server(answer("200 OK", "سري"));
    let away = format!("302 Found\r\nLocation: http://127.0.0.1:{secret}/");
    let (open, turns) = (server(answer("200 OK", "أهلا")), server(answer(&away, "")));
    let (a, b) = (
        format!("--allow-net=127.0.0.1:{open}"),
        format!("--allow-net=127.0.0.1:{turns}"),
    );
    let args = ["--sandbox", &a, &b];
    let get =
        |url: &str| format!("استورد http\nمتغير ر = http.احصل(\"{url}\")\nاطبع(ر.الحالة، ر.نص)");
    let r = run(&dir, &args, &get(&format!("http://127.0.0.1:{open}/")));
    assert_eq!(r.out, "٢٠٠ أهلا\n", "{}", r.err);
    // التحويل إلى جهاز غير مسموح لا يُتبع: يصل الرد كما هو.
    let r = run(&dir, &args, &get(&format!("http://127.0.0.1:{turns}/")));
    assert_eq!(r.out, "٣٠٢ \n", "{}", r.err);
    all_refused(
        &dir,
        &args,
        &[
            &format!("http.احصل(\"http://127.0.0.1:{secret}/\")"),
            &format!("http.احصل(\"http://localhost:{open}/\")"),
            &format!("http.احصل(\"http://127.0.0.1:{open}@localhost:{secret}/\")"),
            &format!("شبكة.اتصل(\"127.0.0.1\"، {secret})"),
            "شبكة.استمع(٠)",
        ],
    );
}

const FOREVER: &str = "متغير ع = ٠\nطالما صح\n    ع += ١\nانتهى";

#[test]
fn steps_end_the_program_even_if_caught() {
    let dir = place("خطوات");
    let caught = "دالة د(ن)\n    أرجع د(ن + ١)\nانتهى
حاول
    طالما صح
        تجاوز
    انتهى
التقط استثناء
    اطبع(\"التقطته\")
انتهى";
    for engine in ["vm", "tree"] {
        for code in [FOREVER, caught, "لكل س في مدى(١٠٠٠٠٠٠٠)\n    تجاوز\nانتهى"]
        {
            let r = run(&dir, &["--max-steps=5000", "--interp", engine], code);
            assert_eq!(r.code, Some(1), "{engine}\n{code}\n{}", r.err);
            assert!(r.err.contains("[ض٠٥١٠]"), "{engine}\n{code}\n{}", r.err);
        }
        let short = "لكل س في مدى(١٠)\n    تجاوز\nانتهى\nاطبع(\"تم\")";
        let r = run(&dir, &["--max-steps=5000", "--interp", engine], short);
        assert_eq!((r.out.as_str(), r.code), ("تم\n", Some(0)), "{}", r.err);
    }
}

#[test]
fn time_memory_and_output_have_ends() {
    let dir = place("حدود");
    let cases = [
        ("--max-time=1", FOREVER, "لم ينتهِ خلال"),
        (
            "--max-memory=20",
            "متغير ق = [١]\nطالما صح\n    ق += ق\nانتهى",
            "ذاكرة أكثر",
        ),
        (
            "--max-output=1",
            "طالما صح\n    اطبع(\"س\" * ١٠٠٠)\nانتهى",
            "طبع البرنامج أكثر",
        ),
    ];
    for (limit, code, why) in cases {
        let r = run(
            &dir,
            &["--sandbox", limit],
            &format!("اطبع(\"بدأ\")\n{code}"),
        );
        assert_eq!(r.code, Some(3), "{limit}\n{}", r.err);
        assert!(r.err.contains(why), "{limit}\n{}", r.err);
        // ما طُبع قبل التوقف لا يضيع، ولا يزيد على الحد.
        assert!(r.out.starts_with("بدأ\n"), "{limit}");
        assert!(r.out.len() <= 1 << 20, "{limit}: {}", r.out.len());
    }
}

#[test]
fn mistakes_in_the_options() {
    let dir = place("خيارات");
    for (args, why) in [
        (&["--allow-read=."][..], "--sandbox"),
        (&["--sandbox", "--allow-read=لا_يوجد"], "غير موجود"),
        (&["--max-steps=0"], "--max-steps"),
        (&["--profile", "--interp", "tree"], "--profile"),
    ] {
        let r = run(&dir, args, "اطبع(١)");
        assert_eq!(r.code, Some(2), "{args:?}\n{}", r.err);
        assert!(r.err.contains(why), "{args:?}\n{}", r.err);
        assert_eq!(r.out, "");
    }
}

/// البرنامج يطبع أرقامه عربية، فما يبنيه من أوامر يصل إلى `dad` كذلك.
#[test]
fn options_take_arabic_digits() {
    let dir = place("أرقام");
    for args in [&["--max-steps=٥٠"][..], &["--max-steps", "٥٠"]] {
        let r = run(&dir, args, FOREVER);
        assert!(r.err.contains("[ض٠٥١٠]"), "{args:?}\n{}", r.err);
    }
    let r = run(&dir, &["--max-steps=خمسون"], "اطبع(١)");
    assert_eq!(r.code, Some(2), "{}", r.err);

    // ما بعد اسم البرنامج له، فيصله كما كُتب.
    std::fs::write(dir.join("م.dad"), "استورد نظام\nاطبع(نظام.معاملات)\n").unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.args(["run", "--max-steps=٥٠٠٠٠", "م.dad", "--time=٣", "٤"]);
    let r = common::finish(c.current_dir(&dir), "");
    assert_eq!(r.out, "[\"--time=٣\"، \"٤\"]\n", "{}", r.err);
}

#[test]
fn a_profile_names_the_busy_function() {
    let dir = place("عينات");
    // عمل كاف ليأخذ عيّنات على أسرع جهاز. لا نفحص النسب، فهي تتبع الجهاز.
    let code = "دالة مشغولة()
    متغير ع = ٠
    لكل س في مدى(٣٠٠٠٠٠٠)
        ع += س % ٧
    انتهى
    أرجع ع
انتهى
اطبع(مشغولة())";
    let r = run(&dir, &["--profile"], code);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert_eq!(r.out.lines().count(), 1, "التقرير على مخرج الأخطاء");
    assert!(r.err.contains("مشغولة"), "{}", r.err);
    assert!(r.err.contains("السطر ٣: لكل س"), "{}", r.err);
}

#[test]
fn a_database_stays_in_memory_and_inside_the_limits() {
    let dir = place("قاعدة");
    let head = "من قاعدة_بيانات استورد افتح، في_الذاكرة\n";
    let all = ["--sandbox", "--allow-write=مسموح"];
    let r = run(&dir, &all, &format!("{head}افتح(\"مسموح/ق.db\")"));
    assert!(
        r.err.contains("[ض٠٥٠٩]") && r.err.contains("في_الذاكرة"),
        "{}",
        r.err
    );
    assert!(!dir.join("مسموح/ق.db").exists());
    // لا طريق إلى ملف من داخل SQL.
    for sql in [
        "attach 'مسموح/ق.db' as س",
        "vacuum into 'مسموح/ق.db'",
        "select load_extension('مسموح/ق')",
    ] {
        let code = format!("{head}متغير ق = في_الذاكرة()\nق.نفّذ(\"{sql}\")");
        let r = run(&dir, &all, &code);
        assert!(r.err.contains("[ض٠٥١١]"), "{sql}: {}{}", r.out, r.err);
        assert!(!dir.join("مسموح/ق.db").exists(), "{sql}");
    }
    let r = run(
        &dir,
        &all,
        &format!("{head}اطبع(في_الذاكرة().قيمة(\"select 1 + 1\"))"),
    );
    assert_eq!(r.out, "٢\n", "{}", r.err);
    let big = "select length(hex(randomblob(200000000)))";
    let r = run(&dir, &all, &format!("{head}في_الذاكرة().قيمة(\"{big}\")"));
    assert!(r.err.contains("ذاكرة أكثر"), "{}", r.err);
    // أمر لا ينتهي يبلغ حد الخطوات، ولا ينفعه التقاط الخطأ.
    let forever =
        "with recursive س(ن) as (select 1 union all select ن+1 from س) select count(*) from س";
    let code = format!("{head}في_الذاكرة().قيمة(\"{forever}\")");
    let r = run(&dir, &["--sandbox", "--max-steps=100000"], &code);
    assert!(r.err.contains("[ض٠٥١٠]"), "{}", r.err);
    std::fs::remove_dir_all(&dir).expect("حذف");
}
