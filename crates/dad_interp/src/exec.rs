//! تنفيذ الجمل.

use crate::Tree;
use dad_ast::*;
use dad_runtime::{Args, Body, Class, Eval, Function, Gc, Iter, Raise, Scope, Value, Writer};
use dad_span::Span;
use std::rc::Rc;

/// كيف انتهت الجملة.
pub enum ControlFlow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

impl Tree<'_> {
    pub fn exec_all(&mut self, stmts: &[Stmt]) -> Eval<ControlFlow> {
        for s in stmts {
            // بين جملتين: لا تعبير معلّقاً في هذه الدالة.
            self.safepoint();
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
        let outer = self.tree.scope;
        self.tree.scope = Some(Scope::new(b.slots as usize, outer));
        let r = fill(self).and_then(|()| self.exec_all(&b.stmts));
        self.tree.scope = outer;
        r
    }

    fn block(&mut self, b: &Block) -> Eval<ControlFlow> {
        self.block_with(b, |_| Ok(()))
    }

    // ───── الأسماء ─────

    pub fn load(&self, name: &Ident) -> Value {
        match name.res {
            Res::Local { depth, slot } => {
                let mut scope = self.tree.scope;
                for _ in 0..depth {
                    scope = scope.and_then(|s| s.parent.get());
                }
                scope
                    .and_then(|s| s.slots.borrow().get(slot as usize).copied())
                    .unwrap_or(Value::Unset)
            }
            Res::Global(slot) => self.modules[self.tree.module.0 as usize]
                .globals
                .get(slot as usize)
                .copied()
                .unwrap_or(Value::Unset),
            Res::Builtin(i) => self
                .builtins
                .get(i as usize)
                .copied()
                .unwrap_or(Value::Unset),
            Res::IsMain => Value::Bool(self.is_main(self.tree.module)),
            Res::Unresolved => Value::Unset,
        }
    }

    pub fn store(&mut self, name: &Ident, value: Value) {
        match name.res {
            Res::Local { depth, slot } => {
                let mut scope = self.tree.scope;
                for _ in 0..depth {
                    scope = scope.and_then(|s| s.parent.get());
                }
                if let Some(s) = scope {
                    if let Some(v) = s.slots.borrow_mut().get_mut(slot as usize) {
                        *v = value;
                    }
                }
            }
            Res::Global(slot) => {
                let module = self.tree.module.0 as usize;
                let globals = &mut self.modules[module].globals;
                if let Some(v) = globals.get_mut(slot as usize) {
                    *v = value;
                }
            }
            Res::Builtin(_) | Res::IsMain | Res::Unresolved => {}
        }
    }

    pub fn read(&self, name: &Ident) -> Eval<Value> {
        match self.load(name) {
            Value::Unset => Err(self.no_value(name.span)),
            v => Ok(v),
        }
    }

    fn import(&mut self, i: &ImportStmt, span: Span) -> Eval<()> {
        let (ImportStmt::Module { path, targets, .. } | ImportStmt::Names { path, targets, .. }) =
            i;
        let steps = targets.iter().zip(path).map(|(id, p)| (*id, p.sym));
        self.import_path(steps, span)?;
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
                    let name = (n.name.sym, n.name.span);
                    let value = self.imported(targets.last().copied(), name, n.module, span)?;
                    self.store(n.alias.as_ref().unwrap_or(&n.name), value);
                }
            }
        }
        Ok(())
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
                    self.step(cond.span)?;
                    self.safepoint();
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
                ..
            } => {
                let over = self.eval(iter)?;
                let mut it = self.iterate(&over, iter.span, true)?;
                // المكرر نحمله هنا طوال الحلقة.
                let _hold = self.heap.hold();
                let result = self.for_loop(&mut it, pattern, iter.span, body);
                it.release();
                return result;
            }
            StmtKind::Break => return Ok(ControlFlow::Break),
            StmtKind::Continue => return Ok(ControlFlow::Continue),
            StmtKind::Pass | StmtKind::Nonlocal(_) | StmtKind::Global(_) | StmtKind::Error => {}
            StmtKind::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Value::Null,
                };
                if let Some((info, name)) = &self.tree.info {
                    let at = e.as_ref().map_or(s.span, |e| e.span);
                    self.check_result(name, info, self.tree.module, &v, at)?;
                }
                return Ok(ControlFlow::Return(v));
            }
            StmtKind::FuncDecl(f) => {
                let above = self.decorators(&f.decorators)?;
                let made = self.function(f, None);
                let made = self.decorate(above, made)?;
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
            StmtKind::With {
                context,
                name,
                body,
                ..
            } => return self.with_stmt(context, name.as_ref(), body),
            // خارج النواة: يرفضها «run» قبل البدء، إلا في وحدات المكتبة فترفض عند الوصول إليها.
            StmtKind::Match { .. } => return Err(crate::beyond_core(s.span, "طابق")),
            StmtKind::Raise { value, cause } => {
                return Err(self.raise(value.as_ref(), cause.as_ref(), s.span)?)
            }
            StmtKind::Import(i) => self.import(i, s.span)?,
            StmtKind::Assert { cond, message } => {
                if !self.condition(cond)? {
                    let text = match message {
                        Some(m) => {
                            let v = self.eval(m)?;
                            Some(self.show(&v, m.span)?)
                        }
                        None => None,
                    };
                    return Err(self.assert_failed(text, cond.span));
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

    fn for_loop(
        &mut self,
        it: &mut Iter,
        pattern: &Pattern,
        over: Span,
        body: &Block,
    ) -> Eval<ControlFlow> {
        while let Some(v) = self.advance(it, over)? {
            self.step(over)?;
            // نطاق جديد لكل دورة، فتحفظ كل دالة تُنشأ هنا قيمتها.
            match self.block_with(body, |i| i.unpack(pattern, v, over))? {
                ControlFlow::Break => break,
                flow @ ControlFlow::Return(_) => return Ok(flow),
                _ => {}
            }
            self.safepoint();
        }
        Ok(ControlFlow::Normal)
    }

    pub fn condition(&mut self, e: &Expr) -> Eval<bool> {
        let v = self.eval(e)?;
        self.boolean(&v, e.span)
    }

    pub fn function(&mut self, f: &Rc<FuncDecl>, owner: Option<Gc<Class>>) -> Value {
        let name = match (&f.name, &owner) {
            (Some(n), Some(c)) => format!("{}.{}", c.info().name, self.names.shown(n.sym)),
            (Some(n), None) => self.names.shown(n.sym).to_owned(),
            (None, _) => "مجهولة".to_owned(),
        };
        Value::function(Function {
            name: name.into(),
            info: self.info(f),
            module: self.tree.module,
            owner,
            body: Body::Tree(f.clone(), self.tree.scope),
        })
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
                if op == BinOp::Add && self.extend_in_place(&old, &add, span)? {
                    return Ok(());
                }
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.store(n, new);
            }
            ExprKind::Attr { obj, name } => {
                let obj_v = self.eval(obj)?;
                let old = self.get_attr(&obj_v, (name.sym, name.span), obj.span)?;
                let add = self.eval(value)?;
                let new = self.binary(op, &old, &add, target.span, value.span)?;
                self.may_set(&obj_v, name.sym, self.writer(), target.span)?;
                self.set_attr(&obj_v, name.sym, new, target.span)?;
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

    /// من يُسند إلى حقل الآن؟
    fn writer(&self) -> Writer {
        Writer {
            owner: self.tree.owner,
            in_class: self.tree.info.as_ref().is_some_and(|(i, _)| i.in_class),
        }
    }

    fn assign_value(&mut self, target: &Expr, v: Value) -> Eval<()> {
        match &target.kind {
            ExprKind::Name(n) => {
                self.store(n, v);
                Ok(())
            }
            ExprKind::Attr { obj, name } => {
                let obj = self.eval(obj)?;
                self.may_set(&obj, name.sym, self.writer(), target.span)?;
                self.set_attr(&obj, name.sym, v, target.span)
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
                let bounds = self.bounds([start, end, step], target.span)?;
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
                self.del_attr(&o, (name.sym, name.span), obj.span)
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
                let bounds = self.bounds([start, end, step], e.span)?;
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
        // نحمل النتيجة أو الخطأ إلى أن تنتهي «أخيراً».
        let _hold = self.heap.hold();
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

    fn with_stmt(
        &mut self,
        context: &Expr,
        name: Option<&Ident>,
        body: &Block,
    ) -> Eval<ControlFlow> {
        let at = context.span;
        let v = self.eval(context)?;
        let (enter, exit) = self.managed(&v, at)?;
        // «خروج» نحملها هنا إلى آخر الجملة.
        let _hold = self.heap.hold();
        let entered = self.call_with(&enter, None, Args::inner(at, &[]))?;
        let mut result = self.block_with(body, |i| {
            if let Some(n) = name {
                i.store(n, entered);
            }
            Ok(())
        });
        let mut values = [Value::Null; 3];
        if let Err(r) = result {
            let (r, all) = self.exit_values(*r);
            (result, values) = (Err(r), all);
        }
        // والنتيجة أو الخطأ إلى أن تنتهي «خروج».
        let _hold = self.heap.hold();
        let said = self.call_with(&exit, None, Args::inner(at, &values));
        match (said, result) {
            (Ok(Value::Bool(true)), Err(_)) => Ok(ControlFlow::Normal),
            (Ok(_), result) => result,
            (Err(new), Err(old)) => {
                let old = self.to_instance(*old);
                Err(self.during(*new, &old))
            }
            (Err(new), Ok(_)) => Err(new),
        }
    }

    fn handle(&mut self, r: Box<Raise>, handlers: &[CatchClause]) -> Eval<ControlFlow> {
        let class = self.raised_class(&r);
        for h in handlers {
            match self.catches(&h.error, class) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(new) => {
                    let old = self.to_instance(*r);
                    return Err(self.during(*new, &old));
                }
            }
            let caught = self.to_instance(*r);
            let outer = self.handling.replace(caught);
            let _hold = self.heap.hold();
            let result = self.block_with(&h.body, |i| {
                if let Some(n) = &h.name {
                    i.store(n, Value::Instance(caught));
                }
                Ok(())
            });
            self.handling = outer;
            return result.map_err(|new| self.during(*new, &caught));
        }
        Err(r)
    }

    fn catches(&mut self, e: &Expr, raised: Gc<Class>) -> Eval<bool> {
        let wanted = self.eval(e)?;
        let parts: Vec<Span> = match &e.kind {
            ExprKind::Tuple(items) => items.iter().map(|x| x.span).collect(),
            _ => vec![],
        };
        self.0.catches(&wanted, raised, &parts, e.span)
    }

    fn raise(
        &mut self,
        value: Option<&Expr>,
        cause: Option<&Expr>,
        span: Span,
    ) -> Eval<Box<Raise>> {
        let Some(value) = value else {
            return Ok(self.raise_again(span));
        };
        let v = self.eval(value)?;
        let i = self.as_error(v, value.span)?;
        let cause = match cause {
            Some(c) => {
                let v = self.eval(c)?;
                Some(self.as_cause(v, c.span)?)
            }
            None => None,
        };
        Ok(self.0.raise(i, cause, span))
    }
}
