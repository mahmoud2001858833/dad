//! المكتبة القياسية: ما يحتاج نظام التشغيل أو السرعة، مكتوباً بـ Rust.
//!
//! كل وحدة هنا يبدأ اسمها بشرطة، وفوقها ملف في `std/` بالاسم الذي يستورده المستخدم: يعيد تصدير
//! الدوال البسيطة كما هي، ويعرّف الأصناف المريحة. القواعد في docs/STDLIB_GUIDE.md.

mod archives;
mod background;
mod camera;
#[cfg(not(web))]
mod database;
mod dates;
mod events;
mod files;
mod folder;
mod hashes;
mod html;
mod http;
mod json;
mod letters;
mod link;
mod live;
mod maths;
mod multipart;
mod net;
mod os;
mod packet;
mod parallel;
#[cfg(not(web))]
mod password;
mod paths;
mod patterns;
mod push;
pub mod python;
mod random;
#[cfg(not(web))]
mod reload;
mod scene;
mod secrets;
mod serial;
#[cfg(not(web))]
mod server;
mod signature;
#[cfg(not(web))]
mod socket;
mod solids;
mod sql;
mod system;
mod tables;
mod templates;
mod tensor_math;
mod tensors;
mod time;
mod web;

pub use python::{project_python, PYTHON_ENV};
#[cfg(not(web))]
pub use reload::LIVE_ENV;

use dad_runtime::Native;

pub static MODULES: &[&Native] = &[
    &maths::MODULE,
    &system::MODULE,
    &files::MODULE,
    &paths::MODULE,
    &random::MODULE,
    &time::MODULE,
    &json::MODULE,
    &letters::MODULE,
    &signature::MODULE,
    &dates::MODULE,
    &patterns::MODULE,
    &tables::MODULE,
    &sql::MODULE,
    &secrets::MODULE,
    &web::MODULE,
    &push::MODULE,
    &templates::MODULE,
    &tensors::MODULE,
    &scene::MODULE,
    &solids::MODULE,
    &net::MODULE,
    &serial::MODULE,
    &camera::MODULE,
    &hashes::MODULE,
    &archives::MODULE,
    &events::MODULE,
    &parallel::MODULE,
    &python::MODULE,
];
