use dad_lexer::{keyword_text, IntLit, Token, TokenKind};
use dad_span::{Interner, SourceMap};
use std::fmt::Write;

/// رمز في كل سطر: موقعه (سطر:عمود)، ومداه بالبايت، ونوعه، وقيمته.
pub fn dump(tokens: &[Token], sm: &SourceMap, names: &Interner) -> String {
    let mut out = String::new();
    for t in tokens {
        let at = sm.line_col(t.span.file, t.span.start as usize);
        let kind = match &t.kind {
            TokenKind::Ident(s) => format!("Ident «{}»", names.resolve(*s)),
            TokenKind::Int(IntLit::Small(n)) => format!("Int {n}"),
            TokenKind::Int(IntLit::Big(s)) => format!("Int {s}"),
            TokenKind::Float(v) => format!("Float {v:?}"),
            TokenKind::StrPart(s) => format!("StrPart {s:?}"),
            k => match keyword_text(k) {
                Some(word) => format!("{k:?} «{word}»"),
                None => format!("{k:?}"),
            },
        };
        let _ = writeln!(
            out,
            "{}:{}\t{}..{}\t{kind}",
            at.line, at.col, t.span.start, t.span.end
        );
    }
    out
}
