//! المحلل النحوي: يحوّل الرموز إلى شجرة، بالنزول التكراري للجمل وخوارزمية Pratt للتعابير.
//!
//! لا يتوقف عند أول خطأ: يسجل التشخيص، ويضع عقدة Error، ثم يكمل من بداية الجملة التالية.
//! الأخطاء التي يسببها خطأ سابق في الجملة نفسها لا تُعرض.

mod blocks;
mod cursor;
mod expr;
mod stmt;

use blocks::OpenBlock;
use dad_ast::Program;
use dad_diagnostics::Diagnostic;
use dad_lexer::Token;

/// أقصى تداخل للأقواس والكتل.
pub const MAX_NESTING: usize = 256;

/// `src` هو نص الملف الذي أُخذت منه الرموز.
pub fn parse(tokens: Vec<Token>, src: &str) -> (Program, Vec<Diagnostic>) {
    let toks: Vec<Token> = tokens
        .into_iter()
        .filter(|t| !t.kind.is_comment())
        .collect();
    if toks.is_empty() {
        return (Program { stmts: vec![] }, vec![]);
    }
    let mut p = Parser {
        toks,
        src,
        pos: 0,
        diags: vec![],
        panic: false,
        unclosed: false,
        newline_done: false,
        brackets: 0,
        nesting: 0,
        in_function: false,
        loops: 0,
        robbed: vec![],
    };
    let program = p.program();
    (program, p.diags)
}

pub(crate) struct Parser<'a> {
    toks: Vec<Token>,
    src: &'a str,
    pos: usize,
    diags: Vec<Diagnostic>,
    /// وُجد خطأ في الجملة الحالية، فنسكت حتى نصل إلى جملة جديدة.
    panic: bool,
    /// قوس لم يُغلق جعل المحلل اللفظي يتجاهل نهايات الأسطر بعده، فنستنتجها من بدايات الأسطر.
    unclosed: bool,
    newline_done: bool,
    brackets: usize,
    nesting: usize,
    in_function: bool,
    loops: usize,
    /// كتل أغلقتها «انتهى» أقل إزاحة منها، فالأرجح أن «انتهى» الخاصة بها ناقصة.
    robbed: Vec<OpenBlock>,
}
