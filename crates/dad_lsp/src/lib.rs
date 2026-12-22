//! خادم اللغة: يربط المحلل والمدقق والمنسّق بأي محرر يتكلم Language Server Protocol.

pub mod complete;
pub mod db;
pub mod hover;
pub mod index;
pub mod pos;
pub mod rename;
mod server;
pub mod view;
mod words;

pub use server::{serve, stdio, Talk};
