//! المشي على الرموز، وتسجيل الأخطاء، والتعافي منها.

use crate::{Parser, MAX_NESTING};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{keyword_text, Token, TokenKind};
use dad_span::{eastern, Span};
use TokenKind::*;

/// كلمة لا تأتي إلا في أول جملة، فظهورها وسط تعبير يعني أن ما قبلها لم يكتمل.
pub(crate) fn only_starts_statement(k: &TokenKind) -> bool {
    matches!(
        k,
        KwVar
            | KwConst
            | KwWhile
            | KwEnd
            | KwBreak
            | KwContinue
            | KwReturn
            | KwClass
            | KwTry
            | KwCatch
            | KwFinally
            | KwRaise
            | KwImport
            | KwFrom
            | KwNonlocal
            | KwGlobal
            | KwPass
            | KwAssert
            | KwDel
            | KwWith
            | KwMatch
            | KwCase
            | KwAsync
            | At
    )
}

impl Parser<'_> {
    /// هل يبدأ الرمز `i` جملة جديدة رغم أن قوساً قبله ما زال مفتوحاً؟
    ///
    /// «إذا» و«لكل» تأتيان داخل التعابير أيضاً، فنميزهما بما بعدهما: الجملة تصل إلى «انتهى»،
    /// والتعبير يصل قبلها إلى «وإلا» بعدها قيمة، أو إلى قوس الإغلاق.
    pub fn starts_statement(&self, i: usize) -> bool {
        let t = &self.toks[i];
        if !t.line_start {
            return false;
        }
        match t.kind {
            KwFunc => return self.toks.get(i + 1).is_some_and(|n| n.kind != LParen),
            KwIf | KwFor => {}
            ref k => return only_starts_statement(k),
        }
        let mut depth = 0usize;
        for (j, t) in self.toks.iter().enumerate().skip(i + 1) {
            match t.kind {
                LParen | LBracket | LBrace | InterpStart => depth += 1,
                RParen | RBracket | RBrace | InterpEnd if depth == 0 => return false,
                RParen | RBracket | RBrace | InterpEnd => depth -= 1,
                // «وإلا» الجملة أول سطرها دائماً، وبعدها سطر جديد أو «إذا».
                KwElse if depth == 0 => {
                    let next = self.toks.get(j + 1);
                    return t.line_start && next.is_none_or(|n| n.line_start || n.kind == KwIf);
                }
                Eof => return true,
                ref k if t.line_start && only_starts_statement(k) => return true,
                _ => {}
            }
        }
        true
    }

    /// هل نحن عند نهاية سطر أخفاها قوس غير مغلق؟
    fn at_hidden_newline(&self) -> bool {
        self.unclosed
            && self.brackets == 0
            && !self.newline_done
            && self.pos > 0
            && self.toks[self.pos].line_start
    }

    pub fn peek(&self) -> &TokenKind {
        if self.at_hidden_newline() {
            return &Newline;
        }
        &self.toks[self.pos].kind
    }

    /// «لكل» داخل تعبير، وليست حلقة بدأت بعد قوس منسي.
    pub fn at_comprehension(&self) -> bool {
        self.at(&KwFor) && !self.starts_statement(self.pos)
    }

    pub fn peek_next(&self) -> &TokenKind {
        &self.toks[(self.pos + 1).min(self.toks.len() - 1)].kind
    }

    pub fn at(&self, k: &TokenKind) -> bool {
        self.peek() == k
    }

    pub fn here(&self) -> Span {
        self.toks[self.pos].span
    }

    /// مدى آخر رمز استُهلك.
    pub fn previous(&self) -> Span {
        self.toks[self.pos.saturating_sub(1)].span
    }

    pub fn bump(&mut self) -> Token {
        let tok = self.toks[self.pos].clone();
        if self.at_hidden_newline() {
            self.newline_done = true;
            return Token {
                kind: Newline,
                ..tok
            };
        }
        if tok.kind != Eof {
            self.pos += 1;
            self.newline_done = false;
        }
        tok
    }

    pub fn eat(&mut self, k: &TokenKind) -> bool {
        let hit = self.at(k);
        if hit {
            self.bump();
        }
        hit
    }

    pub fn skip_newlines(&mut self) {
        while self.at(&Newline) {
            self.bump();
        }
    }

    /// السطر انتهى هنا، أو بدأت جملة جديدة قبل أن تكتمل السابقة.
    pub fn at_line_break(&self) -> bool {
        matches!(self.peek(), Newline | Eof) || self.toks[self.pos].line_start
    }

    // ───── الأخطاء ─────

    /// هل في السطر الحالي خطأ لفظي سُجّل من قبل؟ عندها يكون الخطأ النحوي نتيجة له.
    fn line_has_lexical_error(&self) -> bool {
        let ends = |t: &Token| matches!(t.kind, Newline | Eof);
        let mut start = self.pos;
        if start > 0 && ends(&self.toks[start]) {
            start -= 1;
        }
        while start > 0 && !self.toks[start].line_start {
            start -= 1;
        }
        let rest = self.toks[start + 1..]
            .iter()
            .take_while(|t| !t.line_start && !ends(t));
        self.toks[start].kind == Error || rest.into_iter().any(|t| t.kind == Error)
    }

    /// يسجل خطأً ويكمل من مكانه، للأخطاء التي نعرف قصد كاتبها.
    pub fn report(&mut self, d: Diagnostic) {
        if !self.panic && !self.line_has_lexical_error() {
            self.diags.push(d);
        }
    }

    /// يسجل خطأً ويوقف تحليل الجملة الحالية.
    pub fn fail(&mut self, d: Diagnostic) {
        self.report(d);
        self.panic = true;
    }

    /// بعد خطأ في جملة بدأت عند `start`: يتخطى إلى بداية الجملة التالية.
    pub fn sync(&mut self, start: usize) {
        self.panic = false;
        self.brackets = 0;
        loop {
            let tok = &self.toks[self.pos];
            match tok.kind {
                Eof => break,
                Newline => {
                    self.pos += 1;
                    break;
                }
                _ if tok.line_start
                    && self.pos > start
                    && (self.unclosed || self.starts_statement(self.pos)) =>
                {
                    break
                }
                _ => self.pos += 1,
            }
        }
        self.newline_done = true;
    }

    /// يصف الرمز الحالي بكلام مفهوم للمبتدئ.
    pub fn found(&self) -> String {
        let t = &self.toks[self.pos];
        match self.peek() {
            Newline => "نهاية السطر".into(),
            Eof => "نهاية الملف".into(),
            Ident(_) => format!("الاسم «{}»", self.text(t.span)),
            Int(_) | Float(_) => format!("العدد {}", self.text(t.span)),
            StrStart => "نصاً".into(),
            InterpEnd => "«}»".into(),
            StrEnd | StrPart(_) => "نهاية النص".into(),
            k => format!("«{}»", keyword_text(k).unwrap_or(self.text(t.span))),
        }
    }

    pub fn text(&self, span: Span) -> &str {
        self.src
            .get(span.start as usize..span.end as usize)
            .unwrap_or("")
    }

    /// خطأ عام: توقعنا شيئاً ووجدنا غيره.
    pub fn unexpected(&mut self, expected: &str) {
        if let Some(d) = self.stuck_and() {
            return self.fail(d);
        }
        let found = self.found();
        let d = Diagnostic::error(
            ErrorCode::UNEXPECTED,
            format!("توقعت {expected} هنا، لكن وجدت {found}"),
        );
        let d = if self.at_line_break() {
            let after = self.previous();
            d.label(after.end_point(), format!("ينقص {expected} بعد هذا"))
                .help(format!("أكمل السطر بـ {expected}"))
        } else {
            d.label(self.here(), "لم أتوقع هذا هنا")
                .help(if expected.starts_with("«،»") {
                    "إن كانت قيمة جديدة فضع قبلها «،»، وإلا فاحذفها أو ضع بينهما عملية مثل +"
                        .to_owned()
                } else {
                    format!("ضع قبله {expected}، أو احذفه إن كُتب بالخطأ")
                })
        };
        self.fail(d);
    }

    /// «وعمره» بعد قيمة مكتملة: الأغلب أن الواو أداة ربط التصقت بالكلمة التالية.
    pub fn stuck_and(&self) -> Option<Diagnostic> {
        let span = self.here();
        let word = self.text(span);
        let rest = word.strip_prefix('و').filter(|r| !r.is_empty())?;
        if !matches!(self.peek(), Ident(_)) || self.at_line_break() {
            return None;
        }
        Some(
            Diagnostic::error(ErrorCode::UNEXPECTED, format!("لم أتوقع الاسم «{word}» هنا"))
                .label(span, "هل الواو هنا للربط؟")
                .help(format!("للربط بين شرطين اترك مسافة بعد الواو: و {rest}"))
                .fix("افصل الواو", span, format!("و {rest}")),
        )
    }

    pub fn expect(&mut self, k: &TokenKind, name: &str) -> bool {
        if self.panic {
            return false;
        }
        let ok = self.eat(k);
        if !ok {
            self.unexpected(name);
        }
        ok
    }

    // ───── الأقواس ─────

    /// يستهلك قوس الفتح ويرجع مداه.
    pub fn open_bracket(&mut self) -> Span {
        let span = self.bump().span;
        self.brackets += 1;
        span
    }

    /// هل يوجد لهذا القوس ما يغلقه لاحقاً، قبل أن تبدأ جملة جديدة؟
    fn closes_later(&self) -> bool {
        let mut depth = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(self.pos) {
            match t.kind {
                LParen | LBracket | LBrace | InterpStart => depth += 1,
                RParen | RBracket | RBrace | InterpEnd if depth == 0 => return true,
                RParen | RBracket | RBrace | InterpEnd => depth -= 1,
                Newline | Eof => return false,
                _ if self.starts_statement(i) => return false,
                _ => {}
            }
        }
        false
    }

    pub fn close_bracket(&mut self, open: Span, close: &TokenKind, text: &str) {
        self.brackets = self.brackets.saturating_sub(1);
        if self.panic {
            return;
        }
        if self.toks[self.pos].kind == *close {
            self.pos += 1;
            self.newline_done = false;
            return;
        }
        if self.closes_later() {
            self.brackets += 1;
            self.unexpected(&format!("«،» أو «{text}»"));
            return;
        }
        let opener = self.text(open).to_owned();
        let end = self.previous().end_point();
        self.unclosed = true;
        let mut d = Diagnostic::error(
            ErrorCode::UNCLOSED_BRACKET,
            format!("القوس «{opener}» لم يُغلق"),
        )
        .label(open, "فُتح القوس هنا")
        .help(format!("أضف «{text}» في نهاية هذا الجزء"));
        if !matches!(self.toks[self.pos].kind, InterpEnd) {
            d = d.fix(format!("أضف «{text}»"), end, text);
        }
        self.fail(d);
    }

    // ───── العمق ─────

    /// يحمي من انهيار المكدس مع التداخل الشديد.
    pub fn nested<T>(&mut self, fallback: T, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.nesting >= MAX_NESTING {
            let d = Diagnostic::error(ErrorCode::TOO_NESTED, "التداخل هنا أعمق من اللازم")
                .label(
                    self.here(),
                    format!("تجاوز الحد وهو {} مستوى", eastern(MAX_NESTING)),
                )
                .help("قسّم التعبير إلى أجزاء، واحفظ كل جزء في متغير");
            self.fail(d);
            return fallback;
        }
        self.nesting += 1;
        let r = f(self);
        self.nesting -= 1;
        r
    }
}
