//! الجمل والدوال والاستيراد.

use crate::ty::Ty;
use crate::{always_leaves, literal, Bind, Ex, Failed, Frame, Function, Library, Made, State};
use crate::{Translator, Var};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{Span, Symbol};
use std::collections::HashMap;
use std::rc::Rc;

impl Translator<'_> {
    pub(crate) fn import(&mut self, i: &ImportStmt, span: Span) -> Made<()> {
        let (path, targets) = match i {
            ImportStmt::Module { path, targets, .. } | ImportStmt::Names { path, targets, .. } => {
                (path, targets)
            }
        };
        let ours = targets.last().is_some_and(|id| (self.cx.standard)(*id));
        let library = match path.as_slice() {
            [one] if ours => match self.plain(one.sym) {
                "متحكم" => Some(Library::Board),
                "رياضيات" => Some(Library::Maths),
                _ => None,
            },
            _ => None,
        };
        let Some(library) = library else {
            let name = path.last().map_or("", |n| self.shown(n.sym));
            let help = match (ours, name) {
                (true, "وقت") => "بدلاً منها: متحكم.انتظر_مللي ومتحكم.الزمن",
                (true, "تسلسلي") => {
                    "اللوحة هي الطرف الآخر من السلك: متحكم.اقرأ_أمر تقرأ، واطبع ترسل"
                }
                (true, _) => "المتاح على اللوحة وحدتا «متحكم» و«رياضيات»",
                (false, _) => "انقل ما تحتاجه منها إلى هذا الملف، فبرنامج اللوحة ملف واحد",
            };
            return self.unsupported(span, &format!("الوحدة «{name}»"), help);
        };
        match i {
            ImportStmt::Module { path, alias, .. } => {
                if let Some(name) = alias.as_ref().or(path.last()) {
                    self.bind(name.sym, Bind::Library(library));
                }
            }
            ImportStmt::Names { names, .. } => {
                for n in names {
                    let item = self.plain(n.name.sym).to_owned();
                    self.bind(n.alias.unwrap_or(n.name).sym, Bind::Item(library, item));
                }
            }
        }
        Ok(())
    }

    /// النوع المكتوب، كما تعرفه اللوحة.
    fn written_type(&mut self, t: &TypeExpr) -> Made<Ty> {
        if let Some(basic) = t.basic {
            return match (basic, t.args.as_slice()) {
                (Basic::Int, _) => Ok(Ty::Int),
                (Basic::Float, _) => Ok(Ty::Float),
                (Basic::Bool, _) => Ok(Ty::Bool),
                (Basic::Str, _) => Ok(Ty::Str),
                (Basic::List, [inner]) => {
                    let ty = self.written_type(inner)?;
                    if ty.is_device() || ty == Ty::Void {
                        return self.wrong_type(
                            inner.span,
                            format!("لا تُحفظ «{ty}» في قائمة على اللوحة"),
                            "نوع العناصر".into(),
                            "القائمة لأعداد ونصوص ومنطقي وقوائم منها",
                        );
                    }
                    Ok(Ty::List(Box::new(ty)))
                }
                (Basic::List, _) => self.wrong_type(
                    t.span,
                    "لم تذكر نوع عناصر القائمة".into(),
                    "قائمة من ماذا؟".into(),
                    "اكتب النوع بين معقوفين: قائمة[صحيح]",
                ),
                (Basic::Number, _) => self.wrong_type(
                    t.span,
                    "«عدد» تعني صحيحاً أو عشرياً، واللوحة تحتاج واحداً منهما".into(),
                    "أيهما؟".into(),
                    "اكتب «صحيح» أو «عشري»",
                ),
                _ => self.no_type(t.span),
            };
        }
        if t.union {
            return self.no_type(t.span);
        }
        let Some(name) = t.name else {
            return Ok(Ty::Void);
        };
        let device = match self.find(name.sym) {
            Some(Bind::Item(Library::Board, item)) => Ty::device(item),
            _ => None,
        };
        match device {
            Some(ty) => Ok(ty),
            None => self.no_type(t.span),
        }
    }

    fn no_type<T>(&mut self, span: Span) -> Made<T> {
        self.wrong_type(
            span,
            "هذا النوع ليس على اللوحة".into(),
            "لا نعرف كيف نحفظه".into(),
            "المتاح: صحيح، عشري، منطقي، نص، قائمة[...]، وقطع متحكم",
        )
    }

    pub(crate) fn declare(&mut self, f: &Rc<FuncDecl>) {
        let Some(name) = f.name else { return };
        let (params, gives, state) = match self.signature(f) {
            Ok((params, gives)) => (params, gives, State::Waiting),
            Err(Failed) => (vec![], Ty::Bad, State::Broken),
        };
        let code = self.fresh(self.plain(name.sym));
        self.functions.insert(
            name.sym,
            Function {
                decl: f.clone(),
                code,
                params,
                gives,
                state,
            },
        );
    }

    fn signature(&mut self, f: &FuncDecl) -> Made<(Vec<(Param, Ty)>, Ty)> {
        if let Some(d) = f.decorators.first() {
            return self.unsupported(d.span, "المزخرفات", "احذف ما بعد @ واستدع الدالة مباشرة");
        }
        if f.is_async || f.generator {
            return self.unsupported(
                f.head,
                "الدوال غير المتزامنة والمولدات",
                "افحص الوقت في حلقة واحدة: إذا متحكم.الزمن() >= الموعد",
            );
        }
        let mut params = vec![];
        for p in &f.params {
            let name = self.shown(p.name.sym);
            if p.kind != ParamKind::Normal {
                return self.unsupported(
                    p.name.span,
                    "المعاملات ذات النجمة",
                    "اكتب المعاملات واحداً واحداً، أو خذ قائمة",
                );
            }
            let Some(ty) = &p.ty else {
                return self.wrong_type(
                    p.name.span,
                    format!("لم تذكر نوع «{name}»"),
                    "ما نوعه؟".into(),
                    "على اللوحة يُكتب نوع كل معامل، مثل: دالة تحرّك(الخطوات: صحيح)",
                );
            };
            let ty = self.written_type(ty)?;
            if let Some(d) = &p.default {
                let simple = match &d.kind {
                    ExprKind::Float(_) | ExprKind::Bool(_) => true,
                    ExprKind::Str(parts) => parts.iter().all(|p| matches!(p, StrPart::Text(_))),
                    ExprKind::Unary { expr, .. } => {
                        literal(d).is_some() || matches!(expr.kind, ExprKind::Float(_))
                    }
                    _ => literal(d).is_some(),
                };
                if !simple {
                    return self.unsupported(
                        d.span,
                        "القيمة الأصلية المحسوبة",
                        "اجعلها عدداً أو نصاً أو صح أو خطأ",
                    );
                }
            }
            params.push((p.clone(), ty));
        }
        let gives = match &f.ret {
            Some(t) => self.written_type(t)?,
            None => match returned(&f.body) {
                None => Ty::Void,
                Some(at) => {
                    let made = self.wrong_type(
                        f.head,
                        "لم تذكر نوع ما ترجعه الدالة".into(),
                        "وفيها «أرجع» مع قيمة".into(),
                        "اكتبه بعد السهم، مثل: دالة ضعف(س: صحيح) -> صحيح",
                    );
                    if let Some(d) = self.diags.last_mut() {
                        *d = d.clone().secondary(at, "هنا");
                    }
                    return made;
                }
            },
        };
        if gives.is_device() {
            return self.unsupported(f.head, "دالة ترجع قطعة", "استعمل القطعة باسمها مباشرة");
        }
        Ok((params, gives))
    }

    /// يترجم الدالة إن لم تُترجم بعد. وهذا عند أول استدعاء، فنعرف ما عُرّف قبله من متغيرات.
    pub(crate) fn function(&mut self, name: Symbol, at: Span) -> Made<()> {
        let Some(f) = self.functions.get_mut(&name) else {
            return Err(Failed);
        };
        match f.state {
            State::Done => return Ok(()),
            State::Broken => return Err(Failed),
            State::Busy => {
                return self.unsupported(
                    at,
                    "دالة تستدعي نفسها",
                    "ذاكرة اللوحة صغيرة، فاكتبها بحلقة طالما",
                )
            }
            State::Waiting => f.state = State::Busy,
        }
        let (decl, code, params, gives) = (
            f.decl.clone(),
            f.code.clone(),
            f.params.clone(),
            f.gives.clone(),
        );
        let before = self.diags.len();
        let outer = std::mem::replace(
            &mut self.frame,
            Frame {
                scopes: vec![HashMap::new()],
                indent: 1,
                gives: Some(gives.clone()),
                ..Frame::default()
            },
        );
        let naming = self.naming.take();
        let mut heads = vec![];
        for (p, ty) in &params {
            let code = self.variable(&p.name, ty.clone(), None);
            heads.push(format!("{} {code}", ty.passed()));
        }
        self.stmts(&decl.body.stmts);
        if gives != Ty::Void && !always_leaves(&decl.body) {
            let _ = self.wrong_type::<()>(
                decl.head,
                format!("قد تنتهي الدالة بلا «أرجع»، وقد كُتب أنها ترجع «{gives}»"),
                "ليست كل طرقها تصل إلى «أرجع»".into(),
                "اكتب «أرجع» في آخرها",
            );
        }
        let frame = std::mem::replace(&mut self.frame, outer);
        self.naming = naming;
        let ok = self.diags.len() == before;
        if let Some(f) = self.functions.get_mut(&name) {
            f.state = if ok { State::Done } else { State::Broken };
        }
        if !ok {
            return Err(Failed);
        }
        if !self.bodies.is_empty() {
            self.bodies.push('\n');
        }
        let line = self.line_of(decl.head);
        let head = self.cx.sm.file(decl.head.file).line_text(line).trim();
        self.bodies += &format!(
            "// {line}: {}\nstatic {} {code}({}) {{\n{}}}\n",
            head.trim_end_matches('\\'),
            gives.cpp(),
            heads.join(", "),
            frame.out
        );
        Ok(())
    }

    /// بعد جملة فيها خطأ نكمل، ليرى المستخدم كل الأخطاء مرة واحدة.
    fn stmts(&mut self, all: &[Stmt]) {
        for s in all {
            let _ = self.stmt(s);
        }
    }

    fn block(&mut self, b: &Block) {
        self.frame.scopes.push(HashMap::new());
        self.frame.indent += 1;
        self.stmts(&b.stmts);
        self.frame.indent -= 1;
        self.frame.scopes.pop();
    }

    pub(crate) fn stmt(&mut self, s: &Stmt) -> Made<()> {
        // الدوال تُكتب فوق، وما استُورد حُفظ.
        if self.at_top() && matches!(s.kind, StmtKind::FuncDecl(_) | StmtKind::Import(_)) {
            return Ok(());
        }
        self.comment(s.span);
        let line = self.line_of(s.span);
        match &s.kind {
            StmtKind::VarDecl {
                name,
                ty,
                value,
                is_const,
            } => {
                let made = self.new_variable(name, ty.as_ref(), value, *is_const);
                if made.is_err() {
                    self.broken(name);
                }
                made
            }
            StmtKind::VarUnpack { pattern, value, .. } => {
                let made = self.unpack(pattern, value);
                if made.is_err() {
                    pattern.names.iter().for_each(|n| self.broken(n));
                }
                made
            }
            StmtKind::AssignMany { targets, value } => {
                let values = self.many(value, targets.len(), s.span)?;
                let mut held = vec![];
                for v in values {
                    let x = self.expr(v)?;
                    held.push((self.hold(x), v.span));
                }
                for (t, (x, span)) in targets.iter().zip(held) {
                    self.store(t, x, span)?;
                }
                Ok(())
            }
            StmtKind::Assign { target, op, value } => match op {
                None => {
                    let want = self.wanted(target);
                    let x = self.typed(value, want.as_ref())?;
                    self.store(target, x, value.span)
                }
                Some(op) => self.update(target, *op, value, s.span),
            },
            StmtKind::Expr(e) => {
                let x = self.statement(e)?;
                self.write(&format!("{x};"));
                Ok(())
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (i, (cond, body)) in branches.iter().enumerate() {
                    let c = self.condition(cond);
                    let code = c.as_ref().map_or("false", |x| &x.code).to_owned();
                    let word = if i == 0 { "if" } else { "} else if" };
                    self.write(&format!("{word} ({code}) {{"));
                    self.block(body);
                }
                if let Some(b) = else_block {
                    self.write("} else {");
                    self.block(b);
                }
                self.write("}");
                Ok(())
            }
            StmtKind::While { cond, body } => {
                let c = self.condition(cond);
                let code = c.as_ref().map_or("false", |x| &x.code).to_owned();
                self.write(&format!("while ({code}) {{"));
                self.block(body);
                self.write("}");
                Ok(())
            }
            StmtKind::For {
                pattern,
                iter,
                body,
                is_async,
            } => {
                if *is_async {
                    return self.unsupported(s.span, "«لكل غير_متزامن»", "اكتب «لكل» وحدها");
                }
                self.each(pattern, iter, body)
            }
            StmtKind::Break => {
                self.write("break;");
                Ok(())
            }
            StmtKind::Continue => {
                self.write("continue;");
                Ok(())
            }
            StmtKind::Pass => Ok(()),
            StmtKind::Return(value) => self.leave(value.as_ref(), s.span),
            StmtKind::Raise { value, .. } => self.raise(value.as_ref(), s.span),
            StmtKind::Assert { cond, message } => {
                let c = self.condition(cond)?;
                let why = match message {
                    Some(m) => {
                        let x = self.expr(m)?;
                        self.expect(&x, &Ty::Str, m.span)?;
                        x.code
                    }
                    None => crate::expr::quoted(&format!(
                        "لم يتحقق الشرط: {}",
                        self.cx.sm.text(cond.span)
                    )),
                };
                self.write(&format!("if (!{}) dad::fail({line}, {why});", c.operand()));
                Ok(())
            }
            StmtKind::Match { subject, cases } => self.cases(subject, cases),
            StmtKind::Import(i) => self.import(i, s.span),
            // المحلل الدلالي عرف المتغير المقصود.
            StmtKind::Global(_) => Ok(()),
            StmtKind::FuncDecl(f) => self.unsupported(
                f.head,
                "دالة داخل دالة أو شرط",
                "انقلها إلى المستوى الأعلى من الملف",
            ),
            StmtKind::ClassDecl(c) => self.unsupported(
                c.name.span,
                "الأصناف",
                "احفظ الحال في متغيرات، وغيّرها في دوال بـ «عام»",
            ),
            StmtKind::Try { .. } => self.unsupported(
                self.first_line(s.span),
                "«حاول»",
                "افحص القيمة قبل استعمالها، مثل: إذا الكلمة.هل_عدد()",
            ),
            StmtKind::With { context, .. } => {
                self.unsupported(context.span, "«مع»", "لا ملفات على اللوحة لتُغلق")
            }
            StmtKind::Nonlocal(_) | StmtKind::Del(_) => {
                self.unsupported(s.span, "هذه الجملة", "أعط المتغير قيمة جديدة بدلاً من حذفه")
            }
            StmtKind::Error => Err(Failed),
        }
    }

    /// أول سطر من جملة طويلة.
    fn first_line(&self, span: Span) -> Span {
        let text = self.cx.sm.text(span);
        let size = text.find('\n').unwrap_or(text.len());
        Span::new(span.file, span.start as usize, span.start as usize + size)
    }

    /// استدعاء في سطر وحده. وهنا وحده يجوز ألا تكون له قيمة.
    fn statement(&mut self, e: &Expr) -> Made<String> {
        let x = self.any(e, None)?;
        if x.ty == Ty::Bad {
            return Err(Failed);
        }
        Ok(x.code)
    }

    /// متغير لم نعرف نوعه لخطأ فيه. نحفظ اسمه، فلا نقول عنه إنه غير معرّف.
    fn broken(&mut self, name: &Ident) {
        self.variable(name, Ty::Bad, None);
    }

    fn new_variable(
        &mut self,
        name: &Ident,
        ty: Option<&TypeExpr>,
        value: &Expr,
        is_const: bool,
    ) -> Made<()> {
        let want = ty.map(|t| self.written_type(t)).transpose()?;
        self.naming = Some(self.plain(name.sym).to_owned());
        let x = self.typed(value, want.as_ref());
        self.naming = None;
        let x = x?;
        if let Some(want) = &want {
            self.expect(&x, want, value.span)?;
        }
        if x.ty.is_device() {
            return self.new_device(name, x, value);
        }
        let known = literal(value).filter(|_| is_const && x.ty == Ty::Int);
        self.settle(name, x, known);
        Ok(())
    }

    fn new_device(&mut self, name: &Ident, x: Ex, value: &Expr) -> Made<()> {
        let code = match &value.kind {
            ExprKind::Call { .. } => {
                self.write(&format!("{};", x.code));
                self.device.clone()
            }
            // اسم ثان للقطعة نفسها.
            ExprKind::Name(_) => x.code,
            _ => {
                return self.unsupported(
                    value.span,
                    "اختيار قطعة بشرط",
                    "ضع الشرط حول ما تفعله بها",
                )
            }
        };
        let ty = x.ty;
        self.bind(
            name.sym,
            Bind::Var(Var {
                code,
                ty,
                known: None,
            }),
        );
        Ok(())
    }

    /// يعرّف متغيراً ويعطيه قيمته. ما في المستوى الأعلى تراه الدوال، فمكانه أعلى الملف.
    fn settle(&mut self, name: &Ident, x: Ex, known: Option<i64>) {
        let top = self.at_top();
        let ty = x.ty.cpp();
        let code = self.variable(name, x.ty, known);
        if top {
            self.statics += &format!("static {ty} {code};\n");
            self.write(&format!("{code} = {};", x.code));
        } else {
            self.write(&format!("{ty} {code} = {};", x.code));
        }
    }

    /// القيم التي توزَّع على أسماء: أ، ب = ١، ٢
    fn many<'e>(&mut self, value: &'e Expr, count: usize, span: Span) -> Made<&'e [Expr]> {
        match &value.kind {
            ExprKind::Tuple(all) | ExprKind::List(all) if all.len() == count => Ok(all),
            _ => self.unsupported(
                span,
                "توزيع قيمة واحدة على عدة أسماء",
                "اكتب قيمة لكل اسم: أ، ب = ١، ٢. أو خذ العناصر بأرقامها: ق[٠]",
            ),
        }
    }

    fn unpack(&mut self, pattern: &Pattern, value: &Expr) -> Made<()> {
        let values = self.many(value, pattern.names.len(), pattern.span)?;
        let mut held = vec![];
        for v in values {
            let x = self.expr(v)?;
            if x.ty.is_device() {
                return self.unsupported(v.span, "توزيع القطع", "عرّف كل قطعة في سطر");
            }
            held.push(self.hold(x));
        }
        for (n, x) in pattern.names.iter().zip(held) {
            self.settle(n, x, None);
        }
        Ok(())
    }

    /// يحسب القيمة الآن في متغير مؤقت.
    fn hold(&mut self, x: Ex) -> Ex {
        self.count += 1;
        let code = format!("t{}", self.count);
        self.write(&format!("const {} {code} = {};", x.ty.passed(), x.code));
        Ex::atom(code, x.ty, true)
    }

    /// نوع ما يُسند إليه، إن كان اسماً أو عنصراً من قائمة باسمها.
    fn wanted(&self, target: &Expr) -> Option<Ty> {
        match &target.kind {
            ExprKind::Name(n) => match self.find(n.sym) {
                Some(Bind::Var(v)) => Some(v.ty.clone()),
                _ => None,
            },
            ExprKind::Index { obj, .. } => match self.wanted(obj) {
                Some(Ty::List(t)) => Some(*t),
                _ => None,
            },
            _ => None,
        }
    }

    fn target_variable(&mut self, target: &Expr) -> Made<Ex> {
        let x = self.expr(target)?;
        if x.ty.is_device() {
            return self.unsupported(
                target.span,
                "تبديل القطعة",
                "القطعة تُعرَّف مرة واحدة، وتبقى موصولة برجلها",
            );
        }
        Ok(x)
    }

    /// القائمة ومكان العنصر، محسوبين.
    fn spot(&mut self, obj: &Expr, index: &Expr) -> Made<(Ex, Ex, Ty)> {
        let list = self.expr(obj)?;
        let Ty::List(inner) = list.ty.clone() else {
            return self.wrong_type(
                obj.span,
                "لا يُغيَّر إلا عنصر من قائمة".into(),
                format!("هذه من نوع «{}»", list.ty),
                "النص لا يتغير، فاصنع نصاً جديداً",
            );
        };
        let list = self.hold(list);
        let at = self.expr(index)?;
        self.expect(&at, &Ty::Int, index.span)?;
        let at = self.hold(at);
        Ok((list, at, *inner))
    }

    fn store(&mut self, target: &Expr, x: Ex, span: Span) -> Made<()> {
        let line = self.line_of(target.span);
        match &target.kind {
            ExprKind::Name(_) => {
                let v = self.target_variable(target)?;
                self.expect(&x, &v.ty, span)?;
                self.write(&format!("{} = {};", v.code, x.code));
                Ok(())
            }
            ExprKind::Index { obj, index } => {
                // القيمة أولاً، ثم القائمة، ثم المكان.
                self.write("{");
                self.frame.indent += 1;
                let made = self.hold_and_put(obj, index, x, span, line);
                self.frame.indent -= 1;
                self.write("}");
                made
            }
            _ => self.no_target(target),
        }
    }

    fn hold_and_put(
        &mut self,
        obj: &Expr,
        index: &Expr,
        x: Ex,
        span: Span,
        line: usize,
    ) -> Made<()> {
        let x = self.hold(x);
        let (list, at, inner) = self.spot(obj, index)?;
        self.expect(&x, &inner, span)?;
        self.write(&format!(
            "dad::put({}, {}, {}, {line});",
            list.code, at.code, x.code
        ));
        Ok(())
    }

    fn no_target<T>(&mut self, target: &Expr) -> Made<T> {
        self.unsupported(
            target.span,
            "الإسناد إلى هذا",
            "يُسند على اللوحة إلى متغير، أو إلى عنصر من قائمة",
        )
    }

    /// س += ١
    fn update(&mut self, target: &Expr, op: BinOp, value: &Expr, span: Span) -> Made<()> {
        let line = self.line_of(span);
        match &target.kind {
            ExprKind::Name(_) => {
                let v = self.target_variable(target)?;
                let x = self.typed(value, Some(&v.ty))?;
                if matches!(v.ty, Ty::List(_)) {
                    // القائمة تتغير في مكانها، فيراها كل من يحملها.
                    if op != BinOp::Add {
                        return self.no_target(target);
                    }
                    self.expect(&x, &v.ty, value.span)?;
                    self.write(&format!("dad::extend({}, {}, {line});", v.code, x.code));
                    return Ok(());
                }
                let made = self.binary(op, vec![v.clone(), x], value, span)?;
                self.expect(&made, &v.ty, span)?;
                self.write(&format!("{} = {};", v.code, made.code));
                Ok(())
            }
            ExprKind::Index { obj, index } => {
                self.write("{");
                self.frame.indent += 1;
                let made = self.update_item(obj, index, op, value, span);
                self.frame.indent -= 1;
                self.write("}");
                made
            }
            _ => self.no_target(target),
        }
    }

    fn update_item(
        &mut self,
        obj: &Expr,
        index: &Expr,
        op: BinOp,
        value: &Expr,
        span: Span,
    ) -> Made<()> {
        let line = self.line_of(span);
        let (list, at, inner) = self.spot(obj, index)?;
        if matches!(inner, Ty::List(_)) {
            return self.no_target(obj);
        }
        let old = Ex::atom(
            format!("dad::at({}, {}, {line})", list.code, at.code),
            inner.clone(),
            false,
        );
        let old = self.hold(old);
        let x = self.expr(value)?;
        let made = self.binary(op, vec![old, x], value, span)?;
        self.expect(&made, &inner, span)?;
        self.write(&format!(
            "dad::put({}, {}, {}, {line});",
            list.code, at.code, made.code
        ));
        Ok(())
    }

    fn each(&mut self, pattern: &Pattern, iter: &Expr, body: &Block) -> Made<()> {
        let made = self.walker(pattern, iter);
        let (name, head, ty) = match made {
            Ok(m) => m,
            Err(Failed) => {
                // نترجم الجسم مع ذلك، ليظهر ما فيه من أخطاء.
                self.frame.scopes.push(HashMap::new());
                pattern.names.iter().for_each(|n| self.broken(n));
                self.stmts(&body.stmts);
                self.frame.scopes.pop();
                return Err(Failed);
            }
        };
        self.count += 1;
        let it = format!("it{}", self.count);
        self.write("{");
        self.frame.indent += 1;
        self.write(&head.replace("$it", &it));
        self.frame.scopes.push(HashMap::new());
        let code = self.variable(&name, ty.clone(), None);
        self.write(&format!("for ({} {code}; {it}.next({code});) {{", ty.cpp()));
        self.frame.indent += 1;
        self.stmts(&body.stmts);
        self.frame.indent -= 1;
        self.frame.scopes.pop();
        self.write("}");
        self.frame.indent -= 1;
        self.write("}");
        Ok(())
    }

    /// متغير الحلقة، وتعريف ما يمر على العناصر، ونوعها.
    fn walker(&mut self, pattern: &Pattern, iter: &Expr) -> Made<(Ident, String, Ty)> {
        let [name] = pattern.names.as_slice() else {
            return self.unsupported(
                pattern.span,
                "حلقة بأكثر من متغير",
                "مرّ على الأرقام: لكل م في مدى(طول(ق))، ثم خذ ق[م]",
            );
        };
        if let ExprKind::Call { callee, args } = &iter.kind {
            if let ExprKind::Name(f) = &callee.kind {
                if matches!(f.res, Res::Builtin(_)) && self.plain(f.sym) == "مدي" {
                    let x = self.range(args, iter.span)?;
                    return Ok((*name, format!("dad::Range $it = {x};"), Ty::Int));
                }
            }
        }
        let x = self.expr(iter)?;
        let ty = self.element(&x, iter.span)?;
        let head = match x.ty {
            Ty::Str => format!("dad::Letters $it{{{}}};", x.code),
            _ => format!("dad::Walk<{} > $it{{{}}};", ty.cpp(), x.code),
        };
        Ok((*name, head, ty))
    }

    fn range(&mut self, args: &[Arg], span: Span) -> Made<String> {
        let mut all = vec![];
        for a in args {
            if a.kind != ArgKind::Positional {
                return self.unsupported(a.value.span, "«مدى» بمعاملات مسماة", "اكتبها بترتيبها");
            }
            let x = self.expr(&a.value)?;
            self.expect(&x, &Ty::Int, a.value.span)?;
            all.push(x);
        }
        let one = || Ex::atom("1LL", Ty::Int, true);
        match all.len() {
            1 => {
                all.insert(0, Ex::atom("0LL", Ty::Int, true));
                all.push(one());
            }
            2 => all.push(one()),
            3 => {}
            _ => {
                return self.wrong_type(
                    span,
                    "«مدى» تأخذ من عدد واحد إلى ثلاثة".into(),
                    "عدد المعاملات لا يناسب".into(),
                    "مثل: مدى(١٠)، أو مدى(١، ١٠)، أو مدى(١، ١٠، ٢)",
                )
            }
        }
        let line = self.line_of(span);
        let x = self.ordered(all, Ty::Int, |x| {
            format!("dad::Range({}, {}, {}, {line})", x[0], x[1], x[2])
        });
        Ok(x.code)
    }

    fn leave(&mut self, value: Option<&Expr>, span: Span) -> Made<()> {
        let gives = self.frame.gives.clone().unwrap_or(Ty::Void);
        match value {
            None
            | Some(Expr {
                kind: ExprKind::Null,
                ..
            }) => {
                if gives != Ty::Void {
                    return self.wrong_type(
                        span,
                        format!("كُتب أن الدالة ترجع «{gives}»"),
                        "وهنا ترجع بلا قيمة".into(),
                        "اكتب قيمة بعد «أرجع»",
                    );
                }
                self.write("return;");
            }
            Some(e) => {
                if gives == Ty::Void {
                    return self.wrong_type(
                        e.span,
                        "كُتب أن الدالة لا ترجع شيئاً".into(),
                        "وهنا ترجع قيمة".into(),
                        "اكتب نوعها بعد السهم في رأس الدالة، مثل: -> صحيح",
                    );
                }
                let x = self.typed(e, Some(&gives))?;
                self.expect(&x, &gives, e.span)?;
                self.write(&format!("return {};", x.code));
            }
        }
        Ok(())
    }

    /// ارفع خطأ_قيمة("...") توقف البرنامج، فلا «حاول» على اللوحة تلتقطها.
    fn raise(&mut self, value: Option<&Expr>, span: Span) -> Made<()> {
        if let Some(ExprKind::Call { callee, args }) = value.map(|v| &v.kind) {
            if let (ExprKind::Name(n), [a]) = (&callee.kind, args.as_slice()) {
                let ours = matches!(n.res, Res::Builtin(_));
                if ours && self.plain(n.sym).starts_with("خطا") && a.kind == ArgKind::Positional
                {
                    let x = self.expr(&a.value)?;
                    self.expect(&x, &Ty::Str, a.value.span)?;
                    let line = self.line_of(span);
                    self.write(&format!("dad::fail({line}, {});", x.code));
                    return Ok(());
                }
            }
        }
        self.unsupported(
            span,
            "«ارفع» بغير خطأ مدمج ونص",
            "اكتبها هكذا: ارفع خطأ(\"سبب التوقف\")",
        )
    }

    /// طابق ... حالة: سلسلة شروط، بلا نمط يلتقط اسماً.
    fn cases(&mut self, subject: &Expr, cases: &[Case]) -> Made<()> {
        let x = self.expr(subject)?;
        self.write("{");
        self.frame.indent += 1;
        let x = self.hold(x);
        for (i, c) in cases.iter().enumerate() {
            let test = self.fits(&c.pattern, &x);
            let guard = c.guard.as_ref().map(|g| self.condition(g)).transpose();
            let code = match (test, guard) {
                (Ok(t), Ok(Some(g))) => format!("{t} && {}", g.operand()),
                (Ok(t), _) => t,
                _ => "false".into(),
            };
            let word = if i == 0 { "if" } else { "} else if" };
            self.write(&format!("{word} ({code}) {{"));
            self.block(&c.body);
        }
        self.write("}");
        self.frame.indent -= 1;
        self.write("}");
        Ok(())
    }

    fn fits(&mut self, p: &CasePattern, x: &Ex) -> Made<String> {
        match &p.kind {
            CaseKind::Any => Ok("true".into()),
            CaseKind::Value(e) => {
                let v = self.typed(e, Some(&x.ty))?;
                self.expect(&v, &x.ty, e.span)?;
                Ok(format!("dad::same({}, {})", x.code, v.code))
            }
            CaseKind::Or(all) => {
                let mut out = vec![];
                for p in all {
                    out.push(self.fits(p, x)?);
                }
                Ok(format!("({})", out.join(" || ")))
            }
            _ => self.unsupported(
                p.span,
                "حالة تلتقط اسماً أو تفكك قيمة",
                "اكتب في الحالة قيمة، مثل: حالة \"بيت\"، أو حالة _ لما بقي",
            ),
        }
    }

    /// كل ما لا نقبله ينتهي هنا برسالة واحدة الشكل.
    pub(crate) fn unsupported<T>(&mut self, span: Span, what: &str, help: &str) -> Made<T> {
        self.fail(
            Diagnostic::error(
                ErrorCode::BOARD_UNSUPPORTED,
                format!("ليس على اللوحة: {what}"),
            )
            .label(span, "يعمل هذا في dad run وحده")
            .help(help),
        )
    }
}

/// أول «أرجع» معها قيمة.
fn returned(b: &Block) -> Option<Span> {
    b.stmts.iter().find_map(|s| match &s.kind {
        StmtKind::Return(Some(e)) if e.kind != ExprKind::Null => Some(s.span),
        StmtKind::If {
            branches,
            else_block,
        } => branches
            .iter()
            .find_map(|(_, b)| returned(b))
            .or_else(|| else_block.as_ref().and_then(returned)),
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => returned(body),
        StmtKind::Match { cases, .. } => cases.iter().find_map(|c| returned(&c.body)),
        _ => None,
    })
}
