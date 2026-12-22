//! مواقع النص، وجدول الملفات، وجدول الأسماء.
//!
//! المواقع تُخزَّن بالبايت، لكن الأعمدة التي يراها المستخدم تُحسب بالمحارف دائماً،
//! لأن الحرف العربي بايتان في UTF-8.

mod digits;
mod interner;
mod source;

pub use digits::{eastern, to_eastern};
pub use interner::{Interner, Symbol};
pub use source::{FileId, LineCol, SourceFile, SourceMap, Span};
