//! ملفا المشروع: `ضاد.toml` الذي يكتبه المستخدم، و`ضاد.lock` الذي يكتبه `dad install`.
//!
//! هنا القراءة والكتابة فقط، بلا شبكة ولا تثبيت (ذلك في `dad_pkg`)، لأن محمّل الوحدات يحتاجها وهو يعمل
//! في المتصفح أيضاً. القرار: docs/DECISIONS/0022-packages.md.

mod env;
mod lock;
mod manifest;
mod name;
pub mod toml;

pub use env::{cache, home, package_dir, tidy, Answer, Env, Placed};
pub use lock::{Lock, Locked, Source};
pub use manifest::{requirement, version, Dep, From, GitRef, Manifest, PyDep};
pub use name::{check_name, name_key};
pub use semver::{Version, VersionReq};

/// اسم الملفين. البحث عنهما بعد التطبيع، فلا يضر اختلاف نظام الملفات.
pub const MANIFEST: &str = "ضاد.toml";
pub const LOCK: &str = "ضاد.lock";
