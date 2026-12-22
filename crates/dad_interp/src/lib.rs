//! المفسّر الشجري: يمشي على الشجرة وينفذها مباشرة.
//!
//! بطيء مقارنة بالآلة الافتراضية القادمة، لكنه بسيط، ويبقى مرجعاً لصحة النتائج.

mod builtins;
mod env;
mod exec;
mod number;
mod ops;
mod support;
mod value;

pub use builtins::BUILTIN_NAMES;
pub use support::unsupported;
pub use value::Value;

use dad_ast::Program;
use dad_diagnostics::Diagnostic;
use dad_span::{Interner, SourceMap};
use env::Env;
use std::io::{BufRead, Write};

/// خطأ وقت التشغيل هو تشخيص عادي، فيعرضه العارض نفسه.
pub type RuntimeError = Box<Diagnostic>;
pub type Eval<T> = Result<T, RuntimeError>;

/// أقصى عمق للتقييم المتداخل. المفسّر يحتاج خيطاً بمكدس كبير، انظر [`STACK_SIZE`].
pub(crate) const MAX_DEPTH: usize = 10_000;

/// حجم المكدس المطلوب للخيط الذي يعمل فيه المفسّر والمحلل النحوي.
pub const STACK_SIZE: usize = 256 * 1024 * 1024;

pub struct Interp<'a> {
    pub(crate) sm: &'a SourceMap,
    pub(crate) names: &'a mut Interner,
    pub(crate) env: Env,
    pub(crate) out: &'a mut dyn Write,
    pub(crate) input: &'a mut dyn BufRead,
    /// طباعة الأعداد بالأرقام الغربية، يغيّرها ضبط_الأرقام.
    pub(crate) western: bool,
    pub(crate) depth: usize,
}

impl<'a> Interp<'a> {
    pub fn new(
        sm: &'a SourceMap,
        names: &'a mut Interner,
        out: &'a mut dyn Write,
        input: &'a mut dyn BufRead,
    ) -> Self {
        let env = Env::with_builtins(names);
        Interp {
            sm,
            names,
            env,
            out,
            input,
            western: false,
            depth: 0,
        }
    }

    /// ينفذ البرنامج كاملاً. البرنامج يجب أن يكون خالياً من الأخطاء النحوية،
    /// وأن يكون [`unsupported`] قد وافق عليه.
    pub fn run(&mut self, program: &Program) -> Eval<()> {
        let result = self.exec_all(&program.stmts).map(|_| ());
        // ما طُبع قبل الخطأ يجب أن يظهر قبله.
        let _ = self.out.flush();
        result
    }
}
