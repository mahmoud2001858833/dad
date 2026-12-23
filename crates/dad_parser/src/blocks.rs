//! الكتل التي تنتهي بـ «انتهى»، وتخمين مكان «انتهى» الناقصة من الإزاحة.
//!
//! الإزاحة لا تؤثر على معنى البرنامج أبداً. نستخدمها فقط لنكتب رسالة خطأ أدق.

use crate::Parser;
use dad_ast::Block;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{normalize_ident, TokenKind};
use dad_span::Span;
use TokenKind::*;

/// كتلة مفتوحة ننتظر «انتهى» الخاصة بها.
#[derive(Clone, Debug)]
pub(crate) struct OpenBlock {
    word: &'static str,
    span: Span,
    /// رقم الرمز الذي بدأت به.
    token: usize,
}

impl Parser<'_> {
    /// يسجل بداية كتلة عند الرمز الحالي (كلمتها المفتاحية).
    pub fn open_block(&self, word: &'static str) -> OpenBlock {
        OpenBlock {
            word,
            span: self.here(),
            token: self.pos,
        }
    }

    /// عدد المحارف قبل الرمز في سطره.
    fn indent(&self, token: usize) -> usize {
        let at = self.toks[token].span.start as usize;
        let line = self.src[..at].rfind('\n').map_or(0, |i| i + 1);
        self.src[line..at].chars().count()
    }

    /// نهاية سطر رأس الكتلة، مثل نهاية «إذا س > ٥».
    pub fn header_end(&mut self, start: usize, word: &str) {
        if !self.panic && self.at(&Colon) {
            let span = self.here();
            self.report(
                Diagnostic::error(
                    ErrorCode::UNEXPECTED,
                    format!("لا حاجة إلى النقطتين بعد «{word}»"),
                )
                .label(span, "احذف النقطتين")
                .help("نهاية السطر تكفي لبدء الكتلة، وكلمة «انتهى» تغلقها")
                .fix("احذف النقطتين", span, ""),
            );
            self.bump();
        }
        if self.panic {
            return self.sync(start);
        }
        if !self.eat(&Newline) && !self.at(&Eof) {
            let extra = self.then_word();
            let d = extra
                .or_else(|| self.stuck_and())
                .or_else(|| self.odd_comparison())
                .unwrap_or_else(|| {
                    Diagnostic::error(
                        ErrorCode::EXTRA_AFTER_STMT,
                        format!("كتلة «{word}» تبدأ من سطر جديد"),
                    )
                    .label(self.here(), "الشرط أو القيمة اكتملا قبل هذا")
                    .help("إن كان هذا بداية الكتلة فانقله إلى سطر جديد، وإلا فتأكد من العملية قبله")
                });
            self.fail(d);
            self.sync(start);
            // «إذا صح اطبع(١) انتهى» في سطر واحد: الكتلة مغلقة، فلا نشكو من «انتهى» ناقصة.
            if self.pos >= 2
                && self.toks[self.pos - 1].kind == Newline
                && self.toks[self.pos - 2].kind == KwEnd
            {
                self.pos -= 2;
            }
        }
    }

    /// «س => ٣» رمز مقلوب، و«س يساوي ٣» كلمة بدل الرمز.
    pub fn odd_comparison(&self) -> Option<Diagnostic> {
        let span = self.here();
        let (right, title, label, help) = if self.at(&FatArrow) {
            (
                ">=",
                "«أكبر من أو يساوي» تُكتب >=".to_owned(),
                "علامة = بعد > لا قبلها",
                "الرمز => للدوال القصيرة فقط: دالة(س) => س * ٢",
            )
        } else {
            let word = self.text(span);
            let right = match normalize_ident(word).as_ref() {
                "يساوي" => "==",
                "اكبر" => ">",
                "اصغر" => "<",
                _ => return None,
            };
            (
                right,
                format!("المقارنة تُكتب بالرمز {right} لا بكلمة «{word}»"),
                "ضع الرمز هنا",
                "رموز المقارنة: == و != و < و > و <= و >=",
            )
        };
        let d = Diagnostic::error(ErrorCode::EXTRA_AFTER_STMT, title)
            .label(span, label)
            .help(help);
        // «أكبر من ٣»: يبقى بعد الكلمة ما لا يُصلحه الاستبدال.
        Some(if *self.peek_next() == KwFrom {
            d
        } else {
            d.fix(format!("اكتب {right}"), span, right)
        })
    }

    /// «إذا س > ٠ فإن»: كلمة من الكلام العادي في آخر رأس الكتلة.
    fn then_word(&self) -> Option<Diagnostic> {
        let span = self.here();
        let word = self.text(span);
        if !matches!(
            word,
            "فإن" | "فان" | "إذن" | "اذن" | "افعل" | "نفذ" | "then" | "do"
        ) || !matches!(self.peek_next(), Newline | Eof)
        {
            return None;
        }
        Some(
            Diagnostic::error(
                ErrorCode::EXTRA_AFTER_STMT,
                format!("لا حاجة إلى «{word}» هنا"),
            )
            .label(span, "احذف هذه الكلمة")
            .help("نهاية السطر تكفي لبدء الكتلة، وكلمة «انتهى» تغلقها")
            .fix(format!("احذف «{word}»"), span, ""),
        )
    }

    /// جمل الكتلة حتى واحدة من `ends`، أو نهاية الملف. لا يستهلك كلمة النهاية.
    pub fn block(&mut self, ends: &[TokenKind]) -> Block {
        let mut stmts = vec![];
        loop {
            self.skip_newlines();
            if matches!(self.peek(), Eof) || ends.contains(self.peek()) {
                return Block::new(stmts);
            }
            stmts.push(self.stmt_line());
        }
    }

    pub fn close_block(&mut self, open: OpenBlock) {
        if self.at(&KwEnd) {
            if self.toks[self.pos].line_start && self.indent(self.pos) < self.indent(open.token) {
                self.robbed.push(open);
            }
            self.bump();
            return;
        }
        // وصلنا نهاية الملف. إن كانت كتلة داخلية قد أخذت «انتهى» كتلة أخرى فهي السبب الحقيقي.
        let culprit = if self.robbed.is_empty() {
            open
        } else {
            self.robbed.remove(0)
        };
        let base = self.indent(culprit.token);
        let suspect = (culprit.token + 1..self.toks.len()).find(|&i| {
            let t = &self.toks[i];
            t.line_start
                && t.kind != Eof
                && self.indent(i) <= base
                && !matches!(t.kind, KwElse | KwCatch | KwFinally)
        });
        let word = culprit.word;
        let mut d = Diagnostic::error(ErrorCode::UNCLOSED_BLOCK, format!("كتلة «{word}» لم تُغلق"))
            .label(culprit.span, format!("بدأت كتلة «{word}» هنا"));
        let pad = " ".repeat(base);
        d = match suspect {
            Some(i) => {
                let at = self.toks[i].span;
                let line = self.src[..at.start as usize]
                    .rfind('\n')
                    .map_or(0, |i| i + 1);
                d.secondary(at, "ربما كان يجب أن تكون «انتهى» قبل هذا السطر")
                    .help(format!("أضف «انتهى» لإغلاق كتلة «{word}»"))
                    .note(format!("خمّنت المكان لأن الإزاحة رجعت هنا إلى مستوى «{word}»"))
                    .fix(
                        "أضف «انتهى»",
                        Span::new(at.file, line, line),
                        format!("{pad}انتهى\n"),
                    )
            }
            None => {
                let end = self.toks[self.toks.len() - 1].span;
                let nl = if self.src.ends_with('\n') { "" } else { "\n" };
                d.help(format!("أضف «انتهى» في نهاية الكتلة لإغلاق «{word}»"))
                    .fix("أضف «انتهى»", end, format!("{nl}{pad}انتهى\n"))
            }
        };
        // خطأ مستقل عن أي خطأ في آخر سطر، فلا نخفيه.
        self.diags.push(d);
    }
}
