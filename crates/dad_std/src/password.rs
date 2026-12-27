//! بصمات كلمات السر بـ Argon2id، بالصيغة التي تقرؤها المكتبات الأخرى:
//! ‏`$argon2id$v=19$m=19456,t=2,p=1$الملح$الناتج`. الخوارزمية من مكتبة argon2، ولا شيء منها هنا.

use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use std::sync::{Condvar, Mutex};
use subtle::ConstantTimeEq;
use unicode_normalization::UnicodeNormalization;

/// ما توصي به OWASP: ‏١٩ ميجابايت ومرتان. الملح والناتج بالبايت.
const MEMORY: u32 = 19 * 1024;
const TIMES: u32 = 2;
const SALT: usize = 16;
const OUTPUT: usize = 32;
/// أطول كلمة سر، بالبايت.
pub const LONGEST: usize = 4096;
/// أكبر ما نقبله من بصمة محفوظة. أكبر منه يوقف الخادم على كل دخول.
const MOST_MEMORY: u32 = 1 << 20;
const MOST_TIMES: u32 = 64;

/// بصمة محفوظة بعد قراءتها.
struct Stored {
    algorithm: Algorithm,
    version: Version,
    params: Params,
    salt: Vec<u8>,
    output: Vec<u8>,
}

fn read(text: &str) -> Option<Stored> {
    let mut parts = text.strip_prefix('$')?.split('$');
    let algorithm = Algorithm::new(parts.next()?).ok()?;
    let version = match parts.next()?.strip_prefix("v=")? {
        "19" => Version::V0x13,
        "16" => Version::V0x10,
        _ => return None,
    };
    let (mut m, mut t, mut p) = (None, None, None);
    for one in parts.next()?.split(',') {
        let (k, v) = one.split_once('=')?;
        let v: u32 = v.parse().ok()?;
        match k {
            "m" => m = Some(v),
            "t" => t = Some(v),
            "p" => p = Some(v),
            _ => return None,
        }
    }
    let (m, t, p) = (m?, t?, p?);
    if m > MOST_MEMORY || t > MOST_TIMES {
        return None;
    }
    let salt = STANDARD_NO_PAD.decode(parts.next()?).ok()?;
    let output = STANDARD_NO_PAD.decode(parts.next()?).ok()?;
    if parts.next().is_some() || !(16..=128).contains(&output.len()) {
        return None;
    }
    Some(Stored {
        algorithm,
        version,
        params: Params::new(m, t, p, Some(output.len())).ok()?,
        salt,
        output,
    })
}

/// كل حساب يأخذ ميجابايتات كثيرة، فلا يعمل منها معاً أكثر من عدد المعالجات: وإلا ملأ من يجرب
/// كلمات السر ذاكرة الخادم.
fn in_turn<T>(work: impl FnOnce() -> T) -> T {
    static BUSY: Mutex<usize> = Mutex::new(0);
    static FREE: Condvar = Condvar::new();
    struct Seat;
    impl Drop for Seat {
        fn drop(&mut self) {
            *BUSY.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            FREE.notify_one();
        }
    }
    let most = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    while *busy >= most {
        busy = FREE.wait(busy).unwrap_or_else(|e| e.into_inner());
    }
    *busy += 1;
    drop(busy);
    let _seat = Seat;
    work()
}

fn compute(word: &str, s: &Stored) -> Option<Vec<u8>> {
    // الحرف نفسه يُكتب بأكثر من شكل حسب لوحة المفاتيح: «آ» حرف واحد، أو ألف ومدة.
    let word: String = word.nfc().collect();
    let mut out = vec![0; s.output.len()];
    let argon = Argon2::new(s.algorithm, s.version, s.params.clone());
    in_turn(|| {
        let mut memory = vec![Block::default(); s.params.block_count()];
        argon.hash_password_into_with_memory(word.as_bytes(), &s.salt, &mut out, &mut memory)
    })
    .ok()?;
    Some(out)
}

fn fresh(salt: Vec<u8>) -> Option<Stored> {
    Some(Stored {
        algorithm: Algorithm::Argon2id,
        version: Version::V0x13,
        params: Params::new(MEMORY, TIMES, 1, Some(OUTPUT)).ok()?,
        salt,
        output: vec![0; OUTPUT],
    })
}

/// بصمة جديدة بملح عشوائي. None إن لم يعط الجهاز عشوائية، أو لم تكف الذاكرة.
pub fn hash(word: &str) -> Option<String> {
    let mut salt = vec![0; SALT];
    getrandom::fill(&mut salt).ok()?;
    let s = fresh(salt)?;
    let out = compute(word, &s)?;
    Some(format!(
        "$argon2id$v=19$m={MEMORY},t={TIMES},p=1${}${}",
        STANDARD_NO_PAD.encode(&s.salt),
        STANDARD_NO_PAD.encode(out)
    ))
}

/// هل هذه كلمة السر؟ None إن لم تكن المحفوظة بصمة نفهمها. وبلا بصمة نعمل العمل نفسه ثم نقول لا،
/// فلا يعرف من يقيس الوقت أن اسم المستخدم غير موجود.
pub fn matches(word: &str, stored: Option<&str>) -> Option<bool> {
    let known = match stored {
        Some(text) => read(text)?,
        None => fresh(vec![0; SALT])?,
    };
    let out = match word.len() {
        ..=LONGEST => compute(word, &known)?,
        _ => return Some(false),
    };
    Some(bool::from(out.ct_eq(&known.output)) && stored.is_some())
}

/// هل حُسبت بأقل مما نحسب به اليوم؟ None إن لم تكن بصمة.
pub fn is_weak(stored: &str) -> Option<bool> {
    let s = read(stored)?;
    Some(
        s.algorithm != Algorithm::Argon2id
            || s.version != Version::V0x13
            || s.params.m_cost() < MEMORY
            || s.params.t_cost() < TIMES
            || s.output.len() < OUTPUT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// من اختبارات Argon2 الرسمية (phc-winner-argon2/src/test.c)، كلها لـ password.
    const OFFICIAL: &[&str] = &[
        "$argon2id$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$CTFhFdXPJO1aFaMaO6Mm5c8y7cJHAph8ArZWb2GRPPc",
        "$argon2i$v=19$m=65536,t=2,p=1$c29tZXNhbHQ$wWKIMhR9lyDFvRz9YTZweHKfbftvj+qf+YFY4NeBbtA",
        "$argon2i$v=16$m=256,t=2,p=2$c29tZXNhbHQ$tsEVYKap1h6scGt5ovl9aLRGOqOth+AMB+KwHpDFZPs",
    ];

    #[test]
    fn hashes_made_elsewhere_are_understood() {
        for h in OFFICIAL {
            assert_eq!(matches("password", Some(h)), Some(true), "{h}");
            assert_eq!(matches("passwore", Some(h)), Some(false), "{h}");
        }
        assert_eq!(is_weak(OFFICIAL[0]), Some(false));
        assert_eq!(is_weak(OFFICIAL[1]), Some(true));
    }

    #[test]
    fn a_new_hash_matches_its_word_alone() {
        let h = hash("كلمة آمنة").expect("بصمة");
        assert_ne!(Some(&h), hash("كلمة آمنة").as_ref());
        assert_eq!(matches("كلمة آمنة", Some(&h)), Some(true));
        // الألف والمدة حرفان، والكلمة نفسها.
        assert_eq!(matches("كلمة ا\u{653}منة", Some(&h)), Some(true));
        assert_eq!(matches("كلمة امنة", Some(&h)), Some(false));
        assert_eq!(matches(&"س".repeat(LONGEST), Some(&h)), Some(false));
        assert_eq!(matches("كلمة آمنة", None), Some(false));
        assert_eq!(is_weak(&h), Some(false));
    }

    #[test]
    fn what_is_not_a_hash_is_refused() {
        for bad in [
            "",
            "كلمة",
            "$2b$12$abcdefghijklmnopqrstuv",
            "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ",
            "$argon2id$v=19$m=19456,t=2$c29tZXNhbHQ$RdescudvJCsgt3ub+b7dWRWJTmaaJObG",
            "$argon2id$v=19$m=4294967295,t=2,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b7dWRWJTmaaJObG",
            "$argon2id$v=19$m=19456,t=4294967295,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b7dWRWJTmaaJObG",
            // ناتج فارغ يطابق كل شيء عند من ينسى فحصه.
            "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$",
        ] {
            assert_eq!(matches("كلمة", Some(bad)), None, "{bad}");
        }
    }
}
