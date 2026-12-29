//! الجمل. لكل جملة دالة، وكل دالة تستهلك جملتها كاملة عدا نهاية السطر.

use crate::Parser;
use dad_ast::*;
use dad_diagnostics::{synonym, Diagnostic, ErrorCode};
use dad_lexer::{keyword_text, normalize_ident, TokenKind};
use dad_span::Span;
use std::rc::Rc;
use TokenKind::*;

impl Parser<'_> {
    pub fn program(&mut self) -> Program {
        let mut stmts = vec![];
        loop {
            self.skip_newlines();
            match self.peek() {
                Eof => {
                    return Program {
                        stmts,
                        beyond_core: None,
                    }
                }
                KwEnd => {
                    let span = self.here();
                    self.report(
                        Diagnostic::error(ErrorCode::EXTRA_END, "«انتهى» زائدة")
                            .label(span, "لا توجد كتلة مفتوحة لتغلقها")
                            .help("احذفها، أو تأكد أن كل «انتهى» تقابل كتلة واحدة")
                            .note("سلسلة «إذا ... وإلا» كلها تغلقها «انتهى» واحدة")
                            .fix("احذف «انتهى»", span, ""),
                    );
                    let start = self.pos;
                    self.bump();
                    self.sync(start);
                }
                _ => stmts.push(self.stmt_line()),
            }
        }
    }

    /// جملة مع نهاية سطرها، مع ضمان التقدم رمزاً واحداً على الأقل.
    pub fn stmt_line(&mut self) -> Stmt {
        let start = self.pos;
        let fallback = Stmt {
            kind: StmtKind::Error,
            span: self.here(),
        };
        let stmt = self.nested(fallback, Self::stmt);
        if !self.panic && !matches!(self.peek(), Newline | Eof) {
            self.extra_after(start, &stmt);
        }
        if self.panic {
            self.sync(start);
        } else {
            self.eat(&Newline);
        }
        if self.pos == start {
            self.pos += usize::from(self.toks[start].kind != Eof);
        }
        stmt
    }

    /// بقي شيء في السطر بعد جملة مكتملة.
    fn extra_after(&mut self, start: usize, stmt: &Stmt) {
        let here = self.here();
        let first = self.toks[start].span;
        let is_name =
            matches!(&stmt.kind, StmtKind::Expr(e) if matches!(e.kind, ExprKind::Name(_)));
        if let Some(d) = self.foreign_hint(first) {
            return self.fail(d);
        }
        if matches!(self.peek(), RParen | RBracket | RBrace) {
            let shown = self.text(here).to_owned();
            let d = Diagnostic::error(ErrorCode::EXTRA_BRACKET, format!("القوس «{shown}» زائد"))
                .label(here, "لا يوجد قوس مفتوح يقابله")
                .help("احذفه، أو أضف القوس الذي يفتحه")
                .fix("احذف القوس", here, "");
            return self.fail(d);
        }
        if let Some(d) = self.stuck_and() {
            return self.fail(d);
        }
        if let Some(d) = self.odd_comparison().or_else(|| self.after_end()) {
            return self.fail(d);
        }
        let mut d = Diagnostic::error(
            ErrorCode::EXTRA_AFTER_STMT,
            format!("لم أتوقع {} هنا", self.found()),
        )
        .label(here, "الجملة اكتملت قبل هذا");
        if is_name {
            let name = self.text(first).to_owned();
            d = match self.peek() {
                Int(_) | TokenKind::Ident(_)
                    if matches!(normalize_ident(&name).as_ref(), "كرر" | "تكرار") =>
                {
                    let times = self.text(here).to_owned();
                    let d = d.help(format!("لتكرار كتلة عدداً من المرات: لكل _ في مدى({times})"));
                    return self.fail(d);
                }
                StrStart | Int(_) | Float(_) | TokenKind::Ident(_) => {
                    // «اكتب "مرحبا"»: الاسم خطأ أيضاً.
                    let name = synonym(&normalize_ident(&name)).map_or(name, str::to_owned);
                    d.help(format!("لاستدعاء «{name}» ضع القيم بين قوسين: {name}(...)"))
                }
                Colon => d.help(format!(
                    "لتعريف متغير جديد ابدأ بكلمة «متغير»: متغير {name}: ..."
                )),
                _ => d,
            };
        }
        if self.at(&Eq) {
            d = d.help("للمقارنة استخدم ==، والإسناد يكون مرة واحدة في الجملة");
        }
        self.fail(d.help("إن كانت جملة جديدة فانقلها إلى سطر مستقل"));
    }

    /// «انتهى إذا»: من لغات تسمي الكتلة عند إغلاقها.
    fn after_end(&self) -> Option<Diagnostic> {
        let here = self.here();
        let closes = self.pos > 0 && self.toks[self.pos - 1].kind == KwEnd;
        let alone = matches!(self.peek_next(), Newline | Eof);
        (closes && alone).then(|| {
            let word = self.text(here);
            Diagnostic::error(ErrorCode::EXTRA_AFTER_STMT, "«انتهى» تُكتب وحدها")
                .label(here, "احذف هذه الكلمة")
                .help("«انتهى» تغلق آخر كتلة مفتوحة، أياً كان نوعها")
                .fix(format!("احذف «{word}»"), here, "")
        })
    }

    fn stmt(&mut self) -> Stmt {
        let start = self.here();
        let kind = match self.peek() {
            KwVar => self.var_decl(false),
            KwConst => self.var_decl(true),
            KwIf => self.if_stmt(),
            KwWhile => self.while_stmt(),
            KwFor => self.for_stmt(),
            KwFunc if *self.peek_next() != LParen => self.func_decl(),
            KwClass => self.class_decl(),
            KwTry => self.try_stmt(),
            KwReturn => self.return_stmt(),
            KwBreak | KwContinue => self.loop_control(),
            KwPass => {
                self.bump();
                StmtKind::Pass
            }
            KwRaise => self.raise(),
            KwImport => self.import(),
            KwFrom => self.import_names(),
            KwNonlocal => {
                self.bump();
                StmtKind::Nonlocal(self.names())
            }
            KwGlobal => {
                self.bump();
                StmtKind::Global(self.names())
            }
            KwAssert => {
                self.bump();
                let cond = self.condition();
                let message = (!self.panic && self.eat(&Comma)).then(|| self.expr());
                StmtKind::Assert { cond, message }
            }
            KwDel => {
                self.bump();
                let mut list = vec![self.expr()];
                while !self.panic && self.eat(&Comma) {
                    list.push(self.expr());
                }
                StmtKind::Del(list)
            }
            KwWith => self.with_stmt(),
            KwMatch => self.match_stmt(),
            KwAsync => self.async_func(),
            At => self.decorated(),
            _ if self.in_class && self.at_operator_decl() => self.operator_decl(),
            KwElse | KwCatch | KwFinally | KwCase => self.misplaced_branch(),
            _ => self.expr_or_assign(),
        };
        let end = self.previous();
        Stmt {
            kind,
            span: if end.start >= start.start {
                start.to(end)
            } else {
                start
            },
        }
    }

    fn names(&mut self) -> Vec<dad_ast::Ident> {
        let mut names = vec![];
        while let Some(n) = self.ident("اسم متغير") {
            names.push(n);
            if !self.eat(&Comma) {
                break;
            }
        }
        names
    }

    // ───── المتغيرات والإسناد ─────

    fn var_decl(&mut self, is_const: bool) -> StmtKind {
        let word = if is_const { "ثابت" } else { "متغير" };
        self.bump();
        if self.at(&LParen) {
            let start = self.here();
            let pattern = self.pattern();
            return self.unpack(pattern.names, start, true, is_const);
        }
        let Some(name) = self.ident(if is_const {
            "اسم الثابت"
        } else {
            "اسم المتغير"
        }) else {
            return StmtKind::Error;
        };
        if self.at(&Comma) {
            return self.unpack(vec![name], name.span, false, is_const);
        }
        let ty = self.eat(&Colon).then(|| self.type_expr());
        if self.panic {
            return StmtKind::Error;
        }
        if !self.at(&Eq) && self.at_line_break() {
            let shown = self.text(name.span).to_owned();
            let end = self.previous().end_point();
            let mut d = Diagnostic::error(
                ErrorCode::NO_INITIAL_VALUE,
                format!("«{shown}» بلا قيمة ابتدائية"),
            )
            .label(name.span, "ما قيمته؟")
            .help(format!("أعطه قيمة: {word} {shown} = ٠"));
            if !is_const {
                d = d.note("إن لم تعرف القيمة بعد فاستخدم «عدم»").fix(
                    "ابدأ بالقيمة «عدم»",
                    end,
                    " = عدم",
                );
            }
            self.fail(d);
            return StmtKind::Error;
        }
        if matches!(self.peek(), Ident(_)) && !self.at_line_break() && self.stuck_and().is_none() {
            let (first, second) = (self.text(name.span), self.text(self.here()));
            let joined = format!("{first}_{second}");
            let at = name.span.to(self.here());
            let d = Diagnostic::error(ErrorCode::UNEXPECTED, "الاسم كلمة واحدة بلا مسافات")
                .label(at, "هذه أكثر من كلمة")
                .help(format!("صلها بشرطة سفلية: {joined}"))
                .fix(format!("اكتبها «{joined}»"), at, joined);
            self.fail(d);
            return StmtKind::Error;
        }
        if !self.expect(&Eq, "«=»") {
            return StmtKind::Error;
        }
        let value = self.expr();
        StmtKind::VarDecl {
            name,
            ty,
            value,
            is_const,
        }
    }

    pub fn type_expr(&mut self) -> TypeExpr {
        let first = self.one_type();
        if self.panic || !self.at(&Pipe) {
            return first;
        }
        let start = first.span;
        let mut args = vec![first];
        while !self.panic && self.eat(&Pipe) {
            args.push(self.one_type());
        }
        TypeExpr {
            name: None,
            basic: None,
            union: true,
            args,
            span: start.to(self.previous()),
        }
    }

    fn one_type(&mut self) -> TypeExpr {
        let start = self.here();
        let name = if self.eat(&KwNull) {
            None
        } else {
            self.ident("اسم النوع")
        };
        let mut args = vec![];
        if !self.panic && self.at(&LBracket) {
            let open = self.open_bracket();
            while !self.panic && !matches!(self.peek(), RBracket | Eof | Newline) {
                let fallback = TypeExpr {
                    name: None,
                    basic: None,
                    union: false,
                    args: vec![],
                    span: self.here(),
                };
                args.push(self.nested(fallback, Self::type_expr));
                if self.panic || !self.eat(&Comma) {
                    break;
                }
            }
            self.close_bracket(open, &RBracket, "]");
        }
        TypeExpr {
            name,
            basic: None,
            union: false,
            args,
            span: start.to(self.previous()),
        }
    }

    /// متغير أ، ب = ...، أو متغير (أ، ب) = ...
    fn unpack(
        &mut self,
        mut names: Vec<dad_ast::Ident>,
        start: Span,
        closed: bool,
        is_const: bool,
    ) -> StmtKind {
        if !closed {
            while self.eat(&Comma) {
                names.extend(self.ident("اسم المتغير التالي"));
            }
        }
        let span = start.to(self.previous());
        if !self.expect(&Eq, "«=»") {
            return StmtKind::Error;
        }
        let value = self.expr_list();
        StmtKind::VarUnpack {
            pattern: Pattern { names, span },
            value,
            is_const,
        }
    }

    fn raise(&mut self) -> StmtKind {
        let span = self.bump().span;
        if matches!(self.peek(), Newline | Eof) {
            if !self.in_handler {
                self.report(
                    Diagnostic::error(ErrorCode::RAISE_ALONE, "«ارفع» بلا خطأ بعدها")
                        .label(span, "أي خطأ نرفع؟")
                        .help("حدّد الخطأ، مثل: ارفع خطأ_قيمة(\"العمر لا يكون سالباً\")")
                        .note("«ارفع» وحدها تعيد رفع الخطأ الحالي، وتعمل داخل «التقط» فقط"),
                );
            }
            return StmtKind::Raise {
                value: None,
                cause: None,
            };
        }
        let value = self.class_expr();
        let because = !self.panic && self.at_word("بسبب");
        if because {
            self.bump();
        }
        StmtKind::Raise {
            value: Some(value),
            cause: because.then(|| self.expr()),
        }
    }

    /// كلمة لها معنى في هذا المكان وحده، وتصلح اسماً في غيره.
    fn at_word(&self, word: &str) -> bool {
        matches!(self.peek(), TokenKind::Ident(s) if self.names.resolve(*s) == word)
    }

    fn expr_or_assign(&mut self) -> StmtKind {
        let target = self.expr();
        if self.panic {
            return StmtKind::Error;
        }
        let op = match self.peek() {
            Eq => None,
            PlusEq => Some(BinOp::Add),
            MinusEq => Some(BinOp::Sub),
            StarEq => Some(BinOp::Mul),
            SlashEq => Some(BinOp::Div),
            SlashSlashEq => Some(BinOp::FloorDiv),
            PercentEq => Some(BinOp::Rem),
            StarStarEq => Some(BinOp::Pow),
            Comma => return self.assign_many(target),
            _ => return StmtKind::Expr(target),
        };
        if !self.check_target(&target, op.is_none()) {
            return StmtKind::Error;
        }
        self.bump();
        let value = self.expr_list();
        StmtKind::Assign { target, op, value }
    }

    /// أ، ب = ب، أ
    fn assign_many(&mut self, first: Expr) -> StmtKind {
        let mut targets = vec![first];
        while !self.panic && self.eat(&Comma) && !self.at(&Eq) {
            targets.push(self.expr());
        }
        if self.panic || !self.expect(&Eq, "«=» بعد أسماء المتغيرات") {
            return StmtKind::Error;
        }
        for t in &targets {
            if !self.check_target(t, false) {
                return StmtKind::Error;
            }
        }
        let value = self.expr_list();
        StmtKind::AssignMany { targets, value }
    }

    fn check_target(&mut self, target: &Expr, maybe_compare: bool) -> bool {
        let what = match &target.kind {
            ExprKind::Name(_)
            | ExprKind::Attr { .. }
            | ExprKind::Index { .. }
            | ExprKind::Slice { .. } => None,
            ExprKind::Int(_) | ExprKind::Float(_) => Some("عدد"),
            ExprKind::Str(_) => Some("نص"),
            ExprKind::Bool(_) | ExprKind::Null => Some("قيمة ثابتة من قيم اللغة"),
            ExprKind::Call { .. } => Some("نتيجة استدعاء"),
            ExprKind::Compare { .. } => Some("مقارنة"),
            _ => Some("عملية"),
        };
        if let Some(what) = what {
            let mut d =
                Diagnostic::error(ErrorCode::BAD_TARGET, format!("لا يمكن الإسناد إلى {what}"))
                    .label(target.span, "الطرف الأول يجب أن يكون اسم متغير")
                    .help("الاسم أولاً ثم القيمة، مثل: س = ٥");
            if maybe_compare {
                d = d.help("إن كنت تقصد المقارنة، فاستخدم ==");
            }
            self.fail(d);
        }
        what.is_none()
    }

    // ───── الشروط والحلقات ─────

    fn if_stmt(&mut self) -> StmtKind {
        let open = self.open_block("إذا");
        let start = self.pos;
        self.bump();
        let cond = self.condition();
        self.header_end(start, "إذا");
        let mut branches = vec![(cond, self.block(&[KwElse, KwEnd]))];
        let mut else_block: Option<Block> = None;
        let mut else_span: Option<Span> = None;
        while self.at(&KwElse) {
            let start = self.pos;
            let span = self.bump().span;
            if let Some(first) = else_span {
                self.report(
                    Diagnostic::error(ErrorCode::MISPLACED_BRANCH, "فرع بعد «وإلا» الأخيرة")
                        .label(span, "هذا الفرع لن يصل إليه البرنامج")
                        .secondary(first, "«وإلا» الأخيرة هنا")
                        .help("ضع كل فروع «وإلا إذا» قبل «وإلا»، واترك «وإلا» واحدة في الآخر"),
                );
            }
            if self.eat(&KwIf) {
                let cond = self.condition();
                self.header_end(start, "وإلا إذا");
                let body = self.block(&[KwElse, KwEnd]);
                branches.push((cond, body));
            } else {
                else_span = Some(span);
                self.header_end(start, "وإلا");
                else_block = Some(self.block(&[KwElse, KwEnd]));
            }
        }
        self.close_block(open);
        StmtKind::If {
            branches,
            else_block,
        }
    }

    fn loop_body(&mut self) -> Block {
        self.loops += 1;
        let body = self.block(&[KwEnd]);
        self.loops -= 1;
        body
    }

    fn while_stmt(&mut self) -> StmtKind {
        let open = self.open_block("طالما");
        let start = self.pos;
        self.bump();
        let cond = self.condition();
        self.header_end(start, "طالما");
        let body = self.loop_body();
        self.close_block(open);
        StmtKind::While { cond, body }
    }

    fn for_stmt(&mut self) -> StmtKind {
        let open = self.open_block("لكل");
        let start = self.pos;
        self.bump();
        let is_async = self.async_word();
        let pattern = self.pattern();
        if self.at(&KwFrom) {
            let d = Diagnostic::error(
                ErrorCode::UNEXPECTED,
                "الحلقة تمر على عناصر شيء، وبعد متغيرها «في»",
            )
            .label(self.here(), "ضع هنا «في»")
            .help("للأعداد المتتالية استخدم مدى: لكل س في مدى(١، ٦) تمر على ١ إلى ٥")
            .note("النهاية في مدى غير داخلة");
            self.fail(d);
        } else {
            self.expect(&KwIn, "«في» بعد متغير الحلقة");
        }
        let iter = if self.panic {
            Expr {
                kind: ExprKind::Error,
                span: self.here(),
            }
        } else {
            self.expr()
        };
        self.header_end(start, "لكل");
        let body = self.loop_body();
        self.close_block(open);
        StmtKind::For {
            pattern,
            iter,
            body,
            is_async,
        }
    }

    fn loop_control(&mut self) -> StmtKind {
        let tok = self.bump();
        let word = keyword_text(&tok.kind).unwrap_or("");
        if self.loops == 0 {
            self.report(
                Diagnostic::error(
                    ErrorCode::LOOP_CONTROL_OUTSIDE,
                    format!("«{word}» خارج أي حلقة"),
                )
                .label(tok.span, "لا توجد حلقة هنا")
                .help("تُستخدم داخل «طالما» أو «لكل» فقط"),
            );
        }
        if tok.kind == KwBreak {
            StmtKind::Break
        } else {
            StmtKind::Continue
        }
    }

    fn misplaced_branch(&mut self) -> StmtKind {
        let kind = self.peek().clone();
        let word = keyword_text(&kind).unwrap_or("");
        let owner = match kind {
            KwElse => "إذا",
            KwCase => "طابق",
            _ => "حاول",
        };
        let d = Diagnostic::error(
            ErrorCode::MISPLACED_BRANCH,
            format!("«{word}» بلا «{owner}» قبلها"),
        )
        .label(self.here(), format!("لا توجد كتلة «{owner}» مفتوحة هنا"))
        .help(format!(
            "تأكد أن «انتهى» لم تُكتب قبل «{word}»، فهي تغلق كتلة «{owner}» كلها"
        ));
        self.fail(d);
        self.bump();
        StmtKind::Error
    }

    // ───── الدوال والأصناف ─────

    /// `عامل + (ذات، آخر)` داخل صنف.
    fn at_operator_decl(&self) -> bool {
        self.at_word("عامل")
            && !matches!(
                self.peek_next(),
                Eq | Dot | LParen | Comma | Colon | Newline | Eof
            )
    }

    fn operator_decl(&mut self) -> StmtKind {
        let open = self.open_block("عامل");
        let start = self.pos;
        self.bump();
        let op = self.bump();
        let text = match op.kind {
            Plus | Minus | Star | Slash | SlashSlash | Percent | StarStar | EqEq | NotEq | Lt
            | Gt | LtEq | GtEq => self.text(op.span).to_owned(),
            LBracket if self.at(&RBracket) => {
                self.bump();
                if self.eat(&Eq) { "[]=" } else { "[]" }.to_owned()
            }
            _ => {
                let shown = self.text(op.span).to_owned();
                let d = Diagnostic::error(
                    ErrorCode::BAD_OPERATOR,
                    format!("لا يمكن تعريف العامل «{shown}»"),
                )
                .label(op.span, "ليس من العوامل التي يعرّفها الصنف")
                .help("المتاح: + - * / // % ** == != < > <= >= [] []=");
                self.fail(d);
                String::new()
            }
        };
        let span = self.toks[start].span.to(self.previous());
        let mut name = format!("عامل {text}");
        let params = if !self.panic && self.at(&LParen) {
            self.params()
        } else {
            if !self.panic {
                self.unexpected("«(» بعد العامل");
            }
            vec![]
        };
        // عامل - (ذات) بمعامل واحد هو الإشارة السالبة.
        let unary = text == "-" && params.len() == 1;
        if unary {
            name.push_str(" (ذات)");
        }
        let wants = match text.as_str() {
            "[]=" => 3,
            _ if unary => 1,
            _ => 2,
        };
        if !self.panic && params.len() != wants {
            let example = if wants == 3 {
                "(ذات، المفتاح، القيمة)"
            } else {
                "(ذات، آخر)"
            };
            self.report(
                Diagnostic::error(
                    ErrorCode::BAD_OPERATOR,
                    if wants == 3 {
                        "العامل «[]=» له ثلاثة معاملات".to_owned()
                    } else {
                        format!("العامل «{text}» له معاملان")
                    },
                )
                .label(span, "عدد المعاملات غير صحيح")
                .help(format!("اكتبه هكذا: عامل {text} {example}")),
            );
        }
        let sym = self.names.intern(&name);
        self.func_rest(open, start, Some(dad_ast::Ident::new(sym, span)), params)
    }

    /// @مزخرف، واحد أو أكثر، ثم دالة أو صنف.
    fn decorated(&mut self) -> StmtKind {
        let mut decorators = vec![];
        let first = self.pos;
        while self.at(&At) {
            self.bump();
            decorators.push(self.expr());
            if self.panic {
                return StmtKind::Error;
            }
            if !self.at(&Newline) {
                self.unexpected("سطر جديد بعد المزخرف");
                return StmtKind::Error;
            }
            self.skip_newlines();
        }
        let doc = self.docs.get(&first).cloned();
        let names = decorators.iter().map(|d| match &d.kind {
            ExprKind::Name(n) => self.names.resolve(n.sym).to_owned(),
            _ => String::new(),
        });
        self.above = names.collect();
        let made = match self.peek() {
            KwFunc if *self.peek_next() != LParen => self.func_decl(),
            KwAsync => self.async_func(),
            KwClass => self.class_decl(),
            _ => {
                self.unexpected("«دالة» أو «صنف» بعد المزخرف");
                self.above.clear();
                return StmtKind::Error;
            }
        };
        match made {
            StmtKind::FuncDecl(mut f) => {
                if let Some(f) = Rc::get_mut(&mut f) {
                    f.decorators = decorators;
                    f.doc = f.doc.take().or(doc);
                }
                StmtKind::FuncDecl(f)
            }
            StmtKind::ClassDecl(mut c) => {
                c.decorators = decorators;
                c.doc = c.doc.take().or(doc);
                StmtKind::ClassDecl(c)
            }
            other => other,
        }
    }

    /// «غير_متزامن» بعد «لكل» أو «مع».
    fn async_word(&mut self) -> bool {
        let at = self.here();
        let yes = self.eat(&KwAsync);
        if yes {
            self.beyond_core(at, "البرمجة غير المتزامنة");
        }
        yes
    }

    fn async_func(&mut self) -> StmtKind {
        let first = self.pos;
        let at = self.here();
        self.async_word();
        if !self.at(&KwFunc) || *self.peek_next() == LParen {
            self.unexpected("«دالة» بعد «غير_متزامن»");
            return StmtKind::Error;
        }
        let doc = self.docs.get(&first).cloned();
        match self.func_decl() {
            StmtKind::FuncDecl(mut f) => {
                if let Some(f) = Rc::get_mut(&mut f) {
                    f.is_async = true;
                    f.head = at.to(f.head);
                    f.doc = f.doc.take().or(doc);
                }
                StmtKind::FuncDecl(f)
            }
            other => other,
        }
    }

    // ───── المطابقة ─────

    fn match_stmt(&mut self) -> StmtKind {
        self.beyond_core(self.here(), "طابق");
        let open = self.open_block("طابق");
        let start = self.pos;
        self.bump();
        let subject = self.expr_list();
        self.header_end(start, "طابق");
        let before = self.block(&[KwCase, KwEnd]);
        if let Some(s) = before.stmts.first() {
            self.diags.push(
                Diagnostic::error(ErrorCode::UNEXPECTED, "بعد «طابق» تأتي الحالات مباشرة")
                    .label(s.span, "هذه الجملة لا تتبع أي حالة")
                    .help("ابدأ بـ «حالة»، مثل: حالة ١"),
            );
        }
        let mut cases = vec![];
        while self.at(&KwCase) {
            let start = self.pos;
            let at = self.bump().span;
            let pattern = self.case_list();
            self.whole_case(&pattern);
            let guard = (!self.panic && self.eat(&KwIf)).then(|| self.condition());
            let span = at.to(self.previous());
            self.header_end(start, "حالة");
            let body = self.block(&[KwCase, KwEnd]);
            cases.push(Case {
                pattern,
                guard,
                body,
                span,
            });
        }
        if cases.is_empty() && before.stmts.is_empty() && self.at(&KwEnd) {
            self.report(
                Diagnostic::error(ErrorCode::BAD_CASE, "«طابق» بلا أي «حالة»")
                    .label(self.toks[start].span, "ماذا نفعل بهذه القيمة؟")
                    .help("أضف حالة واحدة على الأقل، مثل: حالة ١"),
            );
        }
        self.close_block(open);
        StmtKind::Match { subject, cases }
    }

    /// بعد النمط سطر جديد أو «إذا» فقط، وكل اسم فيه مرة واحدة.
    fn whole_case(&mut self, p: &CasePattern) {
        if self.panic {
            return;
        }
        if !self.at_line_break() && !self.at(&KwIf) {
            let found = self.found();
            let d = Diagnostic::error(ErrorCode::BAD_CASE, format!("انتهى نمط «حالة» قبل {found}"))
                .label(self.here(), "ليس جزءاً من النمط")
                .help("النمط يصف شكل القيمة، فلا حساب فيه. للشروط اكتب: حالة س إذا س > ٥")
                .help("وللبدائل ضع بينها |، مثل: حالة ١ | ٢");
            self.fail(d);
            return;
        }
        let names = p.captures();
        for (i, n) in names.iter().enumerate() {
            if let Some(first) = names[..i].iter().find(|m| m.sym == n.sym) {
                let shown = self.text(n.span).to_owned();
                self.report(
                    Diagnostic::error(
                        ErrorCode::BAD_CASE,
                        format!("الاسم «{shown}» مرتين في نمط واحد"),
                    )
                    .label(n.span, "أي القيمتين يأخذ؟")
                    .secondary(first.span, "التقط قيمة هنا")
                    .help(format!("سمّه اسماً آخر، ثم قارن: إذا {shown} == {shown}_٢")),
                );
            }
        }
    }

    /// حالة أ، ب: صف بلا أقواس.
    fn case_list(&mut self) -> CasePattern {
        let start = self.here();
        let first = self.case_item();
        if self.panic || !(self.at(&Comma) || first.1) {
            return first.0;
        }
        let mut items = vec![first];
        while !self.panic && self.eat(&Comma) && !self.at_line_break() {
            items.push(self.case_item());
        }
        self.sequence(items, start)
    }

    fn sequence(&mut self, items: Vec<(CasePattern, bool)>, start: Span) -> CasePattern {
        let mut stars = items.iter().enumerate().filter(|(_, (_, star))| *star);
        let star = stars.next().map(|(i, _)| i);
        if let Some((_, (p, _))) = stars.next() {
            self.report(
                Diagnostic::error(ErrorCode::BAD_CASE, "أكثر من نجمة في نمط واحد")
                    .label(p.span, "لا نعرف كم عنصراً تأخذ كل نجمة")
                    .help("اترك نجمة واحدة فقط"),
            );
        }
        CasePattern {
            kind: CaseKind::List {
                items: items.into_iter().map(|(p, _)| p).collect(),
                star,
            },
            span: start.to(self.previous()),
        }
    }

    /// نمط، وهل قبله نجمة؟
    fn case_item(&mut self) -> (CasePattern, bool) {
        let start = self.here();
        if !self.eat(&Star) {
            return (self.case_pattern(), false);
        }
        let kind = match self.ident("اسم يأخذ بقية العناصر، أو _") {
            Some(n) => self.capture(n),
            None => CaseKind::Any,
        };
        let span = start.to(self.previous());
        (CasePattern { kind, span }, true)
    }

    fn capture(&self, n: dad_ast::Ident) -> CaseKind {
        match self.names.resolve(n.sym) {
            "_" => CaseKind::Any,
            _ => CaseKind::Capture(n),
        }
    }

    /// نمط أو بدائل تفصلها |
    fn case_pattern(&mut self) -> CasePattern {
        let start = self.here();
        let fallback = CasePattern {
            kind: CaseKind::Any,
            span: start,
        };
        let first = self.nested(fallback.clone(), Self::one_case);
        if self.panic || !self.at(&Pipe) {
            return first;
        }
        let mut all = vec![first];
        while !self.panic && self.eat(&Pipe) {
            all.push(self.nested(fallback.clone(), Self::one_case));
        }
        let span = start.to(self.previous());
        let sorted = |p: &CasePattern| {
            let mut names: Vec<u32> = p.captures().iter().map(|n| n.sym.0).collect();
            names.sort_unstable();
            names
        };
        if let Some(odd) = all.iter().find(|p| sorted(p) != sorted(&all[0])) {
            self.report(
                Diagnostic::error(ErrorCode::BAD_CASE, "البدائل لا تلتقط الأسماء نفسها")
                    .label(odd.span, "أسماؤه تختلف عن البديل الأول")
                    .secondary(all[0].span, "البديل الأول")
                    .help("إن طابق أحدهما بقي اسم في الآخر بلا قيمة. اكتب حالتين منفصلتين"),
            );
        }
        CasePattern {
            kind: CaseKind::Or(all),
            span,
        }
    }

    fn one_case(&mut self) -> CasePattern {
        let start = self.here();
        let fail = CasePattern {
            kind: CaseKind::Any,
            span: start,
        };
        let kind = match self.peek().clone() {
            LBracket | LParen => {
                let list = self.at(&LBracket);
                let (close, text) = if list { (RBracket, "]") } else { (RParen, ")") };
                let open = self.open_bracket();
                let mut items = vec![];
                let mut comma = false;
                while !self.panic && !self.at(&close) && !matches!(self.peek(), Eof | Newline) {
                    items.push(self.case_item());
                    if self.panic || !self.eat(&Comma) {
                        break;
                    }
                    comma = true;
                }
                self.close_bracket(open, &close, text);
                if !list && !comma && items.len() == 1 && !items[0].1 {
                    return items.remove(0).0;
                }
                return self.sequence(items, start);
            }
            LBrace => self.dict_case(),
            TokenKind::Ident(_) => {
                let Some(name) = self.ident("نمط") else {
                    return fail;
                };
                if !matches!(self.peek(), Dot | LParen) {
                    self.capture(name)
                } else {
                    let mut e = Expr {
                        kind: ExprKind::Name(name),
                        span: name.span,
                    };
                    while !self.panic && self.eat(&Dot) {
                        let Some(name) = self.attr_name("اسم الخاصية") else {
                            return fail;
                        };
                        let span = e.span.to(name.span);
                        e = Expr {
                            kind: ExprKind::Attr {
                                obj: Box::new(e),
                                name,
                            },
                            span,
                        };
                    }
                    if self.at(&LParen) {
                        self.class_case(e)
                    } else {
                        CaseKind::Value(e)
                    }
                }
            }
            // خطأ(...) صنف الأخطاء العام.
            KwFalse if *self.peek_next() == LParen => {
                self.bump();
                let mut e = Expr {
                    kind: ExprKind::Bool(false),
                    span: start,
                };
                self.error_class_in(&mut e);
                self.class_case(e)
            }
            Int(_) | Float(_) | Minus | StrStart | KwTrue | KwFalse | KwNull => {
                CaseKind::Value(self.case_value())
            }
            _ => {
                let found = self.found();
                let d = Diagnostic::error(
                    ErrorCode::BAD_CASE,
                    format!("توقعت نمطاً بعد «حالة»، لكن وجدت {found}"),
                )
                .label(start, "ليس نمطاً")
                .help("النمط قيمة ثابتة، أو اسم، أو [قائمة]، أو {قاموس}، أو صنف(...)، أو _")
                .help("للشروط العامة اكتب: حالة س إذا س > ٥");
                self.fail(d);
                return fail;
            }
        };
        CasePattern {
            kind,
            span: start.to(self.previous()),
        }
    }

    /// عدد أو نص أو صح أو خطأ أو عدم.
    fn case_value(&mut self) -> Expr {
        let e = self.signed_atom();
        let fixed = match &e.kind {
            ExprKind::Str(parts) => {
                let text = |p: &dad_ast::StrPart| matches!(p, dad_ast::StrPart::Text(_));
                parts.iter().all(text)
            }
            ExprKind::Unary { expr, .. } => {
                matches!(expr.kind, ExprKind::Int(_) | ExprKind::Float(_))
            }
            _ => true,
        };
        if !fixed && !self.panic {
            self.report(
                Diagnostic::error(ErrorCode::BAD_CASE, "قيمة النمط يجب أن تكون ثابتة")
                    .label(e.span, "تُحسب أثناء التشغيل")
                    .help("التقط القيمة باسم ثم قارنها: حالة س إذا س == ..."),
            );
        }
        e
    }

    fn dict_case(&mut self) -> CaseKind {
        let open = self.open_bracket();
        let (mut pairs, mut rest) = (vec![], None);
        while !self.panic && !matches!(self.peek(), RBrace | Eof | Newline) {
            if self.eat(&StarStar) {
                rest = self.ident("اسم يأخذ بقية القاموس");
                self.eat(&Comma);
                break;
            }
            let key = match self.peek() {
                Int(_) | Float(_) | Minus | StrStart | KwTrue | KwFalse | KwNull => {
                    self.case_value()
                }
                _ => {
                    self.unexpected("مفتاح ثابت مثل \"الاسم\"");
                    break;
                }
            };
            if !self.expect(&Colon, "«:» بين المفتاح ونمط قيمته") {
                break;
            }
            pairs.push((key, self.case_pattern()));
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        self.close_bracket(open, &RBrace, "}");
        CaseKind::Dict { pairs, rest }
    }

    fn class_case(&mut self, class: Expr) -> CaseKind {
        let open = self.open_bracket();
        let (mut positional, mut named) = (vec![], vec![]);
        while !self.panic && !matches!(self.peek(), RParen | Eof | Newline) {
            if matches!(self.peek(), TokenKind::Ident(_)) && *self.peek_next() == Eq {
                if let Some(name) = self.ident("اسم الخاصية") {
                    self.bump();
                    named.push((name, self.case_pattern()));
                }
            } else {
                let p = self.case_pattern();
                if !named.is_empty() {
                    self.report(
                        Diagnostic::error(ErrorCode::BAD_CASE, "نمط بلا اسم بعد نمط مسمى")
                            .label(p.span, "انقله قبل الأنماط المسماة")
                            .help("الترتيب: نقطة(٠، ص = ٥)"),
                    );
                }
                positional.push(p);
            }
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        self.close_bracket(open, &RParen, ")");
        CaseKind::Class {
            class,
            positional,
            named,
        }
    }

    fn func_decl(&mut self) -> StmtKind {
        let open = self.open_block("دالة");
        let start = self.pos;
        self.bump();
        // داخل الصنف تُستدعى الدالة بعد نقطة، فلا التباس مع كلمات اللغة.
        let name = if (self.in_class || self.library) && *self.peek_next() == LParen {
            self.attr_name("اسم الدالة")
        } else {
            self.ident("اسم الدالة")
        };
        let mut params = vec![];
        if !self.panic {
            if self.at(&LParen) {
                params = self.params();
            } else {
                let at = name.as_ref().map_or(self.previous(), |n| n.span);
                self.no_params(at);
            }
        }
        self.func_rest(open, start, name, params)
    }

    /// «دالة رحب» ثم سطر جديد: بلا قوسين.
    fn no_params(&mut self, name: Span) {
        if !self.at_line_break() {
            return self.unexpected("«(» بعد اسم الدالة");
        }
        let shown = self.text(name).to_owned();
        self.report(
            Diagnostic::error(
                ErrorCode::UNEXPECTED,
                format!("ينقص القوسان بعد اسم الدالة «{shown}»"),
            )
            .label(name, "ضع بعده ()")
            .help(format!("القوسان لازمان ولو كانت بلا معاملات: دالة {shown}()"))
            .fix("أضف القوسين", name.end_point(), "()"),
        );
    }

    /// ما بعد المعاملات: النوع والجسم.
    fn func_rest(
        &mut self,
        open: crate::blocks::OpenBlock,
        start: usize,
        name: Option<dad_ast::Ident>,
        params: Vec<Param>,
    ) -> StmtKind {
        let ret = (!self.panic && self.eat(&Arrow)).then(|| self.type_expr());
        let head = self.toks[start].span.to(self.previous());
        if self.in_class && !self.panic {
            if let Some(name) = name {
                self.check_self(name, &params);
            }
        }
        self.above.clear();
        self.header_end(start, "دالة");
        let saved = (self.loops, self.in_function, self.in_class, self.in_handler);
        (self.loops, self.in_function, self.in_class, self.in_handler) = (0, true, false, false);
        let body = self.block(&[KwEnd]);
        (self.loops, self.in_function, self.in_class, self.in_handler) = saved;
        self.close_block(open);
        match name {
            Some(name) => StmtKind::FuncDecl(Rc::new(FuncDecl {
                name: Some(name),
                decorators: vec![],
                is_async: false,
                generator: false,
                in_class: false,
                doc: self.docs.get(&start).cloned(),
                head,
                params,
                ret,
                body,
            })),
            None => StmtKind::Error,
        }
    }

    /// أشهر خطأ في الأصناف: نسيان «ذات».
    fn check_self(&mut self, name: dad_ast::Ident, params: &[Param]) {
        let first = params.first();
        let given = |n: &str| self.above.iter().any(|d| d == n);
        let own = if given("صنفية") {
            "الصنف"
        } else {
            "ذات"
        };
        let ok = given("ثابتة")
            || first.is_some_and(|p| {
                p.kind == ParamKind::Normal
                    && (given("صنفية") || self.names.resolve(p.name.sym) == "ذات")
            });
        if ok {
            return;
        }
        let shown = self.text(name.span).to_owned();
        let rest: Vec<&str> = params.iter().map(|p| self.text(p.name.span)).collect();
        let all = [&[own], rest.as_slice()].concat().join("، ");
        self.report(
            Diagnostic::error(
                ErrorCode::MISSING_SELF,
                format!("«{shown}» داخل الصنف تحتاج «{own}» كمعامل أول"),
            )
            .label(name.span, format!("ينقص «{own}»"))
            .help(format!("اكتبها هكذا: {shown}({all})"))
            .note("«ذات» هي الكائن الذي استُدعيت عليه الدالة. دالة لا تحتاجه اكتب فوقها @ثابتة"),
        );
    }

    pub fn params(&mut self) -> Vec<Param> {
        let open = self.open_bracket();
        let mut params: Vec<Param> = vec![];
        while !self.panic && !matches!(self.peek(), RParen | Eof | Newline) {
            let kind = if self.eat(&Star) {
                ParamKind::Star
            } else if self.eat(&StarStar) {
                ParamKind::DoubleStar
            } else {
                ParamKind::Normal
            };
            let Some(name) = self.ident("اسم المعامل") else {
                break;
            };
            let ty = self.eat(&Colon).then(|| self.type_expr());
            let default =
                (!self.panic && kind == ParamKind::Normal && self.eat(&Eq)).then(|| self.expr());
            self.check_param(&params, name, kind, default.is_some());
            params.push(Param {
                name,
                ty,
                default,
                kind,
            });
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        self.close_bracket(open, &RParen, ")");
        params
    }

    fn check_param(
        &mut self,
        before: &[Param],
        name: dad_ast::Ident,
        kind: ParamKind,
        has_default: bool,
    ) {
        let shown = self.text(name.span).to_owned();
        let bad = |msg: String| Diagnostic::error(ErrorCode::BAD_PARAMS, msg);
        if let Some(p) = before.iter().find(|p| p.name.sym == name.sym) {
            let d = bad(format!("المعامل «{shown}» مكرر"))
                .label(name.span, "ظهر هنا مرة ثانية")
                .secondary(p.name.span, "ظهر أول مرة هنا")
                .help("أعطِ كل معامل اسماً مختلفاً");
            self.report(d);
        } else if before.iter().any(|p| p.kind == ParamKind::DoubleStar)
            || (kind == ParamKind::Star && before.iter().any(|p| p.kind == ParamKind::Star))
        {
            let d = bad(format!("المعامل «{shown}» في غير مكانه"))
                .label(name.span, "انقله إلى مكانه الصحيح")
                .help("الترتيب: المعاملات العادية، ثم معامل * واحد، ثم معامل ** واحد في الآخر");
            self.report(d);
        } else if kind == ParamKind::Normal
            && !has_default
            && before.iter().all(|p| p.kind == ParamKind::Normal)
            && before.iter().any(|p| p.default.is_some())
        {
            let d = bad(format!(
                "المعامل «{shown}» بلا قيمة افتراضية بعد معامل له قيمة"
            ))
            .label(name.span, "انقله قبل المعاملات التي لها قيم افتراضية")
            .help(format!("أو أعطه قيمة افتراضية: {shown} = ..."));
            self.report(d);
        }
    }

    fn return_stmt(&mut self) -> StmtKind {
        let span = self.bump().span;
        if !self.in_function {
            self.report(
                Diagnostic::error(ErrorCode::RETURN_OUTSIDE, "«أرجع» خارج أي دالة")
                    .label(span, "لا توجد دالة هنا")
                    .help("لعرض قيمة على الشاشة استخدم: اطبع(...)"),
            );
        }
        StmtKind::Return((!matches!(self.peek(), Newline | Eof)).then(|| self.expr_list()))
    }

    fn class_decl(&mut self) -> StmtKind {
        let open = self.open_block("صنف");
        let start = self.pos;
        self.bump();
        let name = self.ident("اسم الصنف");
        let parent = (!self.panic && self.eat(&KwInherits)).then(|| self.class_expr());
        self.above.clear();
        self.header_end(start, "صنف");
        let saved = (self.loops, self.in_function, self.in_class, self.in_handler);
        (self.loops, self.in_function, self.in_class, self.in_handler) = (0, false, true, false);
        let body = self.block(&[KwEnd]);
        (self.loops, self.in_function, self.in_class, self.in_handler) = saved;
        for s in &body.stmts {
            if !matches!(
                s.kind,
                StmtKind::FuncDecl(_) | StmtKind::VarDecl { .. } | StmtKind::Pass | StmtKind::Error
            ) {
                self.diags.push(
                    Diagnostic::error(
                        ErrorCode::UNEXPECTED,
                        "داخل الصنف تأتي الدوال والمتغيرات فقط",
                    )
                    .label(s.span, "هذه الجملة لا مكان لها مباشرة داخل الصنف")
                    .help("انقلها إلى داخل دالة، مثل دالة «بناء»"),
                );
            }
        }
        self.close_block(open);
        match name {
            Some(name) => StmtKind::ClassDecl(ClassDecl {
                decorators: vec![],
                name,
                parent,
                doc: self.docs.get(&start).cloned(),
                body,
            }),
            None => StmtKind::Error,
        }
    }

    fn try_stmt(&mut self) -> StmtKind {
        const ENDS: &[TokenKind] = &[KwCatch, KwFinally, KwEnd];
        let open = self.open_block("حاول");
        let at = self.here();
        let mut start = self.pos;
        self.bump();
        self.header_end(start, "حاول");
        let body = self.block(ENDS);
        let mut handlers = vec![];
        let mut finally: Option<Block> = None;
        while matches!(self.peek(), KwCatch | KwFinally) {
            start = self.pos;
            let tok = self.bump();
            if finally.is_some() {
                self.report(
                    Diagnostic::error(ErrorCode::MISPLACED_BRANCH, "فرع بعد «أخيراً»")
                        .label(tok.span, "انقله قبل «أخيراً»")
                        .help("الترتيب: حاول، ثم التقط، ثم أخيراً مرة واحدة"),
                );
            }
            if tok.kind == KwFinally {
                self.header_end(start, "أخيراً");
                finally = Some(self.block(ENDS));
                continue;
            }
            let error = if matches!(self.peek(), Newline | Eof | KwAs | Colon) {
                let end = tok.span.end_point();
                self.report(
                    Diagnostic::error(ErrorCode::CATCH_ALL, "«التقط» بلا نوع الخطأ")
                        .label(tok.span, "أي خطأ نلتقط؟")
                        .help("حدّد النوع، مثل: التقط خطأ_قيمة")
                        .help("لالتقاط كل الأخطاء اكتب: التقط خطأ")
                        .fix("التقط كل الأخطاء", end, " خطأ"),
                );
                Expr {
                    kind: ExprKind::Error,
                    span: tok.span,
                }
            } else {
                self.class_expr()
            };
            let name = if !self.panic && self.eat(&KwAs) {
                self.ident("اسم الخطأ")
            } else {
                None
            };
            let span = tok.span.to(self.previous());
            self.header_end(start, "التقط");
            let outer = std::mem::replace(&mut self.in_handler, true);
            let body = self.block(ENDS);
            self.in_handler = outer;
            handlers.push(CatchClause {
                error,
                name,
                body,
                span,
            });
        }
        if handlers.is_empty() && finally.is_none() && self.at(&KwEnd) {
            self.report(
                Diagnostic::error(ErrorCode::TRY_ALONE, "«حاول» بلا «التقط» ولا «أخيراً»")
                    .label(at, "ماذا نفعل إن حدث خطأ؟")
                    .help("أضف فرع «التقط» للتعامل مع الخطأ، أو «أخيراً» لما يُنفَّذ دائماً"),
            );
        }
        self.close_block(open);
        StmtKind::Try {
            body,
            handlers,
            finally,
        }
    }

    fn with_stmt(&mut self) -> StmtKind {
        let open = self.open_block("مع");
        let start = self.pos;
        self.bump();
        let is_async = self.async_word();
        let context = self.expr();
        let name = if !self.panic && self.eat(&KwAs) {
            self.ident("اسم المورد")
        } else {
            None
        };
        if !self.panic && self.at(&Comma) {
            let d = Diagnostic::error(ErrorCode::UNEXPECTED, "«مع» تأخذ مورداً واحداً")
                .label(self.here(), "لا مكان لمورد ثانٍ هنا")
                .help("ضع «مع» ثانية داخل الأولى، ولكل منهما «انتهى»");
            self.fail(d);
        }
        self.header_end(start, "مع");
        let body = self.block(&[KwEnd]);
        self.close_block(open);
        StmtKind::With {
            context,
            name,
            body,
            is_async,
        }
    }

    // ───── الاستيراد ─────

    fn dotted(&mut self) -> Vec<dad_ast::Ident> {
        let mut path = vec![];
        if self.at(&StrStart) {
            let d = Diagnostic::error(ErrorCode::UNEXPECTED, "اسم الوحدة يُكتب بلا علامتي تنصيص")
                .label(self.here(), "احذف العلامتين")
                .help("مثل: استورد ملفات. ولملف بجانب هذا الملف اكتب اسمه بلا .dad");
            self.fail(d);
            return path;
        }
        while let Some(n) = self.ident("اسم الوحدة") {
            path.push(n);
            if !self.eat(&Dot) {
                break;
            }
        }
        path
    }

    fn alias(&mut self) -> Option<dad_ast::Ident> {
        if !self.panic && self.eat(&KwAs) {
            self.ident("الاسم الجديد")
        } else {
            None
        }
    }

    fn import(&mut self) -> StmtKind {
        self.bump();
        let path = self.dotted();
        let alias = self.alias();
        StmtKind::Import(ImportStmt::Module {
            path,
            alias,
            targets: vec![],
        })
    }

    fn import_names(&mut self) -> StmtKind {
        self.bump();
        let mut level = 0;
        while self.eat(&Dot) {
            level += 1;
        }
        let path = if level > 0 && self.at(&KwImport) {
            vec![]
        } else {
            self.dotted()
        };
        self.expect(&KwImport, "«استورد»");
        if !self.panic && self.at(&Star) {
            let d = Diagnostic::error(ErrorCode::IMPORT_ALL, "«استورد *» غير موجودة في ضاد")
                .label(self.here(), "اكتب الأسماء التي تحتاجها")
                .help("اذكر الأسماء: من رياضيات استورد جذر، ط")
                .help("أو استورد الوحدة كلها واستخدم اسمها: استورد رياضيات، ثم رياضيات.جذر(٩)")
                .note("بهذا يعرف القارئ من أين جاء كل اسم");
            self.fail(d);
        }
        let mut names = vec![];
        loop {
            // «من ملفات استورد احذف باسم امسح»: لا التباس لأن الاسم الجديد هو المستعمل.
            let name = if self.library || *self.peek_next() == KwAs {
                self.attr_name("اسم لاستيراده")
            } else {
                self.ident("اسم لاستيراده")
            };
            let Some(name) = name else { break };

            names.push(ImportName {
                name,
                alias: self.alias(),
                module: None,
            });
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        StmtKind::Import(ImportStmt::Names {
            level,
            path,
            names,
            targets: vec![],
        })
    }
}
