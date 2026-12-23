//! المكتبة القياسية: ما يحتاج نظام التشغيل أو السرعة، مكتوباً بـ Rust.
//!
//! كل وحدة هنا يبدأ اسمها بشرطة، وفوقها ملف في `std/` بالاسم الذي يستورده المستخدم: يعيد تصدير
//! الدوال البسيطة كما هي، ويعرّف الأصناف المريحة. القواعد في docs/STDLIB_GUIDE.md.

mod archives;
mod background;
mod dates;
mod encoding;
mod events;
mod files;
mod hashes;
mod http;
mod json;
mod link;
mod maths;
mod net;
mod os;
mod packet;
mod parallel;
mod paths;
mod patterns;
pub mod python;
mod random;
mod system;
mod tables;
mod time;
mod web;

pub use python::{project_python, PYTHON_ENV};

use dad_runtime::Native;

pub static MODULES: &[&Native] = &[
    &maths::MODULE,
    &system::MODULE,
    &files::MODULE,
    &paths::MODULE,
    &random::MODULE,
    &time::MODULE,
    &json::MODULE,
    &dates::MODULE,
    &patterns::MODULE,
    &tables::MODULE,
    &web::MODULE,
    &net::MODULE,
    &hashes::MODULE,
    &archives::MODULE,
    &events::MODULE,
    &parallel::MODULE,
    &python::MODULE,
];
