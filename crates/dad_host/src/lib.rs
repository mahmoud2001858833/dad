//! ما تطلبه ضاد من الجهاز: ملفات، وساعة، وبيئة، ومخرج للأخطاء.
//!
//! على الجهاز هذه مكتبة Rust القياسية نفسها. وفي المتصفح لا يوجد نظام تشغيل: الملفات في الذاكرة
//! (`memory`)، والباقي تعطيه الصفحة عبر [`Web`]. بقية المكتبات تستعمل الأسماء من هنا ولا تفرّق.

#[cfg(web)]
mod memory;
#[cfg(web)]
mod web;

#[cfg(web)]
pub use web::{install, with, Clock, Reply, Request, Trouble, Web};

/// هل نعمل في المتصفح، أي بلا خيوط ولا أوامر ولا منافذ؟
pub const IN_BROWSER: bool = cfg!(web);

#[cfg(web)]
pub mod fs {
    pub use crate::memory::*;
}

#[cfg(not(web))]
pub mod fs {
    pub use std::fs::*;
    use std::path::{Path, PathBuf};

    pub fn is_file(p: &Path) -> bool {
        p.is_file()
    }

    pub fn is_dir(p: &Path) -> bool {
        p.is_dir()
    }

    pub fn present(p: &Path) -> bool {
        p.exists()
    }

    pub fn absolute(p: &Path) -> std::io::Result<PathBuf> {
        std::path::absolute(p)
    }

    /// المسار الحقيقي كما يكتبه الناس: ويندوز يضيف إليه `\\\\?\\`، ولا يفهمها المستخدم ولا المحررات.
    pub fn canonicalize(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
        let real = std::fs::canonicalize(p)?;
        Ok(match real.to_str().and_then(super::without_prefix) {
            Some(short) => PathBuf::from(short),
            None => real,
        })
    }
}

/// `\\\\?\\C:\\م` ← `C:\\م`. المسارات الطويلة ومسارات الشبكة لا تعمل بدونها فتبقى.
#[cfg_attr(web, allow(dead_code))]
fn without_prefix(path: &str) -> Option<&str> {
    let short = path.strip_prefix(r"\\?\")?;
    let drive = short.as_bytes().first()?.is_ascii_alphabetic();
    (drive && short[1..].starts_with(r":\") && short.encode_utf16().count() < 240).then_some(short)
}

pub mod time {
    #[cfg(not(web))]
    pub use std::time::Instant;

    #[cfg(web)]
    pub use crate::web::Instant;

    use std::time::Duration;

    /// الثواني منذ بداية عام ١٩٧٠.
    pub fn wall() -> f64 {
        #[cfg(web)]
        return crate::with(|w| w.wall());
        #[cfg(not(web))]
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_secs_f64(),
            Err(e) => -e.duration().as_secs_f64(),
        }
    }

    pub fn sleep(d: Duration) {
        #[cfg(web)]
        crate::with(|w| w.sleep(d));
        #[cfg(not(web))]
        std::thread::sleep(d);
    }

    /// ثوانٍ منذ أول سؤال على الجهاز، ومنذ فُتحت الصفحة في المتصفح.
    pub fn counter() -> f64 {
        #[cfg(not(web))]
        {
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            START.get_or_init(Instant::now).elapsed().as_secs_f64()
        }
        #[cfg(web)]
        crate::with(|w| w.clock()).as_secs_f64()
    }
}

pub mod env {
    use std::path::{Path, PathBuf};

    pub fn var(name: &str) -> Option<String> {
        match crate::IN_BROWSER {
            true => None,
            false => std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
        }
    }

    pub fn vars() -> Vec<(String, String)> {
        if crate::IN_BROWSER {
            return vec![];
        }
        let text = |s: std::ffi::OsString| s.to_string_lossy().into_owned();
        std::env::vars_os()
            .map(|(k, v)| (text(k), text(v)))
            .collect()
    }

    pub fn current_dir() -> std::io::Result<PathBuf> {
        #[cfg(web)]
        return Ok(crate::memory::here());
        #[cfg(not(web))]
        std::env::current_dir()
    }

    pub fn set_current_dir(p: &Path) -> std::io::Result<()> {
        #[cfg(web)]
        return crate::memory::enter(p);
        #[cfg(not(web))]
        std::env::set_current_dir(p)
    }

    pub fn home_dir() -> Option<PathBuf> {
        #[cfg(web)]
        return Some("/".into());
        #[cfg(not(web))]
        std::env::home_dir()
    }

    pub fn temp_dir() -> PathBuf {
        #[cfg(web)]
        return crate::memory::temp();
        #[cfg(not(web))]
        std::env::temp_dir()
    }

    pub fn os() -> &'static str {
        match crate::IN_BROWSER {
            true => "المتصفح",
            false => std::env::consts::OS,
        }
    }
}

/// يكتب على مخرج الأخطاء كما هو، بلا سطر جديد.
pub fn error(text: &str) {
    #[cfg(web)]
    with(|w| w.error(text));
    #[cfg(not(web))]
    {
        let _ = std::io::Write::write_all(&mut std::io::stderr(), text.as_bytes());
    }
}

/// بذرة تختلف في كل تشغيل. لا تصلح للأسرار.
pub fn seed() -> u64 {
    #[cfg(web)]
    return with(|w| w.seed());
    #[cfg(not(web))]
    {
        use std::hash::{BuildHasher, Hasher};
        let state = std::collections::hash_map::RandomState::new();
        state.build_hasher().finish()
    }
}

#[cfg(test)]
mod tests {
    use super::without_prefix;

    #[test]
    fn windows_paths_lose_their_prefix() {
        assert_eq!(
            without_prefix(r"\\?\C:\مشروع\أ.dad"),
            Some(r"C:\مشروع\أ.dad")
        );
        assert_eq!(without_prefix(r"\\?\UNC\جهاز\مجلد"), None);
        assert_eq!(without_prefix(r"C:\أ"), None);
        assert_eq!(without_prefix("/home/أ"), None);
        let long = format!(r"\\?\C:\{}", "س".repeat(300));
        assert_eq!(without_prefix(&long), None);
    }
}
