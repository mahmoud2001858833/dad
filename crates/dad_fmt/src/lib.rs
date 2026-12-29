//! المنسّق: يعيد كتابة الشيفرة بشكل قياسي واحد، دون أن يغيّر معناها.
//!
//! يعمل على الرموز لا على الشجرة، لأن الرموز تحتفظ بالتعليقات وبالنصوص كما كُتبت.
//! خاصيتان مضمونتان بالاختبار: الشجرة قبل التنسيق وبعده واحدة، وتنسيق الناتج لا يغيّره.

mod layout;
mod pieces;

use dad_diagnostics::Diagnostic;
use dad_lexer::{digit_value, strip_marks, tokenize, DigitSystem, Token, TokenKind};
use dad_span::{FileId, Interner, SourceMap};
use pieces::{pieces, Piece};
use std::collections::HashMap;

/// أقصى طول للسطر قبل أن نكسره.
const WIDTH: usize = 100;
const STEP: usize = 4;

#[derive(Clone, Copy)]
pub struct Options {
    pub digits: DigitSystem,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            digits: DigitSystem::Eastern,
        }
    }
}

/// ينسّق ملفاً صحيح الصياغة. `builtins` الأسماء المدمجة: الشكل المطبَّع ثم الشكل الرسمي.
///
/// أخطاء المحلل اللفظي ترجع كما هي، والأخطاء النحوية على المستدعي أن يفحصها قبلنا.
pub fn format(
    src: &str,
    opts: Options,
    builtins: &HashMap<String, String>,
) -> Result<String, Vec<Diagnostic>> {
    let mut names = Interner::new();
    let (tokens, diags) = tokenize(src, FileId(0), &mut names);
    if diags.iter().any(Diagnostic::is_error) {
        return Err(diags);
    }
    let mut f = Formatter {
        src,
        opts,
        builtins,
        out: String::with_capacity(src.len()),
        blocks: vec![],
        last_end: 0,
        opened: true,
    };
    f.file(&tokens);
    Ok(f.out)
}

/// شجرة البرنامج بلا مواقع، أو None إن كان فيه خطأ صياغة. نقارن بها قبل التنسيق وبعده.
pub fn tree(src: &str) -> Option<String> {
    let (mut sm, mut names) = (SourceMap::new(), Interner::new());
    let file = sm.add("ملف", src.to_owned());
    let src = sm.file(file).src.clone();
    let (tokens, diags) = tokenize(&src, file, &mut names);
    let (program, more) = dad_parser::parse(tokens, &src, &mut names);
    if diags.iter().chain(&more).any(Diagnostic::is_error) {
        return None;
    }
    let text = dad_ast::print_program(&program, &sm, &names);
    // كل عقدة تنتهي بموقعها: «  [3:9-3:12]».
    let bare = text.lines().map(|l| match l.rfind("  [") {
        Some(i) if l.ends_with(']') => &l[..i],
        _ => l,
    });
    Some(bare.collect::<Vec<_>>().join("\n"))
}

/// ما نحتاجه لكتابة نص كل رمز.
pub(crate) struct Speller<'a> {
    pub src: &'a str,
    pub opts: Options,
    pub builtins: &'a HashMap<String, String>,
}

impl Speller<'_> {
    pub fn raw(&self, t: &Token) -> &str {
        &self.src[t.span.start as usize..t.span.end as usize]
    }

    pub fn text(&self, t: &Token) -> String {
        if let Some(k) = dad_lexer::keyword_text(&t.kind) {
            return k.to_owned();
        }
        let raw = self.raw(t);
        match &t.kind {
            TokenKind::Ident(_) => {
                let known = self.builtins.get(&dad_lexer::normalize_ident(raw));
                let bare = known.map_or_else(|| strip_marks(raw), |n| strip_marks(n));
                // «ـ٥» اسم، وبلا تطويله عدد. و«ـ» وحدها لا يبقى منها شيء.
                match bare.chars().next() {
                    Some(c) if digit_value(c).is_none() => bare,
                    _ => raw.to_owned(),
                }
            }
            TokenKind::Int(_) | TokenKind::Float(_) => self.number(raw),
            TokenKind::Comma => "،".to_owned(),
            TokenKind::SafeDot => "؟.".to_owned(),
            TokenKind::Coalesce => "؟؟".to_owned(),
            TokenKind::Comment | TokenKind::DocComment => comment(raw),
            _ => raw.to_owned(),
        }
    }

    fn number(&self, raw: &str) -> String {
        // الست عشري يُكتب بالأرقام الغربية دائماً.
        if raw.contains(['x', 'X']) {
            return raw.to_owned();
        }
        let eastern = self.opts.digits == DigitSystem::Eastern;
        raw.chars()
            .map(|c| match (digit_value(c), c) {
                (Some((d, _)), _) => {
                    let zero = if eastern { '٠' } else { '0' };
                    char::from_u32(zero as u32 + u32::from(d)).unwrap_or(c)
                }
                (None, '.' | '٫') => {
                    if eastern {
                        '٫'
                    } else {
                        '.'
                    }
                }
                (None, 'E') => 'e',
                _ => c,
            })
            .collect()
    }
}

/// مسافة بعد علامة التعليق، ولا مسافات في آخره.
fn comment(raw: &str) -> String {
    let raw = raw.trim_end();
    if raw.starts_with("#[") || raw.starts_with("#!") {
        return raw.to_owned();
    }
    let marks = if raw.starts_with("##") { 2 } else { 1 };
    let (mark, text) = raw.split_at(marks);
    if text.is_empty() || text.starts_with([' ', '\t', '#']) {
        raw.to_owned()
    } else {
        format!("{mark} {text}")
    }
}

struct Formatter<'a> {
    src: &'a str,
    opts: Options,
    builtins: &'a HashMap<String, String>,
    out: String,
    /// الكتل المفتوحة، وصح إن كانت الكتلة صنفاً.
    blocks: Vec<bool>,
    last_end: usize,
    /// السطر السابق فتح كتلة، أو نحن في أول الملف: لا سطر فارغ بعده.
    opened: bool,
}

impl Formatter<'_> {
    fn file(&mut self, tokens: &[Token]) {
        let mut rest = tokens;
        while let Some(first) = rest.first() {
            match &first.kind {
                TokenKind::Eof => break,
                TokenKind::Newline => rest = &rest[1..],
                k if k.is_comment() && self.alone(rest) => {
                    let text = self.speller().text(first);
                    self.line(first, &text, false);
                    self.last_end = first.span.end as usize;
                    rest = &rest[1..];
                }
                _ => {
                    let end = rest
                        .iter()
                        .position(|t| matches!(t.kind, TokenKind::Newline | TokenKind::Eof))
                        .unwrap_or(rest.len());
                    self.statement(&rest[..end]);
                    rest = &rest[end..];
                }
            }
        }
        while self.out.ends_with(char::is_whitespace) {
            self.out.pop();
        }
        if !self.out.is_empty() {
            self.out.push('\n');
        }
    }

    fn speller(&self) -> Speller<'_> {
        Speller {
            src: self.src,
            opts: self.opts,
            builtins: self.builtins,
        }
    }

    /// تعليق لا شيء بعده في سطره.
    fn alone(&self, rest: &[Token]) -> bool {
        rest.get(1).is_none_or(|next| {
            matches!(next.kind, TokenKind::Newline | TokenKind::Eof)
                || self.src[rest[0].span.end as usize..next.span.start as usize].contains('\n')
        })
    }

    fn line(&mut self, first: &Token, text: &str, closes: bool) {
        let gap = &self.src[self.last_end..first.span.start as usize];
        if gap.matches('\n').count() > 1 && !self.opened && !closes {
            self.out.push('\n');
        }
        for _ in 0..self.blocks.len() * STEP {
            self.out.push(' ');
        }
        self.out.push_str(text);
        self.out.push('\n');
        self.opened = false;
    }

    fn statement(&mut self, all: &[Token]) {
        use TokenKind::*;
        let mut tokens = all;
        // التعليق في آخر السطر جزء منه، ولا يُحسب من طوله.
        let mut tail = String::new();
        while let Some((last, before)) = tokens.split_last() {
            if !last.kind.is_comment() || before.is_empty() {
                break;
            }
            tail.insert_str(0, &format!("  {}", self.speller().text(last)));
            tokens = before;
        }
        let first = &tokens[0].kind;
        let closes = matches!(first, KwEnd | KwElse | KwCatch | KwFinally | KwCase);
        let was_class = if closes { self.blocks.pop() } else { None };
        let in_class = self.blocks.last() == Some(&true);
        let operator = in_class && self.speller().raw(&tokens[0]) == "عامل" && tokens.len() > 1;
        let parts = pieces(&self.speller(), tokens, operator);
        let indent = self.blocks.len() * STEP;
        let has_comment = parts.iter().any(|p: &Piece| p.comment);
        let mut text = if has_comment {
            layout::keep_lines(&parts, indent)
        } else {
            layout::statement(&parts, indent)
        };
        text.push_str(&tail);
        self.line(&all[0], &text, closes);
        self.last_end = all[all.len() - 1].span.end as usize;
        let opens = match first {
            KwIf | KwWhile | KwFor | KwTry | KwWith | KwMatch | KwClass => true,
            KwFunc => tokens.get(1).is_some_and(|t| t.kind != LParen),
            KwAsync => tokens.get(1).is_some_and(|t| t.kind == KwFunc),
            KwElse | KwCatch | KwFinally | KwCase => true,
            _ => operator,
        };
        if opens {
            self.blocks.push(match was_class {
                Some(c) => c,
                None => *first == KwClass,
            });
            self.opened = true;
        }
    }
}
