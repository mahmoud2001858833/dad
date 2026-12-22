//! المحلل اللفظي: يحوّل نص الملف إلى رموز.
//!
//! كل خصوصيات الكتابة العربية تُعالَج هنا (التشكيل، والتطويل، والهمزات، ونظاما الأرقام،
//! والفواصل العربية، والمحارف الخفية)، فلا تعرف المراحل التالية عنها شيئاً.

mod lexer;
mod normalize;
mod number;
mod token;

pub use lexer::tokenize;
pub use normalize::{normalize_ident, strip_diacritics, strip_marks};
pub use number::{digit_value, DigitSystem};
pub use token::{keyword, keyword_text, IntLit, Token, TokenKind, KEYWORDS};
