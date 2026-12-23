//! الوضع المعزول: عملية تعمل فيها شيفرة لا نثق بها.
//!
//! القفل للعملية كلها ولا يُفتح، فلا طريق حوله من خيط آخر. وكل وصول إلى الملفات يمر من [`crate::fs`]،
//! وهي تسأل هنا أولاً. لا يغني عن عزل نظام التشغيل لخدمة عامة: docs/DECISIONS/0021-grade.md.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static ROOT: OnceLock<PathBuf> = OnceLock::new();
/// كل ما كتبته العملية، ولو حذفته بعد ذلك.
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
/// أكثر ما تكتبه.
pub const ROOM: usize = 16 << 20;

/// من الآن لا تصل العملية إلا إلى هذا المجلد.
pub fn lock(root: &Path) -> Result<()> {
    let root = std::fs::canonicalize(root)?;
    ROOT.set(root)
        .map_err(|_| Error::other("الوضع المعزول مفعّل من قبل"))
}

pub fn locked() -> bool {
    ROOT.get().is_some()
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

pub(crate) fn allow(p: &Path) -> Result<()> {
    match ROOT.get() {
        Some(root) if !inside(root, p) => Err(Error::new(ErrorKind::PermissionDenied, Outside)),
        _ => Ok(()),
    }
}

pub(crate) fn spend(bytes: usize) -> Result<()> {
    if locked() && WRITTEN.fetch_add(bytes, Ordering::Relaxed) + bytes > ROOM {
        return Err(Error::new(ErrorKind::StorageFull, Outside));
    }
    Ok(())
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
    use super::inside;
    use std::path::Path;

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
