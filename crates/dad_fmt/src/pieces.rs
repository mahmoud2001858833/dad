//! يحوّل رموز الجملة إلى قطع نصية، ويقرر المسافة قبل كل قطعة.

use crate::Speller;
use dad_lexer::{Token, TokenKind};
use TokenKind::*;

pub(crate) struct Piece {
    pub text: String,
    /// مسافة بينها وبين ما قبلها إن بقيتا في سطر واحد.
    pub space: bool,
    /// كان بعدها سطر جديد في الأصل.
    pub newline_after: bool,
    pub comment: bool,
    pub kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Open,
    Close,
    Comma,
    /// عامل بين قيمتين: الأقل رقماً يُكسر السطر عنده أولاً.
    Op(u8),
    /// `|>`: كل خطوة في سطر يبدأ به.
    Pour,
    For,
    If,
    Other,
}

/// قيمة انتهت: ما بعدها عامل ثنائي، أو قوس استدعاء، أو فهرس.
fn ends_value(k: &TokenKind) -> bool {
    matches!(
        k,
        Ident(_)
            | Int(_)
            | Float(_)
            | StrEnd
            | KwTrue
            | KwFalse
            | KwNull
            | KwSuper
            | RParen
            | RBracket
            | RBrace
    )
}

pub(crate) fn pieces(sp: &Speller<'_>, tokens: &[Token], operator_decl: bool) -> Vec<Piece> {
    let mut out: Vec<Piece> = vec![];
    let mut open: Vec<&TokenKind> = vec![];
    // الرمز السابق كقيمة: الكلمة المفتاحية بعد النقطة أو بعد «دالة» اسم عادي.
    let mut before: Option<&TokenKind> = None;
    let mut named = false;
    let mut unary = false;
    // «من .وحدة استورد س» و«من . استورد س»: النقطة هنا بداية المسار، لا وصول إلى خاصية.
    let from = matches!(tokens.first().map(|t| &t.kind), Some(KwFrom));
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let start = i;
        let (text, kind);
        if t.kind == StrStart {
            let end = string_end(tokens, i);
            text = string(sp, &tokens[i..=end]);
            i = end;
            kind = Kind::Other;
        } else {
            text = sp.text(t);
            kind = match &t.kind {
                LParen | LBracket | LBrace => Kind::Open,
                RParen | RBracket | RBrace => Kind::Close,
                Comma => Kind::Comma,
                KwFor => Kind::For,
                KwIf => Kind::If,
                k if before.is_some_and(ends_value) || named => op(k),
                _ => Kind::Other,
            };
        }
        let value_before = named || before.is_some_and(ends_value);
        // «عامل + (ذات)» و«عامل [] (ذات)»: الرمز اسم، لا عملية.
        let operator_name = operator_decl && open.is_empty() && !out.is_empty();
        let space = match (before, &t.kind) {
            (None, _) => false,
            (Some(LParen | LBracket | LBrace), _) => false,
            (_, RParen | RBracket | RBrace | Comma) => false,
            _ if operator_name => {
                // «[]=» كلمة واحدة، وما عداها مفصول.
                !(matches!(t.kind, Eq) && *before.unwrap_or(&Eof) == RBracket)
            }
            (Some(KwFrom), Dot) if from && out.len() == 1 => true,
            (Some(Dot), KwImport) if from => true,
            (Some(Dot | SafeDot | At), _) | (_, Dot | SafeDot) => false,
            _ if unary => false,
            (_, Colon) => false,
            (Some(Colon), _) => open.last() != Some(&&LBracket),
            (Some(KwFunc), LParen) => false,
            (_, LParen | LBracket) => !value_before,
            _ => true,
        };
        unary = matches!(t.kind, Plus | Minus | Star | StarStar) && !value_before && !operator_name;
        named = matches!(before, Some(Dot | SafeDot))
            || matches!(before, Some(KwFunc)) && !matches!(t.kind, LParen);
        match &t.kind {
            LParen | LBracket | LBrace => open.push(&t.kind),
            RParen | RBracket | RBrace => {
                open.pop();
            }
            _ => {}
        }
        let end = tokens[i].span.end as usize;
        let newline_after = tokens
            .get(i + 1)
            .is_some_and(|n| sp.src[end..n.span.start as usize].contains('\n'));
        out.push(Piece {
            text,
            space,
            newline_after,
            comment: tokens[start].kind.is_comment(),
            kind,
        });
        if !tokens[start].kind.is_comment() {
            before = Some(&tokens[i].kind);
        }
        i += 1;
    }
    out
}

fn op(k: &TokenKind) -> Kind {
    match k {
        Pour => Kind::Pour,
        KwOr => Kind::Op(0),
        KwAnd => Kind::Op(1),
        EqEq | NotEq | Lt | Gt | LtEq | GtEq => Kind::Op(2),
        Pipe | Amp | Coalesce => Kind::Op(3),
        Plus | Minus => Kind::Op(4),
        Star | Slash | SlashSlash | Percent => Kind::Op(5),
        _ => Kind::Other,
    }
}

fn string_end(tokens: &[Token], start: usize) -> usize {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate().skip(start) {
        match t.kind {
            StrStart => depth += 1,
            StrEnd => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i;
        }
    }
    tokens.len() - 1
}

/// النص كما كُتب، والتعابير داخله منسّقة.
fn string(sp: &Speller<'_>, tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].kind != InterpStart {
            out.push_str(sp.raw(&tokens[i]));
            i += 1;
            continue;
        }
        let mut depth = 0;
        let end = (i..tokens.len())
            .find(|j| {
                match tokens[*j].kind {
                    InterpStart => depth += 1,
                    InterpEnd => depth -= 1,
                    _ => {}
                }
                depth == 0
            })
            .unwrap_or(tokens.len() - 1);
        let inner = &tokens[i + 1..end];
        let verbatim = inner.iter().any(|t| t.kind.is_comment());
        if verbatim {
            let (from, to) = (tokens[i].span.start as usize, tokens[end].span.end as usize);
            out.push_str(&sp.src[from..to]);
        } else {
            let text = crate::layout::flat(&pieces(sp, inner, false));
            // «{{» قوس حرفي داخل النص، فنفصل بينهما.
            let gap = if text.starts_with('{') { " " } else { "" };
            out.push_str(&format!("{{{gap}{text}{gap}}}"));
        }
        i = end + 1;
    }
    out
}
