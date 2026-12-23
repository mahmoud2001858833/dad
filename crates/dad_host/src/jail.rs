//! الوضع المعزول: عملية تعمل فيها شيفرة لا نثق بها.
//!
//! القفل للعملية كلها ولا يُفتح ولا يتسع، فلا طريق حوله من خيط آخر. كل وصول إلى الملفات يمر من
//! [`crate::fs`]، والبيئة من [`crate::env`]، وهي تسأل هنا أولاً. لا يغني عن عزل نظام التشغيل لخدمة
//! عامة: docs/SANDBOX.md.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// ما يُسمح به. ما ليس هنا ممنوع.
#[derive(Default)]
pub struct Grants {
    /// مجلدات أو ملفات تُقرأ.
    pub read: Vec<PathBuf>,
    /// مجلدات أو ملفات تُقرأ وتُكتب.
    pub write: Vec<PathBuf>,
    /// أسماء أجهزة: `example.com` أو `example.com:443`.
    pub net: Vec<String>,
    /// أسماء متغيرات البيئة.
    pub env: Vec<String>,
    /// هل يستطيع من شغّل البرنامج أن يسمح بأكثر بخيارات `--allow-…`؟ عندها نذكرها في الأخطاء.
    pub by_options: bool,
}

/// ما يطلبه البرنامج من ملف.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

static GRANTS: OnceLock<Grants> = OnceLock::new();
/// كل ما كتبته العملية في ملفات، ولو حذفته بعد ذلك.
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
/// أكثر ما تكتبه.
pub const ROOM: usize = 16 << 20;

/// من الآن لا تصل العملية إلا إلى ما في `grants`. مسار لا وجود له خطأ: الأغلب أنه غلطة إملائية.
pub fn lock(mut grants: Grants) -> std::result::Result<(), (PathBuf, Error)> {
    for p in grants.read.iter_mut().chain(&mut grants.write) {
        *p = std::fs::canonicalize(&p).map_err(|e| (p.clone(), e))?;
    }
    let again = |_| (PathBuf::new(), Error::other("الوضع المعزول مفعّل من قبل"));
    GRANTS.set(grants).map_err(again)
}

pub fn locked() -> bool {
    GRANTS.get().is_some()
}

/// هل ينفع أن ننصح بخيارات `--allow-…`؟
pub fn by_options() -> bool {
    GRANTS.get().is_some_and(|g| g.by_options)
}

#[derive(Debug)]
struct Outside;

impl std::fmt::Display for Outside {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("خارج ما يسمح به الوضع المعزول")
    }
}

impl std::error::Error for Outside {}

/// هل هذا الخطأ منا، لا من النظام؟
pub fn refused(e: &Error) -> bool {
    e.get_ref().is_some_and(|e| e.is::<Outside>())
}

pub(crate) fn allow(p: &Path, how: Access) -> Result<()> {
    let Some(g) = GRANTS.get() else { return Ok(()) };
    let reads = g.read.iter().filter(|_| how == Access::Read);
    match g.write.iter().chain(reads).any(|root| inside(root, p)) {
        true => Ok(()),
        false => Err(Error::new(ErrorKind::PermissionDenied, Outside)),
    }
}

pub(crate) fn spend(bytes: usize) -> Result<()> {
    if locked() && WRITTEN.fetch_add(bytes, Ordering::Relaxed) + bytes > ROOM {
        return Err(Error::new(ErrorKind::StorageFull, Outside));
    }
    Ok(())
}

/// هل يُسمح بالاتصال بهذا الجهاز؟ `port` غائب إن لم يذكره الرابط.
pub fn may_connect(host: &str, port: u16) -> bool {
    GRANTS
        .get()
        .is_none_or(|g| g.net.iter().any(|rule| matches(rule, host, port)))
}

/// هل يرى البرنامج متغير البيئة هذا؟
pub(crate) fn may_see(name: &str) -> bool {
    GRANTS.get().is_none_or(|g| g.env.iter().any(|n| n == name))
}

/// `example.com` لكل المنافذ، و`example.com:443` لمنفذ واحد، و`[::1]:80` لعنوان IPv6. لا يشمل
/// النطاق ما تحته: `example.com` لا تسمح بـ `api.example.com`.
fn matches(rule: &str, host: &str, port: u16) -> bool {
    let (name, only) = match rule.rsplit_once(':') {
        Some((name, n)) if !name.contains(':') || name.ends_with(']') => (name, Some(n)),
        _ => (rule, None),
    };
    let plain = |h: &str| {
        let h = h.trim_start_matches('[').trim_end_matches(']');
        h.trim_end_matches('.').to_lowercase()
    };
    let port_fits = only.is_none_or(|n| n.parse() == Ok(port));
    !plain(name).is_empty() && plain(name) == plain(host) && port_fits
}

/// يتبع الروابط في الجزء الموجود من المسار. وما لا يوجد بعد لا يجوز أن يصعد بـ «..».
fn inside(root: &Path, p: &Path) -> bool {
    let Ok(mut there) = std::path::absolute(p) else {
        return false;
    };
    let mut rest: Vec<OsString> = vec![];
    loop {
        if let Ok(mut real) = std::fs::canonicalize(&there) {
            real.extend(rest.iter().rev());
            return real.starts_with(root);
        }
        // رابط إلى ما لا يوجد: الكتابة عبره تُنشئ ملفاً هناك.
        if std::fs::symlink_metadata(&there).is_ok() {
            return false;
        }
        let Some(name) = there.file_name() else {
            return false;
        };
        rest.push(name.to_owned());
        if !there.pop() {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{inside, matches};
    use std::path::Path;

    #[test]
    fn hosts_that_match_a_rule() {
        assert!(matches("example.com", "example.com", 443));
        assert!(matches("Example.com", "EXAMPLE.com.", 80));
        assert!(matches("example.com:443", "example.com", 443));
        assert!(matches("[::1]:80", "[::1]", 80));
        assert!(matches("::1", "::1", 80));
        for (rule, host, port) in [
            ("example.com", "api.example.com", 443),
            ("example.com", "example.com.evil.net", 443),
            ("example.com", "notexample.com", 443),
            ("example.com:443", "example.com", 80),
            ("example.com:س", "example.com", 80),
            ("", "", 80),
            (":80", "", 80),
        ] {
            assert!(!matches(rule, host, port), "{rule} {host} {port}");
        }
    }

    #[test]
    fn paths_that_leave_the_root() {
        let dir = std::env::temp_dir().join(format!("dad-jail-{}", std::process::id()));
        let root = dir.join("داخل");
        std::fs::create_dir_all(root.join("م")).expect("مجلد");
        std::fs::write(dir.join("سر.txt"), "س").expect("ملف");
        let root = std::fs::canonicalize(&root).expect("مسار");
        for ok in ["م", "جديد.txt", "م/ع/جديد", "م/../جديد"] {
            assert!(inside(&root, &root.join(ok)), "{ok}");
        }
        for bad in [
            "..",
            "../سر.txt",
            "../داخل٢",
            "لا/../../سر.txt",
            "م/../../سر.txt",
        ] {
            assert!(!inside(&root, &root.join(bad)), "{bad}");
        }
        assert!(!inside(&root, Path::new("/")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("سر.txt"), root.join("رابط")).expect("رابط");
            std::os::unix::fs::symlink(dir.join("لاحقاً"), root.join("معلق")).expect("رابط");
            assert!(!inside(&root, &root.join("رابط")));
            assert!(!inside(&root, &root.join("معلق")));
        }
        std::fs::remove_dir_all(dir).expect("حذف");
    }
}
