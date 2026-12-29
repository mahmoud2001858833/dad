//! المرور على الجمل والدوال.

use crate::flow::leaves;
use crate::ty::Ty;
use crate::{Checker, Frame, Key};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};

impl Checker<'_> {
    pub(crate) fn block(&mut self, b: &Block) {
        self.scopes.push(Default::default());
        self.hoist(&b.stmts);
        for s in &b.stmts {
            self.stmt(s);
        }
        self.scopes.pop();
    }

    pub(crate) fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl {
                name, ty, value, ..
            } => match ty {
                Some(t) => {
                    let want = self.resolve(t);
                    let got = self.expect(value, &want, &format!("«{}»", self.text(*name)));
                    self.declare(*name, Some(want.clone()));
                    self.learn(name.span, &want, got);
                }
                None => {
                    let got = self.expr(value);
                    self.declare_as(*name, got);
                }
            },
            StmtKind::VarUnpack { pattern, value, .. } => {
                let t = self.expr(value);
                self.unpack(pattern, t);
            }
            StmtKind::AssignMany { targets, value } => {
                let t = self.expr(value);
                let parts = match t {
                    Ty::Tuple(Some(all)) if all.len() == targets.len() => all,
                    t => vec![t.item().unwrap_or(Ty::Any); targets.len()],
                };
                for (target, t) in targets.iter().zip(parts) {
                    self.assign(target, t);
                }
            }
            StmtKind::Assign {
                target,
                op: None,
                value,
            } => {
                let want = self.declared_type(target);
                let place = self.cx.sm.text(target.span);
                let t = match want {
                    Some(want) => self.expect(value, &want, &format!("«{place}»")),
                    None => self.expr(value),
                };
                self.assign(target, t);
            }
            StmtKind::Assign {
                target,
                op: Some(op),
                value,
            } => {
                let (a, b) = (self.expr(target), self.expr(value));
                let t = self.binary(*op, &a, &b, target.span.to(value.span));
                if let Some(want) = self.declared_type(target) {
                    if !self.fits(&t, &want) {
                        let (g, w) = (self.show(&t), self.show(&want));
                        let m = format!("«{g}» ليس «{w}»");
                        let place = format!("«{}» نوعه {w}", self.cx.sm.text(target.span));
                        self.error(ErrorCode::WRONG_TYPE, m, s.span, &place);
                    }
                }
                self.assign(target, t);
            }
            StmtKind::Expr(e) => {
                self.expr(e);
            }
            StmtKind::If {
                branches,
                else_block,
            } => self.branches(branches, else_block.as_ref()),
            StmtKind::While { cond, body } => {
                self.forget(&[body]);
                let t = self.expr(cond);
                self.must_be_bool(&t, cond.span, "طالما");
                let before = self.narrowed.clone();
                self.assume(cond, true);
                self.block(body);
                self.narrowed = before;
                self.forget(&[body]);
            }
            StmtKind::For {
                pattern,
                iter,
                body,
                is_async,
            } => {
                self.scopes.push(Default::default());
                match is_async {
                    true => {
                        self.expr(iter);
                        pattern
                            .names
                            .iter()
                            .for_each(|n| self.declare_as(*n, Ty::Any));
                    }
                    false => self.loop_names(pattern, iter),
                }
                self.forget(&[body]);
                let before = self.narrowed.clone();
                self.block(body);
                self.narrowed = before;
                self.forget(&[body]);
                self.scopes.pop();
            }
            StmtKind::Return(value) => self.give(value.as_ref(), s),
            StmtKind::FuncDecl(f) => {
                for d in &f.decorators {
                    self.expr(d);
                }
                if let Some(name) = f.name {
                    let ty = self.func_type(f, false);
                    self.declare(name, Some(ty));
                }
                self.function(f, None);
            }
            StmtKind::ClassDecl(c) => self.class_body(c),
            StmtKind::Try {
                body,
                handlers,
                finally,
            } => {
                self.block(body);
                self.forget(&[body]);
                let start = self.narrowed.clone();
                for h in handlers {
                    self.narrowed.clone_from(&start);
                    self.expr(&h.error);
                    self.scopes.push(Default::default());
                    if let Some(n) = h.name {
                        self.declare(n, Some(Ty::Any));
                    }
                    self.block(&h.body);
                    self.scopes.pop();
                }
                self.narrowed = start;
                let bodies: Vec<_> = handlers.iter().map(|h| &h.body).collect();
                self.forget(&bodies);
                if let Some(f) = finally {
                    self.block(f);
                }
            }
            StmtKind::With {
                context,
                name,
                body,
                ..
            } => {
                self.expr(context);
                self.scopes.push(Default::default());
                if let Some(n) = name {
                    // «دخول» قد ترجع أي شيء.
                    self.declare(*n, Some(Ty::Any));
                }
                self.block(body);
                self.scopes.pop();
            }
            StmtKind::Match { subject, cases } => {
                self.expr(subject);
                let before = self.narrowed.clone();
                for c in cases {
                    self.narrowed.clone_from(&before);
                    // النمط يفحص النوع بطرق كثيرة، فلا نبني على نوع القيمة داخل الحالة.
                    if let ExprKind::Name(n) = &subject.kind {
                        if let Some(key) = self.var(n.sym).map(|v| v.key) {
                            self.narrowed.insert(key, Ty::Any);
                        }
                    }
                    self.scopes.push(Default::default());
                    for e in c.pattern.exprs() {
                        self.expr(e);
                    }
                    if self.seen.is_some() {
                        self.see_pattern(&c.pattern);
                    }
                    for n in c.pattern.captures() {
                        self.declare(n, Some(Ty::Any));
                    }
                    if let Some(g) = &c.guard {
                        let t = self.expr(g);
                        self.must_be_bool(&t, g.span, "إذا");
                        self.assume(g, true);
                    }
                    self.block(&c.body);
                    self.scopes.pop();
                }
                self.narrowed = before;
                let bodies: Vec<_> = cases.iter().map(|c| &c.body).collect();
                self.forget(&bodies);
            }
            StmtKind::Raise { value, cause } => {
                for e in value.iter().chain(cause) {
                    self.expr(e);
                }
            }
            StmtKind::Import(i) => self.import(i),
            StmtKind::Assert { cond, message } => {
                let t = self.expr(cond);
                self.must_be_bool(&t, cond.span, "أكد");
                message.iter().for_each(|e| {
                    self.expr(e);
                });
                self.assume(cond, true);
            }
            StmtKind::Del(all) => all.iter().for_each(|e| {
                self.expr(e);
            }),
            StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Pass
            | StmtKind::Nonlocal(_)
            | StmtKind::Global(_)
            | StmtKind::Error => {}
        }
    }

    /// بعد إعطاء متغير له تلميح قيمةً: إن كان نوعه اتحاداً فهو الآن الطرف الذي أخذه.
    fn learn(&mut self, key: dad_span::Span, want: &Ty, got: Ty) {
        self.narrowed.remove(&key);
        if matches!(want, Ty::Union(_)) && !got.is_open() && got != *want {
            self.narrowed.insert(key, got);
        }
    }

    fn declared_type(&mut self, target: &Expr) -> Option<Ty> {
        match &target.kind {
            ExprKind::Name(n) => self.var(n.sym)?.declared.clone(),
            ExprKind::Attr { obj, name } => {
                let Ty::Object(id) = self.silently(|c| c.expr(obj)) else {
                    return None;
                };
                match self.member(id, name.sym)? {
                    crate::classes::Member::Value(t) => Some(t),
                    crate::classes::Member::Method(_) => None,
                }
            }
            ExprKind::Index { obj, .. } => match self.silently(|c| c.expr(obj)) {
                // ما استنتجناه يتوسع، ولا نحكم إلا بما كُتب.
                Ty::List(t) | Ty::Dict(_, t) if self.is_declared(obj) => Some(*t),
                _ => None,
            },
            _ => None,
        }
    }

    fn is_declared(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Name(n) => self.var(n.sym).is_some_and(|v| v.declared.is_some()),
            _ => false,
        }
    }

    fn assign(&mut self, target: &Expr, t: Ty) {
        match &target.kind {
            ExprKind::Name(n) => {
                let Some(v) = self.var(n.sym).cloned() else {
                    return;
                };
                match v.declared {
                    Some(want) => self.learn(v.key, &want, t),
                    None => {
                        self.narrowed.remove(&v.key);
                        self.note_var(v.key, t);
                    }
                }
            }
            ExprKind::Attr { obj, name } => {
                let on = self.expr(obj);
                self.see(|s| s.attrs.push((*name, on.clone())));
                match self.is_new_field(&on, name.sym) {
                    true => self.new_field(&on, *name),
                    false => self.set_field(&on, name.sym, t),
                }
            }
            ExprKind::Index { obj, index } => {
                let (on, i) = (self.expr(obj), self.expr(index));
                let adds = match &on {
                    Ty::List(_) => Ty::list(t),
                    Ty::Dict(..) => Ty::Dict(Box::new(i), Box::new(t)),
                    Ty::Str
                    | Ty::Bytes
                    | Ty::Tuple(_)
                    | Ty::Range
                    | Ty::Int
                    | Ty::Float
                    | Ty::Bool => {
                        let m = format!("لا يمكن تغيير عنصر في {}", self.show(&on));
                        self.error(
                            ErrorCode::BAD_OPERANDS,
                            m,
                            target.span,
                            "لا يتغير بعد إنشائه",
                        );
                        return;
                    }
                    _ => return,
                };
                if !self.is_declared(obj) {
                    self.fill(&on, adds, obj, target.span);
                }
            }
            ExprKind::Slice { obj, .. } => {
                self.expr(obj);
            }
            _ => {}
        }
    }

    fn branches(&mut self, branches: &[(Expr, Block)], else_block: Option<&Block>) {
        let mut ends = vec![];
        for (cond, body) in branches {
            let t = self.expr(cond);
            self.must_be_bool(&t, cond.span, "إذا");
            let before = self.narrowed.clone();
            self.assume(cond, true);
            self.block(body);
            let end = std::mem::replace(&mut self.narrowed, before);
            if !leaves(body) {
                ends.push(end);
            }
            // ما بعده يُنفَّذ لأن هذا الشرط لم يتحقق.
            self.assume(cond, false);
        }
        if let Some(b) = else_block {
            self.block(b);
            if !leaves(b) || ends.is_empty() {
                ends.push(self.narrowed.clone());
            }
        } else {
            ends.push(self.narrowed.clone());
        }
        // بعد «إذا» نبقي ما تتفق عليه كل الطرق.
        let mut rest = ends.into_iter();
        let mut out = rest.next().unwrap_or_default();
        for e in rest {
            out.retain(|k, t| e.get(k) == Some(t));
        }
        self.narrowed = out;
    }

    // ───── الدوال ─────

    /// هل نستنتج ناتجها؟ دوال الأصناف قد يعيد تعريفها صنف فرعي في ملف آخر، فلا نحكم على ناتجها.
    pub(crate) fn infers(&self, f: &FuncDecl, method: bool) -> bool {
        f.ret.is_none() && !f.generator && !method
    }

    /// يجمع ما ترجعه الدالة التي نحن فيها. نوعان مختلفان يعنيان «أي»، ولو كانا عدداً وعدماً:
    /// الدالة ترجع أحدهما لسبب يعرفه من يستدعيها ولا نعرفه.
    fn note_return(&mut self, t: Ty) {
        let Some(at) = self.frames.last().and_then(|f| f.infer) else {
            return;
        };
        if self.frozen {
            return;
        }
        let t = match t {
            Ty::Null => Ty::Null,
            t => t.settled(),
        };
        let key = Key::Return(at);
        let joined = match self.found.remove(&key) {
            None | Some(Ty::Unknown) => t,
            Some(old) if old.is_number() && t.is_number() && old != t => Ty::Any,
            Some(old) => old.join(t),
        };
        self.found.insert(key, joined);
    }

    fn give(&mut self, value: Option<&Expr>, s: &Stmt) {
        let frame = self.frames.last();
        let want = frame.and_then(|f| f.ret.clone());
        match (value, want) {
            (Some(e), Some((want, _))) => {
                self.expect(e, &want, "ناتج الدالة");
            }
            (Some(e), None) => {
                let t = self.expr(e);
                self.note_return(t);
            }
            (None, None) => self.note_return(Ty::Null),
            (None, Some((want, _))) if !self.fits(&Ty::Null, &want) => {
                let w = self.show(&want);
                let m = format!("«أرجع» وحدها ترجع عدم، والدالة ترجع «{w}»");
                self.error(ErrorCode::WRONG_TYPE, m, s.span, "تنقصها القيمة");
            }
            _ => {}
        }
    }

    /// `this` نوع المعامل الأول في دالة داخل صنف.
    pub(crate) fn function(&mut self, f: &FuncDecl, this: Option<(usize, Ty)>) {
        for p in &f.params {
            let want = p.ty.as_ref().map_or(Ty::Any, |t| self.resolve(t));
            if let Some(d) = &p.default {
                self.expect(d, &want, &format!("«{}»", self.text(p.name)));
            }
        }
        // أجسام المولدات ترجع شيئاً آخر غير ما تعطيه.
        let ret = f.ret.as_ref().filter(|_| !f.generator);
        let ret = ret.map(|t| (self.silently(|c| c.resolve(t)), t.span));
        if let Some(t) = &f.ret {
            self.resolve(t);
        }
        let frame = Frame {
            name: f.name.map_or("مجهولة", |n| self.text(n)).to_owned(),
            ret: ret.clone(),
            class: this.as_ref().map(|(id, _)| *id),
            infer: self.infers(f, this.is_some()).then_some(f.head),
        };
        self.frames.push(frame);
        self.scopes.push(Default::default());
        let before = self.narrowed.clone();
        for (i, p) in f.params.iter().enumerate() {
            let ty =
                p.ty.as_ref()
                    .map_or(Ty::Any, |t| self.silently(|c| c.resolve(t)));
            let ty = match (i, &this, p.kind) {
                (0, Some((_, this)), _) => this.clone(),
                (_, _, ParamKind::Normal) => ty,
                (_, _, ParamKind::Star) => Ty::Tuple(None),
                (_, _, ParamKind::DoubleStar) => Ty::Dict(Box::new(Ty::Str), Box::new(ty)),
            };
            self.declare(p.name, Some(ty));
        }
        self.block(&f.body);
        self.narrowed = before;
        self.scopes.pop();
        let stub = f.body.stmts.iter().all(|s| s.kind == StmtKind::Pass);
        match (stub, leaves(&f.body)) {
            // دالة لم تُكتب بعد.
            (true, _) => self.note_return(Ty::Any),
            (false, false) => self.note_return(Ty::Null),
            (false, true) => {}
        }
        let frame = self.frames.pop();
        if let (Some(frame), Some((want, at))) = (frame, ret) {
            if !stub && !leaves(&f.body) && !self.fits(&Ty::Null, &want) {
                let w = self.show(&want);
                let m = format!("الدالة «{}» قد تنتهي بلا «أرجع»", frame.name);
                self.emit(
                    Diagnostic::error(ErrorCode::WRONG_TYPE, m)
                        .label(at, format!("وعدت أن ترجع {w}، وعندها ترجع عدم"))
                        .help(format!("أضف «أرجع» في آخرها، أو اكتب النوع: اختياري[{w}]")),
                );
            }
        }
    }

    fn class_body(&mut self, c: &ClassDecl) {
        for e in c.decorators.iter().chain(&c.parent) {
            self.expr(e);
        }
        let id = self.class_id(c);
        let ty = match c.decorators.is_empty() {
            true => Ty::Class(id),
            false => Ty::Any,
        };
        self.declare(c.name, Some(ty));
        self.fill_class(c);
        self.inside += 1;
        for s in &c.body.stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) => {
                    let this = match f.decorators.first().map(|d| &d.kind) {
                        None => Ty::Object(id),
                        Some(ExprKind::Name(n)) if self.plain(n.sym) == "خاصية" => {
                            Ty::Object(id)
                        }
                        _ => Ty::Any,
                    };
                    for d in &f.decorators {
                        // «@الاسم.ضبط» تذكر خاصية من الصنف نفسه، ولا نتابعها.
                        if !matches!(d.kind, ExprKind::Attr { .. }) {
                            self.expr(d);
                        }
                    }
                    self.function(f, Some((id, this)));
                }
                // متغيرات الصنف لا تراها دواله باسمها وحده.
                StmtKind::VarDecl {
                    ty, value, name, ..
                } => {
                    let want = ty.as_ref().map_or(Ty::Any, |t| self.resolve(t));
                    self.expect(value, &want, &format!("«{}»", self.text(*name)));
                }
                StmtKind::ClassDecl(inner) => {
                    self.scopes.push(Default::default());
                    self.class_body(inner);
                    self.scopes.pop();
                }
                _ => {}
            }
        }
        self.inside -= 1;
    }
}
