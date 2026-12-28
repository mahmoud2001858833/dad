//! ما تطلبه ضاد من الجهاز: ملفات، وساعة، وبيئة، ومخرج للأخطاء.
//!
//! على الجهاز هذه مكتبة Rust القياسية نفسها. وفي المتصفح لا يوجد نظام تشغيل: الملفات في الذاكرة
//! (`memory`)، والباقي تعطيه الصفحة عبر [`Web`]. بقية المكتبات تستعمل الأسماء من هنا ولا تفرّق.

#[cfg(not(web))]
pub mod jail;
/// المتصفح معزول أصلاً.
#[cfg(web)]
pub mod jail {
    pub fn locked() -> bool {
        false
    }
    pub fn refused(_: &std::io::Error) -> bool {
        false
    }
    pub fn may_connect(_: &str, _: u16) -> bool {
        true
    }
    pub fn by_options() -> bool {
        false
    }
}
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
    use crate::jail::{allow, spend, Access};
    use std::fs;
    pub use std::fs::{DirEntry, FileType, Metadata, ReadDir};
    use std::io::{Read, Result, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};

    // كل ما يصل إلى ملف يسأل الوضع المعزول أولاً، فلا نصدّر دوال std مباشرة.

    macro_rules! guarded {
        ($($name:ident $how:ident -> $out:ty;)*) => {$(
            pub fn $name(p: impl AsRef<Path>) -> Result<$out> {
                allow(p.as_ref(), Access::$how)?;
                fs::$name(p)
            }
        )*};
    }

    guarded! {
        metadata Read -> Metadata;
        symlink_metadata Read -> Metadata;
        read_dir Read -> ReadDir;
        create_dir_all Write -> ();
        remove_file Write -> ();
        remove_dir Write -> ();
        remove_dir_all Write -> ();
        read Read -> Vec<u8>;
    }

    /// ملف مفتوح، يُحسب ما يُكتب فيه على الوضع المعزول.
    pub struct File(fs::File);

    impl File {
        pub fn metadata(&self) -> Result<Metadata> {
            self.0.metadata()
        }
    }

    impl Read for File {
        fn read(&mut self, to: &mut [u8]) -> Result<usize> {
            self.0.read(to)
        }
        fn read_to_end(&mut self, to: &mut Vec<u8>) -> Result<usize> {
            self.0.read_to_end(to)
        }
    }

    impl Write for File {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            spend(bytes.len())?;
            self.0.write(bytes)
        }
        fn flush(&mut self) -> Result<()> {
            self.0.flush()
        }
    }

    impl Seek for File {
        fn seek(&mut self, to: SeekFrom) -> Result<u64> {
            self.0.seek(to)
        }
    }

    pub fn open(p: impl AsRef<Path>) -> Result<File> {
        allow(p.as_ref(), Access::Read)?;
        fs::File::open(p).map(File)
    }

    /// ملف فارغ للكتابة، ولو كان موجوداً.
    pub fn create(p: impl AsRef<Path>) -> Result<File> {
        allow(p.as_ref(), Access::Write)?;
        fs::File::create(p).map(File)
    }

    /// للكتابة في آخره، ويُنشأ إن لم يوجد.
    pub fn append(p: impl AsRef<Path>) -> Result<File> {
        allow(p.as_ref(), Access::Write)?;
        let mut options = fs::File::options();
        options.create(true).append(true).open(p).map(File)
    }

    pub fn write(p: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
        allow(p.as_ref(), Access::Write)?;
        spend(bytes.as_ref().len())?;
        fs::write(p, bytes)
    }

    pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<u64> {
        allow(from.as_ref(), Access::Read)?;
        allow(to.as_ref(), Access::Write)?;
        spend(fs::metadata(&from)?.len() as usize)?;
        fs::copy(from, to)
    }

    pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<()> {
        allow(from.as_ref(), Access::Write)?;
        allow(to.as_ref(), Access::Write)?;
        fs::rename(from, to)
    }

    pub fn is_file(p: &Path) -> bool {
        allow(p, Access::Read).is_ok() && p.is_file()
    }

    pub fn is_dir(p: &Path) -> bool {
        allow(p, Access::Read).is_ok() && p.is_dir()
    }

    pub fn present(p: &Path) -> bool {
        allow(p, Access::Read).is_ok() && p.exists()
    }

    pub fn absolute(p: &Path) -> Result<PathBuf> {
        std::path::absolute(p)
    }

    /// المسار الحقيقي كما يكتبه الناس: ويندوز يضيف إليه `\\\\?\\`، ولا يفهمها المستخدم ولا المحررات.
    pub fn canonicalize(p: impl AsRef<Path>) -> Result<PathBuf> {
        allow(p.as_ref(), Access::Read)?;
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
            #[cfg(not(web))]
            false if !crate::jail::may_see(name) => None,
            false => std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
        }
    }

    /// الملف الذي يعمل الآن: dad نفسه.
    pub fn program() -> std::io::Result<PathBuf> {
        match crate::IN_BROWSER {
            true => Err(std::io::ErrorKind::Unsupported.into()),
            false => std::env::current_exe(),
        }
    }

    pub fn vars() -> Vec<(String, String)> {
        if crate::IN_BROWSER {
            return vec![];
        }
        #[cfg(web)]
        let seen = |_: &str| true;
        #[cfg(not(web))]
        let seen = crate::jail::may_see;
        let text = |s: std::ffi::OsString| s.to_string_lossy().into_owned();
        std::env::vars_os()
            .map(|(k, v)| (text(k), text(v)))
            .filter(|(k, _)| seen(k))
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
        crate::jail::allow(p, crate::jail::Access::Read)?;
        #[cfg(not(web))]
        std::env::set_current_dir(p)
    }

    pub fn home_dir() -> Option<PathBuf> {
        #[cfg(web)]
        return Some("/".into());
        // اسم المستخدم فيه، فهو كمتغير البيئة الذي يأتي منه.
        #[cfg(not(web))]
        match crate::jail::may_see("HOME") {
            true => std::env::home_dir(),
            false => None,
        }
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
