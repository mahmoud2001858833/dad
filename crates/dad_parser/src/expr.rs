//! التعابير بخوارزمية Pratt. الأولويات من الأقل إلى الأعلى:
//! الشرطي، أو، و، ليس، المقارنات، + -، * / // %، السالب، **، ثم الاستدعاء والفهرسة والخاصية.

use crate::cursor::only_starts_statement;
use crate::Parser;
use dad_ast::*;
use dad_diagnostics::{foreign_word, Diagnostic, ErrorCode};
use dad_lexer::{keyword_text, normalize_ident, TokenKind};
use dad_span::Span;
use std::rc::Rc;
use TokenKind::*;

const OR: u8 = 2;
const AND: u8 = 3;
const NOT: u8 = 4;
const COMPARE: u8 = 5;
const UNION: u8 = 6;
const INTERSECT: u8 = 7;
const SUM: u8 = 8;
const TERM: u8 = 9;
const NEGATE: u8 = 10;
const POWER: u8 = 11;

fn binary_op(k: &TokenKind) -> Option<(BinOp, u8)> {
    Some(match k {
        Plus => (BinOp::Add, SUM),
        Minus => (BinOp::Sub, SUM),
        Star => (BinOp::Mul, TERM),
        Slash => (BinOp::Div, TERM),
        SlashSlash => (BinOp::FloorDiv, TERM),
        Percent => (BinOp::Rem, TERM),
        StarStar => (BinOp::Pow, POWER),
        Pipe => (BinOp::Union, UNION),
        Amp => (BinOp::Intersect, INTERSECT),
        _ => return None,
    })
}

fn node(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

impl Parser<'_> {
    fn error_expr(&self) -> Expr {
        node(ExprKind::Error, self.here())
    }

    /// تعبير كامل، ومنه الشرطي والدالة المجهولة.
    pub fn expr(&mut self) -> Expr {
        let fallback = self.error_expr();
        self.nested(fallback, |p| {
            if p.at(&KwFunc) {
                return p.lambda();
            }
            if p.at(&KwYield) {
                return p.yield_expr();
            }
            let mut then = p.binary(OR);
            while !p.panic && p.at(&Pour) {
                then = p.pour(then);
            }
            if p.panic || !p.at(&KwIf) || (p.brackets > 0 && p.starts_statement(p.pos)) {
                return then;
            }
            p.bump();
            let cond = p.binary(OR);
            if !p.expect(&KwElse, "«وإلا» لإكمال التعبير الشرطي") {
                return node(ExprKind::Error, then.span.to(cond.span));
            }
            let else_ = p.expr();
            let span = then.span.to(else_.span);
            node(
                ExprKind::IfExpr {
                    cond: Box::new(cond),
                    then: Box::new(then),
                    else_: Box::new(else_),
                },
                span,
            )
        })
    }

    /// `القيمة |> ف(ب)` هي `ف(القيمة، ب)`، و`القيمة |> ف` هي `ف(القيمة)`.
    fn pour(&mut self, value: Expr) -> Expr {
        self.bump();
        let start = self.here();
        let waits = self.at(&KwAwait).then(|| {
            self.beyond_core(start, "البرمجة غير المتزامنة");
            self.bump()
        });
        let step = self.postfix();
        let span = value.span.to(step.span);
        let first = Arg {
            kind: ArgKind::Positional,
            value,
        };
        let step = match step.kind {
            ExprKind::Call { callee, mut args } => {
                args.insert(0, first);
                ExprKind::Call { callee, args }
            }
            ExprKind::Name(_) | ExprKind::Attr { .. } | ExprKind::Index { .. } => ExprKind::Call {
                callee: Box::new(step),
                args: vec![first],
            },
            ExprKind::Lambda(_) => ExprKind::Call {
                callee: Box::new(step),
                args: vec![first],
            },
            _ => {
                if !self.panic {
                    self.report(
                        Diagnostic::error(ErrorCode::EXPECTED_VALUE, "بعد «|>» تأتي دالة")
                            .label(step.span, "هذه ليست دالة ولا استدعاء دالة")
                            .help("القيمة التي قبلها تصير أول ما يُعطى للدالة: النص |> قسم(\"،\") |> طول"),
                    );
                }
                ExprKind::Error
            }
        };
        let step = node(step, span);
        match waits {
            Some(_) => node(ExprKind::Await(Box::new(step)), span),
            None => step,
        }
    }

    /// شرط «إذا» أو «طالما»، مع كشف = بدل ==.
    pub fn condition(&mut self) -> Expr {
        let lhs = self.expr();
        if self.panic || !self.at(&Eq) {
            return lhs;
        }
        let span = self.here();
        if *self.peek_next() == Lt {
            self.bump();
            let span = span.to(self.here());
            self.report(
                Diagnostic::error(ErrorCode::ASSIGN_IN_CONDITION, "«أصغر من أو يساوي» تُكتب <=")
                    .label(span, "علامة = بعد < لا قبلها")
                    .help("رموز المقارنة: == و != و < و > و <= و >=")
                    .fix("اكتب <=", span, "<="),
            );
            self.bump();
            self.expr();
            return lhs;
        }
        self.report(
            Diagnostic::error(
                ErrorCode::ASSIGN_IN_CONDITION,
                "علامة = الواحدة للإسناد، وليست للمقارنة",
            )
            .label(span, "هل تقصد == ؟")
            .help("للمقارنة في الشرط استخدم علامتين: ==")
            .fix("استبدل بـ ==", span, "=="),
        );
        self.bump();
        let rhs = self.expr();
        let span = lhs.span.to(rhs.span);
        node(
            ExprKind::Compare {
                first: Box::new(lhs),
                rest: vec![(CmpOp::Eq, rhs)],
            },
            span,
        )
    }

    fn compare_op(&mut self) -> Option<CmpOp> {
        let op = match self.peek() {
            EqEq => CmpOp::Eq,
            NotEq => CmpOp::NotEq,
            Lt => CmpOp::Lt,
            Gt => CmpOp::Gt,
            LtEq => CmpOp::LtEq,
            GtEq => CmpOp::GtEq,
            KwIn => CmpOp::In,
            KwNot if *self.peek_next() == KwIn => {
                self.bump();
                CmpOp::NotIn
            }
            KwIs => {
                self.bump();
                return Some(if self.eat(&KwNot) {
                    CmpOp::IsNot
                } else {
                    CmpOp::Is
                });
            }
            _ => return None,
        };
        self.bump();
        Some(op)
    }

    /// يحلل تعبيراً كل عوامله بأولوية `min` فما فوق.
    pub fn binary(&mut self, min: u8) -> Expr {
        let mut lhs = self.prefix(min);
        while !self.panic {
            let logic = match self.peek() {
                KwOr if min <= OR => Some((LogicOp::Or, AND)),
                KwAnd if min <= AND => Some((LogicOp::And, NOT)),
                _ => None,
            };
            if let Some((op, next)) = logic {
                self.bump();
                let rhs = self.binary(next);
                let span = lhs.span.to(rhs.span);
                lhs = node(
                    ExprKind::Logical {
                        op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                );
                continue;
            }
            if let Some((op, power)) = binary_op(self.peek()).filter(|(_, p)| *p >= min) {
                self.bump();
                // الأس يميني الترابط، ويقبل سالباً بعده: ٢ ** -١
                let rhs = self.binary(if op == BinOp::Pow { NEGATE } else { power + 1 });
                let span = lhs.span.to(rhs.span);
                lhs = node(
                    ExprKind::Binary {
                        op,
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                );
                continue;
            }
            if min <= UNION && self.at(&Coalesce) {
                self.bump();
                // يميني الترابط، وأقوى من المقارنة: (العمر ؟؟ ٠) > ١٨
                let rhs = self.binary(UNION);
                let span = lhs.span.to(rhs.span);
                lhs = node(
                    ExprKind::Coalesce {
                        lhs: Box::new(lhs),
                        rhs: Box::new(rhs),
                    },
                    span,
                );
                continue;
            }
            if min > COMPARE {
                break;
            }
            let mut rest = vec![];
            while let Some(op) = (!self.panic).then(|| self.compare_op()).flatten() {
                rest.push((op, self.binary(UNION)));
            }
            let Some((_, last)) = rest.last() else { break };
            let span = lhs.span.to(last.span);
            lhs = node(
                ExprKind::Compare {
                    first: Box::new(lhs),
                    rest,
                },
                span,
            );
        }
        lhs
    }

    fn prefix(&mut self, min: u8) -> Expr {
        let (op, power) = match self.peek() {
            Minus => (UnOp::Neg, NEGATE),
            Plus => (UnOp::Pos, NEGATE),
            KwNot if min <= NOT => (UnOp::Not, NOT),
            KwNot => {
                let d = Diagnostic::error(ErrorCode::EXPECTED_VALUE, "«ليس» لا تأتي هنا بلا أقواس")
                    .label(self.here(), "ضع هذا الجزء بين قوسين")
                    .help("مثال: أ == (ليس ب)");
                self.fail(d);
                return self.error_expr();
            }
            KwAwait => return self.await_expr(),
            _ => return self.postfix(),
        };
        let start = self.bump().span;
        let fallback = self.error_expr();
        let e = self.nested(fallback, |p| p.binary(power));
        let span = start.to(e.span);
        node(
            ExprKind::Unary {
                op,
                expr: Box::new(e),
            },
            span,
        )
    }

    fn postfix(&mut self) -> Expr {
        let mut e = self.atom();
        let mut safe = false;
        while !self.panic {
            let start = e.span;
            match self.peek() {
                LParen => {
                    let args = self.args();
                    e = node(
                        ExprKind::Call {
                            callee: Box::new(e),
                            args,
                        },
                        start.to(self.previous()),
                    );
                }
                LBracket => e = self.subscript(e),
                Dot => {
                    self.bump();
                    let Some(name) = self.attr_name("اسم الخاصية") else {
                        break;
                    };
                    e = node(
                        ExprKind::Attr {
                            obj: Box::new(e),
                            name,
                        },
                        start.to(name.span),
                    );
                }
                SafeDot => {
                    let at = self.bump().span;
                    self.beyond_core(at, "الوصول الآمن «؟.»");
                    let Some(name) = self.attr_name("اسم الخاصية") else {
                        break;
                    };
                    safe = true;
                    e = node(
                        ExprKind::SafeAttr {
                            obj: Box::new(e),
                            name,
                        },
                        start.to(name.span),
                    );
                }
                _ => break,
            }
        }
        match safe {
            true => {
                let span = e.span;
                node(ExprKind::Safe(Box::new(e)), span)
            }
            false => e,
        }
    }

    fn subscript(&mut self, obj: Expr) -> Expr {
        let start = obj.span;
        let open = self.open_bracket();
        let bound = |p: &mut Self| {
            (!p.panic && !matches!(p.peek(), Colon | RBracket)).then(|| Box::new(p.expr()))
        };
        let first = bound(self);
        let obj = Box::new(obj);
        let kind = if !self.panic && self.eat(&Colon) {
            let end = bound(self);
            let step = if !self.panic && self.eat(&Colon) {
                bound(self)
            } else {
                None
            };
            ExprKind::Slice {
                obj,
                start: first,
                end,
                step,
            }
        } else {
            match first {
                Some(index) => ExprKind::Index { obj, index },
                None => {
                    self.missing_value();
                    ExprKind::Error
                }
            }
        };
        self.close_bracket(open, &RBracket, "]");
        node(kind, start.to(self.previous()))
    }

    fn args(&mut self) -> Vec<Arg> {
        let open = self.open_bracket();
        let mut args: Vec<Arg> = vec![];
        while !self.panic && !matches!(self.peek(), RParen | Eof | Newline) {
            let kind = match (self.peek(), self.peek_next()) {
                (Star, _) => {
                    self.bump();
                    ArgKind::Star
                }
                (StarStar, _) => {
                    self.bump();
                    ArgKind::DoubleStar
                }
                (TokenKind::Ident(_), Eq) => match self.ident("اسم المعامل") {
                    Some(name) => {
                        self.bump();
                        ArgKind::Named(name)
                    }
                    None => break,
                },
                _ => ArgKind::Positional,
            };
            let value = self.expr();
            if args.is_empty() && kind == ArgKind::Positional && self.at_comprehension() {
                // اجمع(س لكل س في ق): مولّد بلا أقواس إضافية.
                let start = value.span;
                let value = self.comprehension(CompKind::Generator, value, None, start);
                args.push(Arg { kind, value });
                break;
            }
            let after_named = args
                .iter()
                .any(|a| matches!(a.kind, ArgKind::Named(_) | ArgKind::DoubleStar));
            if kind == ArgKind::Positional && after_named {
                self.report(
                    Diagnostic::error(ErrorCode::BAD_PARAMS, "قيمة بلا اسم بعد قيمة مسماة")
                        .label(value.span, "انقلها قبل القيم المسماة")
                        .help("القيم العادية أولاً، ثم المسماة: دالة(١، ٢، اسم = ٣)"),
                );
            }
            args.push(Arg { kind, value });
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        self.close_bracket(open, &RParen, ")");
        args
    }

    /// «س++» و«س--» من لغات أخرى.
    fn step(&self) -> Option<Diagnostic> {
        let [.., name, a, b] = self.toks.get(..self.pos)? else {
            return None;
        };
        let op = match (&a.kind, &b.kind) {
            (Plus, Plus) => '+',
            (Minus, Minus) => '-',
            _ => return None,
        };
        if !self.at_line_break() || a.span.end != b.span.start || !matches!(name.kind, Ident(_)) {
            return None;
        }
        let new = format!("{} {op}= ١", self.text(name.span));
        let d = Diagnostic::error(ErrorCode::EXPECTED_VALUE, "تنقص قيمة هنا");
        Some(
            d.label(a.span.to(b.span), format!("«{op}{op}» غير موجودة في ضاد"))
                .help(format!("اكتب: {new}"))
                .fix(format!("استبدل بـ «{new}»"), name.span.to(b.span), new),
        )
    }

    pub fn missing_value(&mut self) {
        if let Some(d) = self.step() {
            return self.fail(d);
        }
        let prev = self.pos.checked_sub(1).map(|i| self.toks[i].clone());
        let d = Diagnostic::error(ErrorCode::EXPECTED_VALUE, "تنقص قيمة هنا");
        let d = match prev {
            Some(t)
                if self.at_line_break()
                    || matches!(self.peek(), RParen | RBracket | RBrace | InterpEnd | Comma) =>
            {
                d.label(
                    t.span,
                    format!(
                        "بعد «{}» يجب أن تأتي قيمة",
                        keyword_text(&t.kind).unwrap_or(self.text(t.span))
                    ),
                )
            }
            _ => {
                let found = self.found();
                d.label(self.here(), format!("توقعت قيمة، لكن وجدت {found}"))
            }
        };
        self.fail(d.help("القيمة قد تكون عدداً أو نصاً أو اسم متغير أو عملية بينها"));
    }

    fn atom(&mut self) -> Expr {
        let span = self.here();
        let kind = match self.peek().clone() {
            Int(n) => ExprKind::Int(n),
            Float(v) => ExprKind::Float(v),
            KwTrue => ExprKind::Bool(true),
            // «خطأ(...)» نوع الأخطاء العام، لأن استدعاء القيمة المنطقية لا معنى له.
            KwFalse if *self.peek_next() == LParen => ExprKind::Name(self.error_class(span)),
            KwFalse => ExprKind::Bool(false),
            KwNull => ExprKind::Null,
            KwSuper => ExprKind::Super,
            TokenKind::Ident(sym) => ExprKind::Name(dad_ast::Ident::new(sym, span)),
            StrStart => return self.string(),
            LParen => return self.paren(),
            LBracket => return self.list(),
            LBrace => return self.dict(),
            KwFunc => return self.lambda(),
            KwYield | KwAwait => {
                let word = keyword_text(self.peek()).unwrap_or("");
                let d = Diagnostic::error(
                    ErrorCode::EXPECTED_VALUE,
                    format!("«{word}» لا تأتي هنا بلا أقواس"),
                )
                .label(span, "ضعها مع ما بعدها بين قوسين")
                .help(format!("مثال: س + ({word} ...)"));
                self.fail(d);
                return self.error_expr();
            }
            Eq if matches!(
                self.toks[self.pos.saturating_sub(1)].kind,
                NotEq | EqEq | Eq
            ) =>
            {
                let d = Diagnostic::error(ErrorCode::EXPECTED_VALUE, "علامة = زائدة")
                    .label(span, "احذف هذه العلامة")
                    .help("المقارنة بعلامتين فقط: == أو !=")
                    .fix("احذف =", span, "");
                self.fail(d);
                return self.error_expr();
            }
            _ => {
                self.missing_value();
                return self.error_expr();
            }
        };
        self.bump();
        node(kind, span)
    }

    fn string(&mut self) -> Expr {
        let start = self.bump().span;
        let mut parts = vec![];
        while !self.panic {
            match self.peek().clone() {
                StrPart(text) => {
                    self.bump();
                    parts.push(dad_ast::StrPart::Text(text));
                }
                InterpStart => {
                    let open = self.open_bracket();
                    if self.at(&InterpEnd) {
                        let d =
                            Diagnostic::error(ErrorCode::EMPTY_INTERP, "قوسان فارغان داخل النص")
                                .label(open.to(self.here()), "لا توجد قيمة لعرضها")
                                .help("اكتب بينهما اسماً أو عملية، مثل: \"مرحبا يا {الاسم}\"")
                                .help("إن كنت تريد القوسين نفسيهما، فاكتبهما هكذا: {{}}");
                        self.report(d);
                    } else {
                        let e = self.expr();
                        if !self.panic && !self.at(&InterpEnd) {
                            self.unexpected("«}» في نهاية القيمة");
                        }
                        parts.push(dad_ast::StrPart::Expr(e));
                    }
                    self.brackets = self.brackets.saturating_sub(1);
                    if !self.panic {
                        self.bump();
                    }
                }
                StrEnd => {
                    self.bump();
                    break;
                }
                // رمز خطأ لفظي داخل النص، وتشخيصه مسجل.
                _ => self.panic = true,
            }
        }
        node(ExprKind::Str(parts), start.to(self.previous()))
    }

    fn paren(&mut self) -> Expr {
        let open = self.open_bracket();
        if self.at(&RParen) {
            self.close_bracket(open, &RParen, ")");
            return node(ExprKind::Tuple(vec![]), open.to(self.previous()));
        }
        let first = self.expr();
        if !self.panic && self.at_comprehension() {
            let e = self.comprehension(CompKind::Generator, first, None, open);
            self.close_bracket(open, &RParen, ")");
            return Expr {
                span: open.to(self.previous()),
                ..e
            };
        }
        if self.panic || !self.at(&Comma) {
            self.close_bracket(open, &RParen, ")");
            // المدى يشمل القوسين حتى يغطي الخط تحت الخطأ التعبير كله.
            return Expr {
                kind: first.kind,
                span: open.to(self.previous()),
            };
        }
        self.bump();
        let mut items = vec![first];
        items.extend(self.items(&RParen));
        self.close_bracket(open, &RParen, ")");
        node(ExprKind::Tuple(items), open.to(self.previous()))
    }

    fn items(&mut self, close: &TokenKind) -> Vec<Expr> {
        let mut items = vec![];
        while !self.panic && !self.at(close) && !matches!(self.peek(), Eof | Newline) {
            items.push(self.expr());
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        items
    }

    fn list(&mut self) -> Expr {
        let open = self.open_bracket();
        let mut items = self.items(&RBracket);
        let kind = if !self.panic && items.len() == 1 && self.at_comprehension() {
            let first = items.remove(0);
            self.comprehension(CompKind::List, first, None, open).kind
        } else {
            ExprKind::List(items)
        };
        self.close_bracket(open, &RBracket, "]");
        node(kind, open.to(self.previous()))
    }

    fn dict(&mut self) -> Expr {
        let open = self.open_bracket();
        let mut pairs = vec![];
        while !self.panic && !matches!(self.peek(), RBrace | Eof | Newline) {
            let key = self.expr();
            if !self.expect(&Colon, "«:» بين المفتاح والقيمة") {
                break;
            }
            let value = self.expr();
            if pairs.is_empty() && !self.panic && self.at_comprehension() {
                let e = self.comprehension(CompKind::Dict, key, Some(value), open);
                self.close_bracket(open, &RBrace, "}");
                return Expr {
                    span: open.to(self.previous()),
                    ..e
                };
            }
            pairs.push((key, value));
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        self.close_bracket(open, &RBrace, "}");
        node(ExprKind::Dict(pairs), open.to(self.previous()))
    }

    fn comprehension(
        &mut self,
        kind: CompKind,
        element: Expr,
        value: Option<Expr>,
        start: Span,
    ) -> Expr {
        let mut clauses = vec![];
        while !self.panic {
            if self.eat(&KwFor) {
                let pattern = self.pattern();
                self.expect(&KwIn, "«في»");
                if self.panic {
                    break;
                }
                let iter = self.binary(OR);
                clauses.push(CompClause::For { pattern, iter });
            } else if self.eat(&KwIf) {
                clauses.push(CompClause::If(self.binary(OR)));
            } else {
                break;
            }
        }
        let kind = ExprKind::Comp {
            kind,
            element: Box::new(element),
            value: value.map(Box::new),
            clauses,
        };
        node(kind, start.to(self.previous()))
    }

    /// أنتج، أو أنتج قيمة، أو أنتج من مولد. تصلح جملة، أو بعد «=»، أو بين قوسين.
    fn yield_expr(&mut self) -> Expr {
        let start = self.bump().span;
        self.beyond_core(start, "المولدات");
        let from = self.eat(&KwFrom);
        let bare = !from
            && (self.at_line_break() || matches!(self.peek(), RParen | RBracket | RBrace | Comma));
        let value = (!bare).then(|| {
            Box::new(if from || self.brackets > 0 {
                self.expr()
            } else {
                self.expr_list()
            })
        });
        node(ExprKind::Yield { value, from }, start.to(self.previous()))
    }

    /// انتظر عملية: أعلى من كل عوامل الحساب، فـ «انتظر أ + ب» تعني (انتظر أ) + ب.
    fn await_expr(&mut self) -> Expr {
        let start = self.bump().span;
        self.beyond_core(start, "البرمجة غير المتزامنة");
        let fallback = self.error_expr();
        let e = self.nested(fallback, |p| p.prefix(POWER));
        let span = start.to(e.span);
        node(ExprKind::Await(Box::new(e)), span)
    }

    pub fn beyond_core(&mut self, at: Span, what: &'static str) {
        self.beyond.get_or_insert((at, what));
    }

    fn lambda(&mut self) -> Expr {
        let start = self.bump().span;
        if self.panic || !self.at(&LParen) {
            self.unexpected("«(»");
            return self.error_expr();
        }
        let params = self.params();
        let head = start.to(self.previous());
        if !self.expect(&FatArrow, "«=>» قبل نتيجة الدالة المجهولة") {
            return self.error_expr();
        }
        let body = self.expr();
        let span = start.to(body.span);
        let result = Stmt {
            span: body.span,
            kind: StmtKind::Return(Some(body)),
        };
        let f = FuncDecl {
            name: None,
            decorators: vec![],
            is_async: false,
            generator: false,
            in_class: false,
            doc: None,
            head,
            params,
            ret: None,
            body: Block::new(vec![result]),
        };
        node(ExprKind::Lambda(Rc::new(f)), span)
    }

    // ───── الأسماء ─────

    /// اسم جديد. الكلمات المفتاحية لها رسالة خاصة.
    pub fn ident(&mut self, what: &str) -> Option<dad_ast::Ident> {
        if self.panic {
            return None;
        }
        let span = self.here();
        if let TokenKind::Ident(sym) = *self.peek() {
            self.bump();
            return Some(dad_ast::Ident::new(sym, span));
        }
        let Some(word) = keyword_text(self.peek()) else {
            self.unexpected(what);
            return None;
        };
        if self.toks[self.pos].line_start && only_starts_statement(self.peek()) {
            self.unexpected(what);
            return None;
        }
        let written = self.text(span).to_owned();
        let d = Diagnostic::error(
            ErrorCode::KEYWORD_AS_NAME,
            format!("«{word}» كلمة من كلمات اللغة، فلا تصلح اسماً"),
        )
        .label(span, "كلمة محجوزة")
        .help(format!("اختر اسماً آخر، أو أضف وصفاً مثل: {written}_جديد"));
        self.fail(d);
        None
    }

    /// بعد النقطة لا التباس، فتصلح كلمات اللغة أسماء: القائمة.احذف(س)
    pub fn attr_name(&mut self, what: &str) -> Option<dad_ast::Ident> {
        let tok = &self.toks[self.pos];
        let word = keyword_text(&tok.kind).filter(|_| !tok.line_start && !self.panic);
        let Some(word) = word else {
            return self.ident(what);
        };
        let span = self.bump().span;
        let sym = self.names.intern_as(&normalize_ident(word), word);
        Some(dad_ast::Ident::new(sym, span))
    }

    /// «خطأ» في مكان لا يصلح فيه إلا صنف.
    pub fn error_class_in(&mut self, e: &mut Expr) {
        e.kind = ExprKind::Name(self.error_class(e.span));
    }

    /// قيمة بسيطة، وقد تسبقها إشارة.
    pub fn signed_atom(&mut self) -> Expr {
        self.prefix(POWER)
    }

    fn error_class(&mut self, span: Span) -> dad_ast::Ident {
        let sym = self.names.intern_as(&normalize_ident("خطأ"), "خطأ");
        dad_ast::Ident::new(sym, span)
    }

    /// تعبير في مكان يُنتظر فيه نوع، فكلمة «خطأ» فيه اسم النوع لا القيمة المنطقية.
    pub fn class_expr(&mut self) -> Expr {
        let mut e = self.expr();
        let fix = |p: &mut Self, e: &mut Expr| {
            if e.kind == ExprKind::Bool(false) {
                e.kind = ExprKind::Name(p.error_class(e.span));
            }
        };
        fix(self, &mut e);
        if let ExprKind::Tuple(items) = &mut e.kind {
            items.iter_mut().for_each(|i| fix(self, i));
        }
        e
    }

    /// قيمة أو أكثر تفصلها فواصل. الأكثر من واحدة صف: أ، ب = ب، أ
    pub fn expr_list(&mut self) -> Expr {
        let first = self.expr();
        if self.panic || !self.at(&Comma) {
            return first;
        }
        let start = first.span;
        let mut items = vec![first];
        while !self.panic && self.eat(&Comma) && !self.at_line_break() {
            items.push(self.expr());
        }
        node(ExprKind::Tuple(items), start.to(self.previous()))
    }

    pub fn pattern(&mut self) -> Pattern {
        let start = self.here();
        let open = self.at(&LParen).then(|| self.open_bracket());
        let mut names = vec![];
        while let Some(n) = self.ident("اسم متغير الحلقة") {
            names.push(n);
            if !self.eat(&Comma) {
                break;
            }
        }
        if let Some(open) = open {
            self.close_bracket(open, &RParen, ")");
        }
        Pattern {
            names,
            span: start.to(self.previous()),
        }
    }

    /// كلمة من لغة أخرى في مكان لا معنى لها فيه، مثل: if س > ٥
    pub fn foreign_hint(&self, span: Span) -> Option<Diagnostic> {
        let word = self.text(span);
        let arabic = foreign_word(word)?;
        Some(
            Diagnostic::error(
                ErrorCode::EXTRA_AFTER_STMT,
                format!("«{word}» ليست من كلمات ضاد"),
            )
            .label(span, format!("المقابل هنا «{arabic}»"))
            .help(format!(
                "في ضاد نستخدم الكلمات العربية: استبدل «{word}» بـ «{arabic}»"
            ))
            .fix(format!("استبدل بـ «{arabic}»"), span, arabic),
        )
    }
}
