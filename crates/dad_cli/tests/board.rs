//! `dad board`: البرنامج المترجم يفعل ما يفعله `dad run` نفسه.
//!
//! كل برنامج في tests/board يعمل مرتين: في مشهد محاكاة في ضاد، ومترجماً إلى C++ على لوحة وهمية من
//! tests/board/fake. ونقارن ما طبعاه وما حدث على كل رجل ومتى. ثم نقارن ناتج اللوحة بالملف المتوقع.
//! والمشهد في أول البرنامج تعليقات:
//!
//! ```text
//! # مدة: ٥٠٠٠              ينتهي المشهد بعدها
//! # أمر: ٢٠٠ اذهب ١٠ ٢٠     أمر يصل عند ٢٠٠ مللي ثانية
//! # ضغطة: ٤ ٥٠٠ ٩٠٠         المفتاح ٤ مضغوط من ٥٠٠ إلى ٩٠٠
//! # مغلق: ٤                 المفتاح ٤ مغلق عادة
//! # حساس: ٣٤ ٢٠٠٠ ١٠٠       يقرأ ٢٠٠٠ من ١٠٠ فما بعدها
//! ```

mod common;

use common::{finish, root, skipped, Ran, Scratch};
use std::path::{Path, PathBuf};
use std::process::Command;

fn dad(dir: &Path, args: &[&str]) -> Ran {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
    c.args(args).current_dir(dir).env("NO_COLOR", "1");
    finish(&mut c, "")
}

/// مترجم C++ على هذا الجهاز، أو None بعد أن نكتب أن الاختبار تُخطي.
fn compiler(test: &str) -> Option<&'static str> {
    // في ويندوز أكثر من واحد، ولكل منها خيارات. ويكفينا ماك ولينكس.
    let found = ["c++", "g++", "clang++"].into_iter().find(|c| {
        let r = Command::new(c).arg("--version").output();
        cfg!(unix) && r.is_ok_and(|o| o.status.success())
    });
    if found.is_none() {
        skipped(&format!("{test} يحتاج مترجم C++"));
    }
    found
}

fn western(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '٠'..='٩' => char::from(b'0' + (c as u32 - '٠' as u32) as u8),
            c => c,
        })
        .collect()
}

/// المشهد: أسطر لبرنامج ضاد، ومعاملات للوحة الوهمية.
fn scene(src: &str) -> (String, Vec<String>) {
    let mut lines = String::new();
    let mut args = vec![];
    let mut limit = "20000".to_owned();
    for l in src.lines().map_while(|l| l.strip_prefix("# ")) {
        let Some((kind, rest)) = l.split_once(": ") else {
            continue;
        };
        let word: Vec<_> = rest.split(' ').map(western).collect();
        match kind {
            "مدة" => limit = word[0].clone(),
            "مغلق" => args.extend(["closed".to_owned(), word[0].clone()]),
            "ضغطة" => {
                lines += &format!("متحكم.مشهد_ضغطة({})\n", word.join("، "));
                args.push("press".into());
                args.extend(word);
            }
            "حساس" => {
                lines += &format!("متحكم.مشهد_قراءة({})\n", word.join("، "));
                args.push("reading".into());
                args.extend(word);
                if rest.split(' ').count() == 2 {
                    args.push("0".into());
                }
            }
            "أمر" => {
                let (at, text) = rest.split_once(' ').unwrap();
                let at = western(at);
                lines += &format!("متحكم.مشهد_أمر(\"{text}\"، عند = {at})\n");
                args.extend(["command".to_owned(), at, text.to_owned()]);
            }
            _ => {}
        }
    }
    args.extend(["limit".to_owned(), limit.clone()]);
    (
        format!("استورد متحكم\nمتحكم.ابدأ_مشهد({limit})\n{lines}"),
        args,
    )
}

/// ما يفعله البرنامج في محاكاة ضاد.
fn simulated(dir: &Path, src: &str) -> String {
    let (scene, _) = scene(src);
    std::fs::write(dir.join("برنامج_اللوحة.dad"), src).unwrap();
    let driver = format!(
        "{scene}\
        متغير النهاية = \"انتهى البرنامج\"\n\
        حاول\n    استورد برنامج_اللوحة\n\
        التقط متحكم.خطأ_انتهى_المشهد\n    النهاية = \"انتهى المشهد\"\n\
        التقط خطأ\n    النهاية = \"توقف\"\n\
        انتهى\n\
        اطبع(\"──\"، النهاية)\n\
        لكل س في متحكم.ما_حدث()\n    اطبع(س)\nانتهى\n"
    );
    std::fs::write(dir.join("المشهد.dad"), driver).unwrap();
    let r = dad(dir, &["run", "المشهد.dad"]);
    assert!(r.status.success(), "{}\n{}", r.out, r.err);
    r.out
}

/// ما يفعله البرنامج المترجم على اللوحة الوهمية.
fn translated(dir: &Path, src: &str, compiler: &str) -> String {
    std::fs::write(dir.join("program.dad"), src).unwrap();
    let r = dad(dir, &["board", "program.dad"]);
    assert!(r.status.success(), "{}\n{}", r.out, r.err);
    let sketch = dir.join("program_esp32");
    let fake = root().join("tests/board/fake");
    let program = dir.join("program");
    let mut c = Command::new(compiler);
    // أقدم نسخة من لغة C++ في أدوات ESP32 التي ما زالت تُستعمل.
    c.args(["-std=gnu++11", "-Wall", "-Wextra", "-Werror"])
        .args(["-Wno-unused-function", "-Wno-unused-value"])
        .args(["-Wno-unused-but-set-variable", "-Wno-unused-variable"])
        .args(["-fsanitize=undefined", "-fno-sanitize-recover=undefined"])
        .arg("-DSKETCH=\"program_esp32.ino\"")
        .arg("-I")
        .arg(&fake)
        .arg("-I")
        .arg(&sketch)
        .arg(fake.join("main.cpp"))
        .arg("-o")
        .arg(&program);
    let r = finish(&mut c, "");
    let ino = std::fs::read_to_string(sketch.join("program_esp32.ino")).unwrap();
    assert!(r.status.success(), "{}\n{ino}", r.err);
    let (_, args) = scene(src);
    let r = finish(Command::new(&program).args(args), "");
    assert!(r.status.success(), "{}\n{}\n{ino}", r.out, r.err);
    r.out
}

/// بعد خطأ عادي تطفئ اللوحة مخارجها وتذكر السبب، ومحاكاة ضاد تكتفي بالخطأ. فنقارن ما قبله.
/// أما زر الطوارئ فهو نفسه في الاثنين، ولا يزيد إلا سطر السبب.
fn comparable(out: &str) -> String {
    let emergency = out.contains("ضُغط زر الطوارئ");
    let mut lines = vec![];
    for l in out.lines() {
        if l.starts_with("[توقف]") {
            continue;
        }
        lines.push(l);
        if l == "── توقف" && !emergency {
            break;
        }
    }
    lines.join("\n")
}

fn check(name: &str, src: &str, compiler: &str) -> Result<String, String> {
    let dir = Scratch::new(&format!("board-{name}"));
    let board = translated(&dir.0, src, compiler);
    let mut here = simulated(&dir.0, src);
    if !board.contains("ضُغط زر الطوارئ") {
        here = comparable(&here);
    }
    let there = comparable(&board);
    if here.trim_end() != there.trim_end() {
        return Err(format!(
            "── {name}: يختلفان\n── في ضاد:\n{here}\n── على اللوحة:\n{there}"
        ));
    }
    Ok(board)
}

/// يوزّع العمل على أربعة خيوط: كل برنامج يحتاج تشغيل مترجم C++.
fn all_of<T: Sync>(items: &[T], f: impl Fn(&T) -> Result<(), String> + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let bad = std::sync::Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(x) =
                    items.get(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
                {
                    if let Err(e) = f(x) {
                        bad.lock().unwrap().push(e);
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "\n{}", bad.join("\n\n"));
}

#[test]
fn the_board_does_what_dad_run_does() {
    let Some(compiler) = compiler("the_board_does_what_dad_run_does") else {
        return;
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(root().join("tests/board"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "dad"))
        .collect();
    files.sort();
    assert!(files.len() >= 6);
    all_of(&files, |path| {
        let src = std::fs::read_to_string(path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let out = check(&name, &src, compiler)?;
        let expected = path.with_extension("out");
        if std::env::var_os("DAD_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(&expected, &out).unwrap();
        }
        let want = std::fs::read_to_string(&expected).unwrap_or_default();
        if want.replace("\r\n", "\n") != out {
            return Err(format!("── {name}: تغيّر الناتج\n{out}"));
        }
        Ok(())
    });
}

/// ما يوقف البرنامج في ضاد يوقف اللوحة، وتذكر السطر نفسه.
#[test]
fn the_board_stops_where_dad_run_stops() {
    let Some(compiler) = compiler("the_board_stops_where_dad_run_stops") else {
        return;
    };
    let cases = [
        ("اطبع(١)\nمتغير ص = ٠\nاطبع(٧ // ص)", "٣: القسمة على صفر"),
        ("متغير ص = ٠٫٠\nاطبع(١ / ص)", "٢: القسمة على صفر"),
        ("متغير ق = [١، ٢]\nمتغير م = ٢\nاطبع(ق[م])", "٣: لا عنصر برقم ٢، والطول ٢"),
        ("متغير ق = [١، ٢]\nمتغير م = -٣\nق[م] = ٥", "٣: لا عنصر برقم -٣، والطول ٢"),
        ("متغير س = \"١٢أ\"\n\nاطبع(عدد(س))", "٣: «١٢أ» ليس عدداً صحيحاً"),
        ("متغير س = \"٣.٥.١\"\nاطبع(عشري(س))", "٢: «٣.٥.١» ليس عدداً"),
        (
            "متغير ق = [١، ٢]\nلكل س في ق\n    اطبع(س)\n    ق.أضف(س)\nانتهى",
            "٤: لا يمكن إضافة عناصر أو حذفها من القائمة أثناء المرور عليها",
        ),
        ("متغير س = ١e٣٠٠\nاطبع(س * س)", "٢: الناتج أكبر مما يمكن حسابه"),
        (
            "من رياضيات استورد جذر\nمتغير س = -٤\nاطبع(جذر(س))",
            "٣: لا يوجد جذر حقيقي لعدد سالب",
        ),
        ("متغير س = ٣\nأكد س > ٥", "٢: لم يتحقق الشرط: س > ٥"),
        ("متغير س = ٣\nأكد س > ٥، \"صغير {س}\"", "٢: صغير ٣"),
        (
            "دالة افحص(س: صحيح)\n    إذا س > ٢\n        ارفع خطأ_قيمة(\"كبير: {س}\")\n    انتهى\nانتهى\nافحص(١)\nافحص(٩)",
            "٣: كبير: ٩",
        ),
        (
            "من متحكم استورد مخرج\nثابت ض = مخرج(٢)\nض.شغّل()\nمتغير ن = ١٫٥\nض.شدة(ن)",
            "٥: الشدة نسبة من ٠ إلى ١، لا ١٫٥",
        ),
        (
            "من متحكم استورد مخرج\nمتغير ر = ٢\nثابت أ = مخرج(ر)\nثابت ب = مخرج(ر)",
            "٤: الرجل ٢ مستعملة من قبل، ولكل قطعة رجل وحدها",
        ),
        (
            "من متحكم استورد مخرج\nمتغير ر = ٣٥\nثابت أ = مخرج(ر)",
            "٣: الرجل ٣٥ لا تصلح لهذه القطعة",
        ),
        (
            "من متحكم استورد محرك_خطوة\nثابت م = محرك_خطوة(٢٦، ٢٧)\nم.عطّل()",
            "٣: لم تذكر رجل التفعيل لهذا المحرك، وهي ثالث ما يأخذه محرك_خطوة",
        ),
        (
            "من متحكم استورد انتظر_مللي\nمتغير ز = -١\nانتظر_مللي(ز)",
            "٣: مدة الانتظار لا تكون سالبة: -١",
        ),
        (
            "متغير خ = ٠\nلكل س في مدى(١، ٥، خ)\n    اطبع(س)\nانتهى",
            "٢: خطوة المدى لا تكون صفراً",
        ),
    ];
    let cases: Vec<_> = cases.iter().enumerate().collect();
    all_of(&cases, |(i, (src, want))| {
        let out = check(&format!("stop-{i}"), src, compiler)?;
        if !out.contains(&format!("[توقف] السطر {want}\n")) {
            return Err(format!("── {src}\nانتظرنا: {want}\n{out}"));
        }
        Ok(())
    });
}

/// الصحيح في ضاد بلا حد. فإن تجاوز ٦٤ بتاً توقفت اللوحة، ولم تكمل بعدد خاطئ.
#[test]
fn a_number_too_big_for_the_board_stops_it() {
    let Some(compiler) = compiler("a_number_too_big_for_the_board_stops_it") else {
        return;
    };
    let cases = [
        "متغير س = ٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧\nاطبع(س)\nاطبع(س + ١)",
        "متغير س = -٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧\nاطبع(س)\nاطبع(س - ٢)",
        "متغير س = ٤٠٠٠٠٠٠٠٠٠\nاطبع(س)\nاطبع(س * س)",
        "متغير س = ١٠\nاطبع(س)\nاطبع(س ** ١٩)",
        "متغير س = \"٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩٩\"\nاطبع(س)\nاطبع(عدد(س))",
        "متغير س = ١e١٩\nاطبع(س)\nاطبع(عدد(س))",
    ];
    all_of(&cases, |src| {
        let dir = Scratch::new(&format!("board-big-{}", src.len()));
        let out = translated(&dir.0, src, compiler);
        let want = "[توقف] السطر ٣: الناتج أكبر من العدد الصحيح على اللوحة (٦٤ بتاً)\n── توقف\n";
        if !out.ends_with(want) || out.lines().count() != 3 {
            return Err(format!("── {src}\n{out}"));
        }
        Ok(())
    });
}

/// ما نعطيه للمستخدم ليجربه يُترجم أيضاً: المثال، وبرامج الدليل.
#[test]
fn what_we_show_the_user_runs_on_the_board() {
    let Some(compiler) = compiler("what_we_show_the_user_runs_on_the_board") else {
        return;
    };
    let example = root().join("examples/stdlib/مثال_متحكم.dad");
    let guide = std::fs::read_to_string(root().join("docs/guides/board.md")).unwrap();
    let mut all = vec![std::fs::read_to_string(example).unwrap()];
    for block in guide.split("```dad").skip(1) {
        let (_, src) = block.split_once('\n').unwrap();
        let src = src.split("```").next().unwrap();
        // برنامج الحاسوب ومشهد المحاكاة ليسا للوحة.
        if !src.starts_with("استورد") {
            all.push(src.to_owned());
        }
    }
    assert_eq!(all.len(), 4);
    // مفاتيح برنامج الروبوت وأمره. ولا تضر غيره.
    let scene =
        "# مغلق: ١٣\n# ضغطة: ٣٢ ٣٠٠ ٦٠٠\n# ضغطة: ٣٣ ٩٠٠ ١٢٠٠\n# أمر: ٠ اذهب ٤٠٠ ١٠٠\n# أمر: ٩ س\n";
    let all = all.into_iter().map(|src| format!("{scene}{src}"));
    let all: Vec<_> = all.into_iter().enumerate().collect();
    all_of(&all, |(i, src)| {
        check(&format!("shown-{i}"), src, compiler).map(|_| ())
    });
}

/// ما لا يستطيعه `dad board` يقوله قبل الترجمة: الرمز، والسطر، والبديل.
#[test]
fn what_the_board_cannot_do_is_an_error() {
    let dir = Scratch::new("board-errors");
    let cases = [
        ("متغير ق = {\"أ\": ١}", "ض٠٩٠١", 1, "القواميس"),
        ("متغير ق = [س لكل س في مدى(٣)]", "ض٠٩٠١", 1, "ابدأ بقائمة فارغة"),
        ("صنف أ\n    تجاوز\nانتهى", "ض٠٩٠١", 1, "الأصناف"),
        ("حاول\n    اطبع(١)\nالتقط خطأ_قيمة\n    اطبع(٢)\nانتهى", "ض٠٩٠١", 1, "هل_عدد"),
        ("استورد وقت\nوقت.نم(١)", "ض٠٩٠١", 1, "متحكم.انتظر_مللي"),
        ("استورد شبكة\nاطبع(١)", "ض٠٩٠١", 1, "شبكة"),
        ("استورد متحكم\nمتحكم.ابدأ_مشهد()", "ض٠٩٠١", 2, "ملف وحده"),
        ("متغير س = اقرأ()", "ض٠٩٠١", 1, "متحكم.اقرأ_أمر()"),
        (
            "دالة ع(ن: صحيح) -> صحيح\n    إذا ن < ٢\n        أرجع ١\n    انتهى\n    أرجع ن * ع(ن - ١)\nانتهى",
            "ض٠٩٠١",
            5,
            "تستدعي نفسها",
        ),
        (
            "من متحكم استورد مخرج\nدالة ف()\n    ثابت ض = مخرج(٢)\n    ض.شغّل()\nانتهى",
            "ض٠٩٠١",
            3,
            "أول البرنامج",
        ),
        (
            "من متحكم استورد مخرج\nمتغير ض = مخرج(٢)\nض = مخرج(٤)",
            "ض٠٩٠١",
            3,
            "تبديل القطعة",
        ),
        ("من متحكم استورد مخرج\nاطبع(مخرج(٢))", "ض٠٩٠١", 2, "القطعة نفسها"),
        ("دالة ف()\n    تجاوز\nانتهى\nمتغير ب = ف", "ض٠٩٠١", 4, "بقوسين بعدها"),
        ("متغير س = ٥\nس = ٥٫٥", "ض٠٩٠٢", 2, "«صحيح»، والقيمة «عشري»"),
        ("متغير س: عشري = ٥", "ض٠٩٠٢", 1, "عشري(...)"),
        ("متغير س = \"أ\"\nس = ١", "ض٠٩٠٢", 2, "نص(...)"),
        ("متغير س = ٣\nإذا س\n    اطبع(س)\nانتهى", "ض٠٩٠٢", 2, "الشرط صح أو خطأ"),
        ("متغير ق = []", "ض٠٩٠٢", 1, "قائمة[صحيح] = []"),
        ("متغير ق = [١، ٢٫٥]", "ض٠٩٠٢", 1, "عشري"),
        ("دالة ف(س)\n    اطبع(س)\nانتهى", "ض٠٩٠٢", 1, "لم تذكر نوع «س»"),
        ("دالة ف(س: عدد)\n    اطبع(س)\nانتهى", "ض٠٩٠٢", 1, "أيهما؟"),
        ("دالة ف()\n    أرجع ٥\nانتهى", "ض٠٩٠٢", 1, "بعد السهم"),
        (
            "دالة ف(س: صحيح) -> صحيح\n    إذا س > ٢\n        أرجع ٥\n    انتهى\nانتهى",
            "ض٠٩٠٢",
            1,
            "بلا «أرجع»",
        ),
        ("متغير ن = ٣\nاطبع(٢ ** ن)", "ض٠٩٠٢", 2, "أس سالب"),
        ("متغير س = \"أ\" + نص(١)\nاطبع(س == ١)", "ض٠٩٠٢", 2, "لا يتساويان"),
        ("من متحكم استورد مخرج\nثابت ض = مخرج(٦)", "ض٠٩٠٣", 2, "بذاكرة اللوحة"),
        ("من متحكم استورد مخرج\nثابت ض = مخرج(٣٤)", "ض٠٩٠٣", 2, "تقرأ الجهد فقط"),
        (
            "من متحكم استورد مخرج، مفتاح\nثابت ر = ٢\nثابت ض = مخرج(ر)\nثابت م = مفتاح(ر)",
            "ض٠٩٠٣",
            4,
            "مستعملة مرتين",
        ),
        (
            "دالة ف()\n    اطبع(س)\nانتهى\nف()\nمتغير س = ١",
            "ض٠٩٠٤",
            2,
            "انقل تعريف «س»",
        ),
    ];
    for (src, code, line, text) in cases {
        let r = dad(&dir.0, &["board", "-c", src]);
        assert!(!r.status.success(), "{src}\n{}", r.out);
        assert!(r.err.contains(&format!("[{code}]")), "{src}\n{}", r.err);
        assert!(r.err.contains(text), "{src}\n{}", r.err);
        let at = format!("السطر {}", dad_span::eastern(line));
        let one = line == 1 && !r.err.contains("السطر ");
        assert!(one || r.err.contains(&at), "{src}\n{}", r.err);
        assert_eq!(r.err.matches("خطأ[").count(), 1, "{src}\n{}", r.err);
    }
}

/// كل الأخطاء مرة واحدة، ولا خطأ يجر أخطاء من بعده.
#[test]
fn every_mistake_is_shown_once() {
    let dir = Scratch::new("board-many");
    let src = "متغير أ = {}\nاطبع(أ)\nمتغير ب = أ\nدالة ف(س)\n    اطبع(ب)\nانتهى\nف(١)\nف(٢)\nمتغير ج = ٥\nج = \"نص\"";
    let r = dad(&dir.0, &["board", "-c", src]);
    assert_eq!(r.err.matches("خطأ[").count(), 3, "{}", r.err);
}

/// يكتب مجلداً يفتحه Arduino IDE، ولا يمحو ملفاً كتبه المستخدم.
#[test]
fn the_folder_opens_in_arduino() {
    let dir = Scratch::new("board-folder");
    std::fs::write(dir.0.join("روبوت ١.dad"), "اطبع(١)\n").unwrap();
    let r = dad(&dir.0, &["board", "روبوت ١.dad", "-o", "ناتج"]);
    assert!(r.status.success(), "{}", r.err);
    let sketch = dir.0.join("ناتج/rwbwt_1_esp32/rwbwt_1_esp32.ino");
    assert!(sketch.with_file_name("dad_board.h").exists());
    let first = std::fs::read_to_string(&sketch).unwrap();
    // مرة ثانية يكتب فوق ما كتبه.
    std::fs::write(dir.0.join("روبوت ١.dad"), "اطبع(٢)\n").unwrap();
    assert!(dad(&dir.0, &["board", "روبوت ١.dad", "-o", "ناتج"])
        .status
        .success());
    assert_ne!(first, std::fs::read_to_string(&sketch).unwrap());
    std::fs::write(&sketch, "void setup() {}\n").unwrap();
    let r = dad(&dir.0, &["board", "روبوت ١.dad", "-o", "ناتج"]);
    assert!(!r.status.success());
    assert!(r.err.contains("لم يكتبه dad board"), "{}", r.err);
    assert_eq!(
        std::fs::read_to_string(&sketch).unwrap(),
        "void setup() {}\n"
    );
}
