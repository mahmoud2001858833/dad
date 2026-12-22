//! الجمل. لكل جملة دالة، وكل دالة تستهلك جملتها كاملة عدا نهاية السطر.

use crate::Parser;
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{keyword_text, TokenKind};
use dad_span::Span;
use TokenKind::*;

impl Parser<'_> {
    pub fn program(&mut self) -> Program {
        let mut stmts = vec![];
        loop {
            self.skip_newlines();
            match self.peek() {
                Eof => return Program { stmts },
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
        let mut d = Diagnostic::error(
            ErrorCode::EXTRA_AFTER_STMT,
            format!("لم أتوقع {} هنا", self.found()),
        )
        .label(here, "الجملة اكتملت قبل هذا");
        if is_name {
            let name = self.text(first).to_owned();
            d = match self.peek() {
                StrStart | Int(_) | Float(_) | TokenKind::Ident(_) => {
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
            KwRaise => {
                self.bump();
                StmtKind::Raise(self.optional_expr())
            }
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
            KwMatch | KwWith | KwAsync => self.not_yet_block(),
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

    fn optional_expr(&mut self) -> Option<Expr> {
        (!matches!(self.peek(), Newline | Eof)).then(|| self.expr())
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
        let Some(name) = self.ident(if is_const {
            "اسم الثابت"
        } else {
            "اسم المتغير"
        }) else {
            return StmtKind::Error;
        };
        if self.at(&Comma) {
            self.multiple_not_yet();
            return StmtKind::Error;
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
            args,
            span: start.to(self.previous()),
        }
    }

    fn multiple_not_yet(&mut self) {
        let d = Diagnostic::error(
            ErrorCode::SYNTAX_NOT_YET,
            "الإسناد إلى أكثر من متغير غير مدعوم بعد",
        )
        .label(self.here(), "هنا يبدأ المتغير الثاني")
        .help("اكتب كل متغير في سطر مستقل")
        .note("هذه الميزة قادمة مع القوائم والصفوف في المحطة (ب)");
        self.fail(d);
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
            Comma => {
                self.multiple_not_yet();
                return StmtKind::Error;
            }
            _ => return StmtKind::Expr(target),
        };
        let what = match &target.kind {
            ExprKind::Name(_) | ExprKind::Attr { .. } | ExprKind::Index { .. } => None,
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
            if op.is_none() {
                d = d.help("إن كنت تقصد المقارنة، فاستخدم ==");
            }
            self.fail(d);
            return StmtKind::Error;
        }
        self.bump();
        let value = self.expr();
        StmtKind::Assign { target, op, value }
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
        let pattern = self.pattern();
        self.expect(&KwIn, "«في» بعد متغير الحلقة");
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

    fn func_decl(&mut self) -> StmtKind {
        let open = self.open_block("دالة");
        let start = self.pos;
        self.bump();
        let name = self.ident("اسم الدالة");
        let mut params = vec![];
        let mut ret = None;
        if !self.panic {
            if self.at(&LParen) {
                params = self.params();
                if !self.panic && self.eat(&Arrow) {
                    ret = Some(self.type_expr());
                }
            } else {
                self.unexpected("«(» بعد اسم الدالة");
            }
        }
        self.header_end(start, "دالة");
        let (loops, in_function) = (self.loops, self.in_function);
        self.loops = 0;
        self.in_function = true;
        let body = self.block(&[KwEnd]);
        self.loops = loops;
        self.in_function = in_function;
        self.close_block(open);
        match name {
            Some(name) => StmtKind::FuncDecl(FuncDecl {
                name,
                params,
                ret,
                body,
            }),
            None => StmtKind::Error,
        }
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
        StmtKind::Return(self.optional_expr())
    }

    fn class_decl(&mut self) -> StmtKind {
        let open = self.open_block("صنف");
        let start = self.pos;
        self.bump();
        let name = self.ident("اسم الصنف");
        let parent = (!self.panic && self.eat(&KwInherits)).then(|| self.expr());
        self.header_end(start, "صنف");
        let (loops, in_function) = (self.loops, self.in_function);
        self.loops = 0;
        self.in_function = false;
        let body = self.block(&[KwEnd]);
        self.loops = loops;
        self.in_function = in_function;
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
            Some(name) => StmtKind::ClassDecl(ClassDecl { name, parent, body }),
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
            let error = (!matches!(self.peek(), Newline | Eof | KwAs | Colon)).then(|| self.expr());
            let name = if !self.panic && self.eat(&KwAs) {
                self.ident("اسم الخطأ")
            } else {
                None
            };
            let span = tok.span.to(self.previous());
            self.header_end(start, "التقط");
            handlers.push(CatchClause {
                error,
                name,
                body: self.block(ENDS),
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

    // ───── الاستيراد ─────

    fn dotted(&mut self) -> Vec<dad_ast::Ident> {
        let mut path = vec![];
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
        StmtKind::Import(ImportStmt::Module { path, alias })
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
        let mut names = vec![];
        while let Some(n) = self.ident("اسم لاستيراده") {
            names.push((n, self.alias()));
            if self.panic || !self.eat(&Comma) {
                break;
            }
        }
        StmtKind::Import(ImportStmt::Names { level, path, names })
    }

    // ───── ميزات قادمة ─────

    pub fn not_yet_keyword(&mut self) {
        let word = keyword_text(self.peek()).unwrap_or("");
        let d = Diagnostic::error(
            ErrorCode::SYNTAX_NOT_YET,
            format!("«{word}» غير مدعومة بعد"),
        )
        .label(self.here(), "ميزة قادمة")
        .note("الكلمة محجوزة لإصدار قادم، لذلك لا تصلح اسماً لمتغير");
        self.fail(d);
    }

    /// كتلة لا نفهم صياغتها بعد: خطأ واحد، ثم نتخطاها حتى «انتهى» الخاصة بها.
    fn not_yet_block(&mut self) -> StmtKind {
        self.not_yet_keyword();
        self.panic = false;
        let mut depth = 1;
        self.bump();
        while depth > 0 && *self.peek() != Eof {
            let first = self.toks[self.pos].line_start;
            let tok = self.toks[self.pos].kind.clone();
            if first
                && matches!(
                    tok,
                    KwIf | KwWhile | KwFor | KwClass | KwTry | KwMatch | KwWith | KwAsync
                )
                || (first && tok == KwFunc && *self.peek_next() != LParen)
            {
                depth += 1;
            } else if first && tok == KwEnd {
                depth -= 1;
            }
            self.bump();
        }
        StmtKind::Error
    }
}
