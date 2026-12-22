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
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{Token, TokenKind};
use dad_span::{Interner, Span};
use std::collections::HashMap;

/// أقصى تداخل للأقواس والكتل.
pub const MAX_NESTING: usize = 256;

/// في أول ملف وحدة: تصلح كلمات اللغة أسماء لدوالها وما تستورده، لأن مستخدمها يكتبها بعد نقطة.
const LIBRARY: &str = "# ضاد: أسماء محجوزة";

/// `src` هو نص الملف الذي أُخذت منه الرموز.
pub fn parse(tokens: Vec<Token>, src: &str, names: &mut Interner) -> (Program, Vec<Diagnostic>) {
    let docs = docs(&tokens, src);
    let toks: Vec<Token> = tokens
        .into_iter()
        .filter(|t| !t.kind.is_comment())
        .collect();
    if toks.is_empty() {
        return (
            Program {
                stmts: vec![],
                beyond_core: None,
            },
            vec![],
        );
    }
    let mut p = Parser {
        toks,
        src,
        names,
        docs,
        pos: 0,
        diags: vec![],
        panic: false,
        unclosed: false,
        newline_done: false,
        brackets: 0,
        nesting: 0,
        in_function: false,
        in_class: false,
        in_handler: false,
        loops: 0,
        above: vec![],
        robbed: vec![],
        beyond: None,
        library: src.lines().take(5).any(|l| l.trim() == LIBRARY),
    };
    let mut program = p.program();
    program.beyond_core = p.beyond;
    (program, p.diags)
}

/// تعليقات ## التي تسبق كل جملة مباشرة، حسب رقم أول رمز فيها بعد حذف التعليقات.
fn docs(tokens: &[Token], src: &str) -> HashMap<usize, String> {
    let mut found = HashMap::new();
    let mut doc = String::new();
    let mut index = 0;
    for t in tokens {
        match t.kind {
            TokenKind::DocComment => {
                let range = t.span.start as usize..t.span.end as usize;
                let raw = src.get(range).unwrap_or("");
                let line = raw.trim_start_matches('#').trim_end();
                // المسافات بعد الأولى إزاحة مقصودة، كما في قائمة المعاملات.
                doc.push_str(line.strip_prefix(' ').unwrap_or(line));
                doc.push('\n');
            }
            TokenKind::Comment => {}
            _ => {
                if t.kind != TokenKind::Newline && !doc.is_empty() {
                    let text = std::mem::take(&mut doc);
                    if t.line_start {
                        found.insert(index, text.trim_end().to_owned());
                    }
                }
                index += 1;
            }
        }
    }
    found
}

/// هل هذه الأخطاء كلها لأن الشيفرة لم تكتمل بعد؟ تستخدمها الطرفية التفاعلية لتنتظر سطراً آخر.
pub fn is_incomplete(tokens: &[Token], diags: &[Diagnostic]) -> bool {
    let waiting = tokens
        .iter()
        .rev()
        .map(|t| &t.kind)
        .find(|k| !k.is_comment() && !matches!(k, TokenKind::Eof | TokenKind::Newline))
        .is_some_and(TokenKind::continues_line);
    let open = |d: &&Diagnostic| {
        matches!(
            d.code,
            ErrorCode::UNCLOSED_BLOCK | ErrorCode::UNCLOSED_BRACKET | ErrorCode::UNCLOSED_COMMENT
        ) || (d.code == ErrorCode::UNCLOSED_STRING && d.notes.is_empty())
    };
    let mut errors = diags.iter().filter(|d| d.is_error()).peekable();
    if errors.peek().is_none() {
        return false;
    }
    errors.all(|d| open(&d) || (waiting && d.code == ErrorCode::EXPECTED_VALUE))
}

pub(crate) struct Parser<'a> {
    toks: Vec<Token>,
    src: &'a str,
    names: &'a mut Interner,
    docs: HashMap<usize, String>,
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
    /// نحن مباشرة داخل صنف، فقد نجد «عامل +» ومزخرفات.
    in_class: bool,
    /// داخل فرع «التقط»، حيث «ارفع» وحدها تعيد رفع الخطأ.
    in_handler: bool,
    loops: usize,
    /// أسماء المزخرفات المكتوبة فوق الدالة التي نقرؤها الآن.
    above: Vec<String>,
    /// كتل أغلقتها «انتهى» أقل إزاحة منها، فالأرجح أن «انتهى» الخاصة بها ناقصة.
    robbed: Vec<OpenBlock>,
    /// أول ميزة خارج النواة.
    beyond: Option<(Span, &'static str)>,
    /// في أوله السطر `LIBRARY`.
    library: bool,
}
