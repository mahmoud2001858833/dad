//! تنفيذ الجمل.

use crate::ops::error;
use crate::raise::{Raise, What};
use crate::value::{Args, Class, FuncKind, Function, Instance, Scope, Value};
use crate::{Eval, Interp, State};
use dad_ast::*;
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span};
use std::rc::Rc;

/// كيف انتهت الجملة.
pub enum ControlFlow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

impl Interp {
    pub fn exec_all(&mut self, stmts: &[Stmt]) -> Eval<ControlFlow> {
        for s in stmts {
            match self.exec(s)? {
                ControlFlow::Normal => {}
                flow => return Ok(flow),
            }
        }
        Ok(ControlFlow::Normal)
    }

    /// الكتلة تنشئ نطاقاً إن عرّفت أسماء. `fill` يضع القيم الجاهزة مثل متغير الحلقة.
    fn block_with(
        &mut self,
        b: &Block,
        fill: impl FnOnce(&mut Self) -> Eval<()>,
    ) -> Eval<ControlFlow> {
        if b.slots == 0 {
            fill(self)?;
            return self.exec_all(&b.stmts);
        }
        let outer = self.frame.scope.clone();
        self.frame.scope = Some(Scope::new(b.slots as usize, outer.clone()));
        let r = fill(self).and_then(|()| self.exec_all(&b.stmts));
        self.frame.scope = outer;
        r
    }

    fn block(&mut self, b: &Block) -> Eval<ControlFlow> {
        self.block_with(b, |_| Ok(()))
    }

    // ───── الأسماء ─────

    pub fn load(&self, name: &Ident) -> Value {
        match name.res {
            Res::Local { depth, slot } => {
                let mut scope = self.frame.scope.as_ref();
                for _ in 0..depth {
                    scope = scope.and_then(|s| s.parent.as_ref());
                }
                scope
                    .and_then(|s| s.slots.borrow().get(slot as usize).cloned())
                    .unwrap_or(Value::Unset)
            }
            Res::Global(slot) => self.modules[self.frame.module.0 as usize]
                .globals
                .get(slot as usize)
                .cloned()
                .unwrap_or(Value::Unset),
            Res::Builtin(i) => self
                .builtins
                .get(i as usize)
                .cloned()
                .unwrap_or(Value::Unset),
            Res::IsMain => Value::Bool(self.frame.module == self.main),
            Res::Unresolved => Value::Unset,
        }
    }

    pub fn store(&mut self, name: &Ident, value: Value) {
        match name.res {
            Res::Local { depth, slot } => {
                let mut scope = self.frame.scope.as_ref();
                for _ in 0..depth {
                    scope = scope.and_then(|s| s.parent.as_ref());
                }
                // القيمة القديمة تُحذف بعد تحرير الاستعارة.
                let _old = scope.and_then(|s| {
                    let mut slots = s.slots.borrow_mut();
                    slots
                        .get_mut(slot as usize)
                        .map(|v| std::mem::replace(v, value))
                });
            }
            Res::Global(slot) => {
                let globals = &mut self.modules[self.frame.module.0 as usize].globals;
                if let Some(v) = globals.get_mut(slot as usize) {
                    *v = value;
                }
            }
            Res::Builtin(_) | Res::IsMain | Res::Unresolved => {}
        }
    }

    pub fn read(&self, name: &Ident) -> Eval<Value> {
        match self.load(name) {
            Value::Unset => {
                let shown = self.sm.text(name.span);
                Err(
                    error(ErrorCode::UNDEFINED, format!("«{shown}» ليست له قيمة بعد"))
                        .label(name.span, "السطر الذي يعرّفه لم يُنفَّذ، أو حُذف الاسم")
                        .help("انقل التعريف إلى ما قبل هذا الاستعمال")
                        .into(),
                )
            }
            v => Ok(v),
        }
    }

    // ───── الوحدات ─────

    /// دوال المستوى الأعلى تُعرَّف أولاً، فيجوز استدعاؤها قبل مكان كتابتها.
    pub fn hoist(&mut self, program: &Program) -> Eval<()> {
        for s in &program.stmts {
            if let StmtKind::FuncDecl(_) = &s.kind {
                self.exec(s)?;
            }
        }
        Ok(())
    }

    pub fn run_module(&mut self, id: ModuleId) -> Eval<()> {
        let i = id.0 as usize;
        if self.modules[i].state != State::Waiting {
            return Ok(());
        }
        self.modules[i].state = State::Running;
        let program = self.modules[i].program.clone();
        let frame = crate::Frame {
            scope: None,
            module: id,
            this: None,
        };
        let outer = std::mem::replace(&mut self.frame, frame);
        let depth = std::mem::take(&mut self.depth);
        let result = self
            .hoist(&program)
            .and_then(|()| self.exec_all(&program.stmts));
        self.frame = outer;
        self.depth = depth;
        self.modules[i].state = match &result {
            Ok(_) => State::Done,
            Err(_) => State::Waiting,
        };
        result.map(|_| ())
    }

    /// ينفذ وحدة مستوردة مرة واحدة، مهما تكرر استيرادها.
    fn import_module(&mut self, id: ModuleId, span: Span) -> Eval<()> {
        self.run_module(id).map_err(|mut r| {
            let name = &self.modules[id.0 as usize].name;
            r.leave(format!("الوحدة «{name}»"), span);
            r
        })
    }

    fn import(&mut self, i: &ImportStmt, span: Span) -> Eval<()> {
        let targets = match i {
            ImportStmt::Module { targets, .. } | ImportStmt::Names { targets, .. } => targets,
        };
        let path = match i {
            ImportStmt::Module { path, .. } | ImportStmt::Names { path, .. } => path,
        };
        for (n, id) in targets.iter().enumerate() {
            self.import_module(*id, span)?;
            if n > 0 {
                let parent = targets[n - 1].0 as usize;
                self.modules[parent].children.insert(path[n].sym, *id);
            }
        }
        match i {
            ImportStmt::Module { path, alias, .. } => {
                let bound = match alias {
                    Some(a) => Some((a, targets.last())),
                    None => path.first().map(|p| (p, targets.first())),
                };
                if let Some((name, Some(id))) = bound {
                    self.store(name, Value::Module(*id));
                }
            }
            ImportStmt::Names { names, .. } => {
                for n in names {
                    let value = match (n.module, targets.last()) {
                        (Some(id), _) => {
                            self.import_module(id, span)?;
                            Value::Module(id)
                        }
                        (None, Some(id)) => self.exported(*id, n.name.sym),
                        (None, None) => Value::Unset,
                    };
                    if matches!(value, Value::Unset) {
                        let shown = self.sm.text(n.name.span);
                        return Err(error(
                            ErrorCode::UNDEFINED,
                            format!("«{shown}» ليست له قيمة بعد في الوحدة التي نستورد منها"),
                        )
                        .label(n.name.span, "لم تكتمل الوحدة بعد")
                        .help("انقل سطر الاستيراد إلى داخل الدالة التي تحتاجه")
                        .into());
                    }
                    self.store(n.alias.as_ref().unwrap_or(&n.name), value);
                }
            }
        }
        Ok(())
    }

    pub fn exported(&self, id: ModuleId, name: dad_span::Symbol) -> Value {
        let m = &self.modules[id.0 as usize];
        if !m.exports.contains(&name) {
            return Value::Unset;
        }
        m.slots
            .get(&name)
            .and_then(|s| m.globals.get(*s as usize).cloned())
            .unwrap_or(Value::Unset)
    }

    // ───── الجمل ─────

    pub fn exec(&mut self, s: &Stmt) -> Eval<ControlFlow> {
        match &s.kind {
            StmtKind::VarDecl { name, value, .. } => {
                let v = self.eval(value)?;
                self.store(name, v);
            }
            StmtKind::VarUnpack { pattern, value, .. } => {
                let v = self.eval(value)?;
                self.unpack(pattern, v, value.span)?;
            }
            StmtKind::Assign { target, op, value } => self.assign(target, *op, value)?,
            StmtKind::AssignMany { targets, value } => {
                let v = self.eval(value)?;
                let spread = targets[0].span.to(targets[targets.len() - 1].span);
                let items = self.spread(&v, targets.len(), spread, value.span)?;
                for (t, v) in targets.iter().zip(items) {
                    self.assign_value(t, v)?;
                }
            }
            StmtKind::Expr(e) => {
                self.eval(e)?;
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (cond, body) in branches {
                    if self.condition(cond)? {
                        return self.block(body);
                    }
                }
                if let Some(b) = else_block {
                    return self.block(b);
                }
            }
            StmtKind::While { cond, body } => {
                while self.condition(cond)? {
                    self.tick(cond.span)?;
                    match self.block(body)? {
                        ControlFlow::Break => break,
                        flow @ ControlFlow::Return(_) => return Ok(flow),
                        _ => {}
                    }
                }
            }
            StmtKind::For {
                pattern,
                iter,
                body,
            } => {
                let over = self.eval(iter)?;
                let mut it = self.iterate(&over, iter.span, true)?;
                while let Some(v) = self.advance(&mut it, iter.span)? {
                    self.tick(iter.span)?;
                    // نطاق جديد لكل دورة، فتحفظ كل دالة تُنشأ هنا قيمتها.
                    match self.block_with(body, |i| i.unpack(pattern, v, iter.span))? {
                        ControlFlow::Break => break,
                        flow @ ControlFlow::Return(_) => return Ok(flow),
                        _ => {}
                    }
                }
            }
            StmtKind::Break => return Ok(ControlFlow::Break),
            StmtKind::Continue => return Ok(ControlFlow::Continue),
            StmtKind::Pass | StmtKind::Nonlocal(_) | StmtKind::Global(_) | StmtKind::Error => {}
            StmtKind::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Value::Null,
                };
                return Ok(ControlFlow::Return(v));
            }
            StmtKind::FuncDecl(f) => {
                let made = self.function(f, None);
                if let Some(name) = &f.name {
                    self.store(name, made);
                }
            }
            StmtKind::ClassDecl(c) => {
                let made = self.class_decl(c)?;
                self.store(&c.name, made);
            }
            StmtKind::Try {
                body,
                handlers,
                finally,
            } => return self.try_stmt(body, handlers, finally.as_ref()),
            StmtKind::Raise { value, cause } => {
                return Err(self.raise(value.as_ref(), cause.as_ref(), s.span)?)
            }
            StmtKind::Import(i) => self.import(i, s.span)?,
            StmtKind::Assert { cond, message } => {
                if !self.condition(cond)? {
                    let text = match message {
                        Some(m) => {
                            let v = self.eval(m)?;
                            self.show(&v, m.span)?
                        }
                        None => format!("لم يتحقق الشرط: {}", self.sm.text(cond.span)),
                    };
                    return Err(error(ErrorCode::ASSERT_FAILED, text)
                        .label(cond.span, "هذا الشرط ليس صحيحاً هنا")
                        .into());
                }
            }
            StmtKind::Del(list) => {
                for e in list {
                    self.delete(e)?;
                }
            }
        }
        Ok(ControlFlow::Normal)
    }

    pub fn condition(&mut self, e: &Expr) -> Eval<bool> {
        let v = self.eval(e)?;
        self.boolean(&v, e.span)
    }

    pub fn function(&mut self, f: &Rc<FuncDecl>, owner: Option<Rc<Class>>) -> Value {
        let name = match (&f.name, &owner) {
            (Some(n), Some(c)) => format!("{}.{}", c.name, self.names.shown(n.sym)),
            (Some(n), None) => self.names.shown(n.sym).to_owned(),
            (None, _) => "مجهولة".to_owned(),
        };
        let kind =
            f.decorators
                .first()
                .map_or(FuncKind::Normal, |d| match self.names.resolve(d.sym) {
                    "ثابته" | "ثابتة" => FuncKind::Static,
                    "صنفيه" | "صنفية" => FuncKind::ClassMethod,
                    _ => FuncKind::Property,
                });
        Value::Function(Rc::new(Function {
            name,
            decl: f.clone(),
            scope: self.frame.scope.clone(),
            module: self.frame.module,
            owner,
            kind,
        }))
    }

    // ───── الإسناد ─────

    /// يوزع عناصر القيمة على أسماء، واحداً لواحد.
    pub fn unpack(&mut self, p: &Pattern, v: Value, from: Span) -> Eval<()> {
        if let [name] = &p.names[..] {
            self.store(name, v);
            return Ok(());
        }
        let items = self.spread(&v, p.names.len(), p.span, from)?;
        for (n, v) in p.names.iter().zip(items) {
            self.store(n, v);
        }
        Ok(())
    }

    fn spread(&mut self, v: &Value, wants: usize, names: Span, from: Span) -> Eval<Vec<Value>> {
        let base = v.base();
        if v.is_number() || matches!(base, Value::Null | Value::Bool(_)) {
            return Err(error(
                ErrorCode::UNPACK_COUNT,
                format!(
                    "لا يمكن توزيع {} على {} أسماء",
                    v.described(),
                    eastern(wants)
                ),
            )
            .label(from, "قيمة واحدة، لا عناصر فيها")
            .secondary(names, format!("هنا {} أسماء", eastern(wants)))
            .help("التوزيع يحتاج صفاً أو قائمة، مثل: أ، ب = ١، ٢")
            .into());
        }
        let items = self.collect(v, from)?;
        if items.len() == wants {
            return Ok(items);
        }
        let (more, fix) = if items.len() > wants {
            ("أكثر من", "أضف أسماء للعناصر الباقية، أو خذ جزءاً منها")
        } else {
            ("أقل من", "احذف الأسماء الزائدة، أو أضف القيم الناقصة")
        };
        Err(error(
            ErrorCode::UNPACK_COUNT,
            format!(
                "عدد العناصر {more} عدد الأسماء: {} مقابل {}",
                eastern(items.len()),
                eastern(wants)
            ),
        )
        .label(from, format!("عدد العناصر هنا {}", eastern(items.len())))
        .secondary(names, format!("عدد الأسماء هنا {}", eastern(wants)))
        .help(fix)
        .into())
    }

    fn assign(&mut self, target: &Expr, op: Option<BinOp>, value: &Expr) -> Eval<()> {
        let Some(op) = op else {
            let v = self.eval(value)?;
            return self.assign_value(target, v);
        };
        let span = target.span.to(value.span);
        // الكائن والفهرس يُحسبان مرة واحدة: ق[ف()] += ١ تستدعي ف مرة.
        match &target.kind {
            ExprKind::Name(n) => {
                let old = self.read(n)?;
                let add = self.eval(value)?;
                // القائمة تُمدد في مكانها، كما تفعل مدّ.
                if let (BinOp::Add, Value::List(l), Value::List(more)) = (op, &old, &add) {
                    let more = more.data.borrow().clone();
                    self.unlocked(&l.locks, "القائمة", span)?;
                    l.data.borrow_mut().extend(more);
                    return Ok(());
                }
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.store(n, new);
            }
            ExprKind::Attr { obj, name } => {
                let obj_v = self.eval(obj)?;
                let old = self.get_attr(&obj_v, name, obj.span)?;
                let add = self.eval(value)?;
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.set_attr(&obj_v, name, new, target.span)?;
            }
            ExprKind::Index { obj, index } => {
                let obj_v = self.eval(obj)?;
                let index_v = self.eval(index)?;
                let old = self.index(&obj_v, &index_v, obj.span, index.span)?;
                let add = self.eval(value)?;
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.set_index(&obj_v, index_v, new, obj.span, index.span)?;
            }
            _ => {
                let old = self.eval(target)?;
                let add = self.eval(value)?;
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.assign_value(target, new)?;
            }
        }
        Ok(())
    }

    fn assign_value(&mut self, target: &Expr, v: Value) -> Eval<()> {
        match &target.kind {
            ExprKind::Name(n) => {
                self.store(n, v);
                Ok(())
            }
            ExprKind::Attr { obj, name } => {
                let obj = self.eval(obj)?;
                self.set_attr(&obj, name, v, target.span)
            }
            ExprKind::Index { obj, index } => {
                let (o, i) = (self.eval(obj)?, self.eval(index)?);
                self.set_index(&o, i, v, obj.span, index.span)
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                let o = self.eval(obj)?;
                let bounds = self.bounds([start, end, step])?;
                self.set_slice(&o, bounds, Some(&v), target.span)
            }
            _ => Ok(()),
        }
    }

    fn delete(&mut self, e: &Expr) -> Eval<()> {
        match &e.kind {
            ExprKind::Name(n) => {
                self.read(n)?;
                self.store(n, Value::Unset);
                Ok(())
            }
            ExprKind::Attr { obj, name } => {
                let o = self.eval(obj)?;
                self.del_attr(&o, name, obj.span)
            }
            ExprKind::Index { obj, index } => {
                let (o, i) = (self.eval(obj)?, self.eval(index)?);
                self.del_index(&o, &i, obj.span, index.span)
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                let o = self.eval(obj)?;
                let bounds = self.bounds([start, end, step])?;
                self.set_slice(&o, bounds, None, e.span)
            }
            _ => Ok(()),
        }
    }

    // ───── الاستثناءات ─────

    fn try_stmt(
        &mut self,
        body: &Block,
        handlers: &[CatchClause],
        finally: Option<&Block>,
    ) -> Eval<ControlFlow> {
        let mut result = self.block(body);
        if let Err(r) = result {
            result = self.handle(r, handlers);
        }
        let Some(f) = finally else { return result };
        match self.block(f) {
            Ok(ControlFlow::Normal) => result,
            // «أرجع» داخل «أخيراً» تحل محل كل ما قبلها.
            Ok(flow) => Ok(flow),
            Err(new) => Err(match result {
                Err(old) => {
                    let old = self.to_instance(*old);
                    self.during(*new, &old)
                }
                Ok(_) => new,
            }),
        }
    }

    fn handle(&mut self, r: Box<Raise>, handlers: &[CatchClause]) -> Eval<ControlFlow> {
        let class = self.raised_class(&r);
        for h in handlers {
            match self.catches(&h.error, &class) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(new) => {
                    let old = self.to_instance(*r);
                    return Err(self.during(*new, &old));
                }
            }
            let caught = self.to_instance(*r);
            let outer = self.handling.replace(caught.clone());
            let result = self.block_with(&h.body, |i| {
                if let Some(n) = &h.name {
                    i.store(n, Value::Instance(caught.clone()));
                }
                Ok(())
            });
            self.handling = outer;
            return result.map_err(|new| self.during(*new, &caught));
        }
        Err(r)
    }

    fn catches(&mut self, e: &Expr, raised: &Rc<Class>) -> Eval<bool> {
        let wanted = self.eval(e)?;
        let (all, parts): (Vec<Value>, &[Expr]) = match (&wanted, &e.kind) {
            (Value::Tuple(t), ExprKind::Tuple(items)) => ((**t).clone(), items),
            (Value::Tuple(t), _) => ((**t).clone(), &[]),
            _ => (vec![wanted.clone()], std::slice::from_ref(e)),
        };
        let root = self.error_class("استثناء");
        for (i, v) in all.iter().enumerate() {
            let v = &self.class_value(v);
            match v {
                Value::Class(c) if c.is_a(&root) => {
                    if raised.is_a(c) {
                        return Ok(true);
                    }
                }
                _ => {
                    let at = parts.get(i).map_or(e.span, |e| e.span);
                    return Err(error(
                        ErrorCode::BAD_RAISE,
                        format!("«التقط» تحتاج نوع خطأ، لا {}", v.described()),
                    )
                    .label(at, "ليس من أنواع الأخطاء")
                    .help("مثل: التقط خطأ_قيمة، أو: التقط (خطأ_قيمة، خطأ_نوع)")
                    .into());
                }
            }
        }
        Ok(false)
    }

    fn raise(
        &mut self,
        value: Option<&Expr>,
        cause: Option<&Expr>,
        span: Span,
    ) -> Eval<Box<Raise>> {
        let Some(value) = value else {
            return Ok(match self.handling.clone() {
                Some(i) => self.again(&i),
                None => error(ErrorCode::RAISE_ALONE, "لا يوجد خطأ نعيد رفعه")
                    .label(span, "«ارفع» وحدها تعمل داخل «التقط» فقط")
                    .into(),
            });
        };
        let v = self.eval(value)?;
        let i = self.as_error(v, value.span)?;
        if let Some(c) = cause {
            let v = self.eval(c)?;
            let c = match v {
                Value::Null => Value::Null,
                v => Value::Instance(self.as_error(v, c.span)?),
            };
            i.fields.borrow_mut().insert(self.syms.cause, c);
        }
        Ok(Box::new(Raise {
            what: What::Object(i),
            trace: vec![],
            at: Some(span),
        }))
    }

    /// «ارفع خطأ_قيمة» بلا أقواس تنشئ خطأ بلا رسالة.
    fn as_error(&mut self, v: Value, span: Span) -> Eval<Rc<Instance>> {
        let root = self.error_class("استثناء");
        let v = match &v {
            Value::Class(c) if c.is_a(&root) => self.call_with(&v, None, Args::inner(span, []))?,
            _ => v,
        };
        match v {
            Value::Instance(i) if i.class.is_a(&root) => Ok(i),
            v => {
                let mut d = error(
                    ErrorCode::BAD_RAISE,
                    format!("لا يمكن رفع {}", v.described()),
                )
                .label(span, "المطلوب هنا كائن خطأ");
                d = match v {
                    Value::Str(_) => d.help(format!(
                        "ضع النص داخل خطأ: ارفع خطأ({})",
                        self.sm.text(span)
                    )),
                    _ => d.help("مثال: ارفع خطأ_قيمة(\"العمر لا يكون سالباً\")"),
                };
                Err(d.note("الأصناف التي ترث «خطأ» وحدها يمكن رفعها").into())
            }
        }
    }
}
