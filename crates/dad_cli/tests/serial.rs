//! وحدة `تسلسلي` مع لوحة وهمية: طرف من طرفية زائفة يرد كما ترد لوحة أردوينو.
#![cfg(unix)]

mod common;

use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use std::fs::File;
use std::io::{Read, Write};
use std::process::Command;
use std::time::Duration;

/// يشغّل البرنامج، وأول معاملاته اسم المنفذ. و`board` هي اللوحة، في خيط وحدها.
fn talk(src: &str, board: impl FnOnce(File) + Send + 'static) -> common::Ran {
    let main = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&main).unwrap();
    unlockpt(&main).unwrap();
    let name = ptsname(&main, vec![]).unwrap().into_string().unwrap();
    // نبقي طرفاً مفتوحاً، فلا ترى اللوحة نهاية قبل أن يفتح البرنامج منفذه.
    let _hold = File::options().read(true).write(true).open(&name).unwrap();
    std::thread::spawn(move || board(File::from(main)));
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = dir.join(format!("تسلسلي-{}.dad", name.replace('/', "_")));
    let start = "استورد تسلسلي\nمن نظام استورد معاملات\nثابت المنفذ = معاملات[٠]\n";
    std::fs::write(&file, format!("{start}{src}")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
    common::finish(command.arg("run").arg(&file).arg(&name), "")
}

/// يقرأ أوامر، ويرد على كل واحد. ينتهي بانتهاء البرنامج.
fn answering(mut port: File, reply: impl Fn(&str) -> Vec<u8>) {
    let (mut got, mut buf) = (vec![], [0; 256]);
    while let Ok(n @ 1..) = port.read(&mut buf) {
        got.extend_from_slice(&buf[..n]);
        while let Some(i) = got.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = got.drain(..=i).collect();
            let answer = reply(std::str::from_utf8(&line[..i]).unwrap());
            port.write_all(&answer).unwrap();
        }
    }
}

#[test]
fn a_board_answers() {
    let src = "\
مع تسلسلي.افتح(المنفذ) باسم ل
    ل.أرسل_سطر(\"ابدأ\")
    اطبع(ل.انتظر_سطر(\"ready\"))
    اطبع(ل.اسأل(\"read\")، ل.اسأل(\"س\"))
    ل.أرسل(بايتات([98، 10]))
    اطبع(قائمة(ل.استقبل_بايتات(4)))
    ل.أغلق()
انتهى
ثابت آخر = تسلسلي.افتح(المنفذ، السرعة = 9600)
آخر.أغلق()
آخر.أغلق()
آخر.أرسل(\"س\")
";
    let r = talk(src, |port| {
        answering(port, |line| match line {
            "ابدأ" => b"boot 1\r\nnoise\r\nready v2\r\nold\r\n".to_vec(),
            "read" => b"512\r\n".to_vec(),
            // ما لا تغيّره الطرفية: لا صدى، ولا تبديل لنهاية السطر.
            "b" => vec![0, 13, 255, 3],
            other => format!("<{other}>\n").into_bytes(),
        });
    });
    assert_eq!(r.out, "ready v2\n512 <س>\n[٠، ١٣، ٢٥٥، ٣]\n", "{}", r.err);
    assert!(r.err.contains("المنفذ التسلسلي مغلق"), "{}", r.err);
}

#[test]
fn a_line_in_pieces_and_a_silent_board() {
    let src = "\
مع تسلسلي.افتح(المنفذ، المهلة = 20) باسم ل
    ل.أرسل_سطر(\"س\")
    اطبع(ل.استقبل_سطر())
    ل.المهلة = 0.2
    حاول
        ل.استقبل_سطر()
    التقط خطأ_اتصال باسم خ
        اطبع(خ.الرسالة)
    انتهى
    حاول
        ل.المهلة = 0
        ل.استقبل_سطر()
    التقط خطأ_قيمة باسم خ
        اطبع(خ.الرسالة)
    انتهى
انتهى
";
    let r = talk(src, |mut port| {
        let mut buf = [0; 16];
        let _ = port.read(&mut buf);
        for piece in ["قطعة".as_bytes(), " من\u{20}".as_bytes(), b"100\n", b"half"] {
            port.write_all(piece).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
        // تبقى موصولة وساكتة حتى يموت البرنامج.
        while matches!(port.read(&mut buf), Ok(1..)) {}
    });
    let want = "قطعة من 100\nلم يرد الجهاز قبل انتهاء المهلة\nالمهلة عدد ثوانٍ أكبر من صفر\n";
    assert_eq!(r.out, want, "{}", r.err);
}

#[test]
fn ports_that_cannot_be_opened() {
    let src = "\
ثابت الموصولة = تسلسلي.المنافذ()
اطبع(الموصولة == مرتبة(الموصولة)، كل([م.يبدأ_ب(\"/dev/\") لكل م في الموصولة]))
ثابت مفتوح = تسلسلي.افتح(المنفذ)
لكل اسم في [\"/dev/لا_وجود_له\"، \"/dev/null\"، \"/\"]
    حاول
        تسلسلي.افتح(اسم)
    التقط خطأ_اتصال باسم خ
        اطبع(خ.الرسالة)
    انتهى
انتهى
";
    let r = talk(src, |mut port| {
        let mut buf = [0; 16];
        while matches!(port.read(&mut buf), Ok(1..)) {}
    });
    let bad = "السرعة أو المنفذ لا يقبله النظام";
    let mut lines = r.out.lines();
    assert_eq!(lines.next(), Some("صح صح"), "{}{}", r.out, r.err);
    assert_eq!(lines.next(), Some("لا جهاز موصولاً بهذا المنفذ"));
    assert_eq!(lines.next(), Some(bad), "{}", r.out);
    assert!(lines.next().is_some(), "{}", r.out);
}
