//! تعليمات ضاد وشكل البرنامج المترجم.
//!
//! الآلة مكدّسة: كل تعليمة تأخذ قيمها من قمة المكدس وتضع ناتجها عليه. التعليمة بايت واحد، وبعده
//! معامل من بايتين إن احتاجته. المعامل الأكبر من ٦٥٥٣٥ تسبقه `Extended` وفيها نصفه الأعلى.
//!
//! كل ما هنا بيانات بلا مؤشرات، فيمكن حفظ الترجمة في ملف لاحقاً.

pub mod arith;
mod code;
mod dis;
mod op;
mod types;
mod verify;

pub use code::*;
pub use dis::disassemble;
pub use op::{Op, Operand};
pub use types::{TypeKind, TypeSpec};
pub use verify::{max_depth, stack_effect, verify, Effect};
