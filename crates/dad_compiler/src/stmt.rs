//! ترجمة الجمل. الجملة تترك المكدس كما وجدته.

use crate::func::{Control, Exit};
use crate::{Compiler, Mode};
use dad_ast::*;
use dad_bytecode::{
    Action, ArgKind, ArgSite, CallSite, ClassInfo, Constant, ImportSite, ImportedName, Op,
};
use dad_span::Span;
use std::rc::Rc;

/// دالة تُعرَّف قبل بدء البرنامج. المزخرفة تنتظر دورها، لأن مزخرفها شيفرة تعمل.
fn hoists(s: &Stmt) -> Option<&Rc<FuncDecl>> {
    match &s.kind {
        StmtKind::FuncDecl(f) if f.decorators.is_empty() => Some(f),
        _ => None,
    }
}

impl Compiler<'_> {
    pub fn module(&mut self, p: &Program) {
        // دوال المستوى الأعلى مرفوعة: تُعرَّف أولاً، فيجوز استدعاؤها قبل مكان كتابتها.
        let mut hoisted = vec![];
        for s in &p.stmts {
            if let Some(f) = hoists(s) {
                hoisted.push(self.function(f, None));
            }
        }
        let (mut first, mut again) = (hoisted.clone().into_iter(), hoisted.into_iter());
        for s in &p.stmts {
            if let Some(f) = hoists(s) {
                self.define(f, first.next());
            }
        }
        for s in &p.stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) if f.decorators.is_empty() => {
                    self.define(f, again.next());
                }
                StmtKind::Expr(e) if self.mode == Mode::Interactive => {
                    self.expr(e);
                    self.op(Op::PrintResult, &[e.span]);
                }
                _ => self.stmt(s),
            }
        }
        self.op(Op::ReturnNull, &[]);
    }

    pub fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
            // ما بعدها في الكتلة نفسها لا يُنفَّذ أبداً.
            if let StmtKind::Return(_)
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Raise { .. } = s.kind
            {
                break;
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            // ليس فيها ما يُنفَّذ. و«طالما» تقف عند شرطها في كل دورة.
            StmtKind::Nonlocal(_)
            | StmtKind::Global(_)
            | StmtKind::Error
            | StmtKind::While { .. } => {}
            _ => self.pause(s.span),
        }
        match &s.kind {
            StmtKind::VarDecl { name, value, .. } => {
                self.expr(value);
                self.store(name);
            }
            StmtKind::VarUnpack { pattern, value, .. } => {
                self.expr(value);
                self.unpack(pattern, value.span);
            }
            StmtKind::Assign {
                target,
                op: None,
                value,
            } => {
                self.expr(value);
                self.assign(target);
            }
            StmtKind::Assign {
                target,
                op: Some(op),
                value,
            } => self.update(target, *op, value),
            StmtKind::AssignMany { targets, value } => {
                self.expr(value);
                let all = targets[0].span.to(targets[targets.len() - 1].span);
                self.emit(Op::Unpack, targets.len() as u32, &[value.span, all]);
                targets.iter().for_each(|t| self.assign(t));
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                self.op(Op::Pop, &[]);
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                let end = self.label();
                for (i, (cond, body)) in branches.iter().enumerate() {
                    if i > 0 {
                        self.pause(cond.span);
                    }
                    let next = self.label();
                    self.unless(cond, next);
                    self.block(body);
                    self.jump(Op::Jump, end, &[]);
                    self.place(next);
                }
                if let Some(b) = else_block {
                    self.block(b);
                }
                self.place(end);
            }
            StmtKind::While { cond, body } => {
                let top = self.here();
                self.pause(s.span);
                let end = self.label();
                self.unless(cond, end);
                self.body(body, false, top, end, cond.span, |_| {});
            }
            StmtKind::For {
                pattern,
                iter,
                body,
                is_async: true,
            } => self.async_for(pattern, iter, body),
            StmtKind::For {
                pattern,
                iter,
                body,
                ..
            } => {
                self.expr(iter);
                self.op(Op::GetIter, &[iter.span]);
                let top = self.here();
                let end = self.label();
                self.jump(Op::ForIter, end, &[iter.span]);
                self.f().level += 1;
                self.body(body, true, top, end, iter.span, |c| {
                    c.unpack(pattern, iter.span);
                });
                self.f().level -= 1;
            }
            StmtKind::Break => self.exit(Exit::Break),
            StmtKind::Continue => self.exit(Exit::Continue),
            StmtKind::Pass | StmtKind::Nonlocal(_) | StmtKind::Global(_) | StmtKind::Error => {}
            StmtKind::Return(e) => {
                match e {
                    Some(e) => {
                        self.expr(e);
                    }
                    None if self.f().controls.is_empty() && self.f().info.ret.is_none() => {
                        return self.op(Op::ReturnNull, &[s.span]);
                    }
                    None => self.op(Op::LoadNull, &[s.span]),
                }
                if self.f().info.ret.is_some() {
                    let at = e.as_ref().map_or(s.span, |e| e.span);
                    self.op(Op::CheckReturn, &[at]);
                }
                self.exit(Exit::Return);
            }
            StmtKind::FuncDecl(f) => self.define(f, None),
            StmtKind::ClassDecl(c) => self.class(c),
            StmtKind::Try {
                body,
                handlers,
                finally,
            } => self.try_stmt(body, handlers, finally.as_ref()),
            StmtKind::With {
                context,
                name,
                body,
                is_async,
            } => self.with_stmt(context, name.as_ref(), body, *is_async),
            StmtKind::Match { subject, cases } => self.match_stmt(subject, cases),
            StmtKind::Raise { value: None, .. } => self.op(Op::RaiseAgain, &[s.span]),
            StmtKind::Raise {
                value: Some(value),
                cause,
            } => {
                self.expr(value);
                self.op(Op::MakeError, &[value.span]);
                match cause {
                    Some(c) => {
                        self.expr(c);
                        self.op(Op::MakeCause, &[c.span]);
                        self.op(Op::RaiseFrom, &[s.span]);
                    }
                    None => self.op(Op::Raise, &[s.span]),
                }
            }
            StmtKind::Import(i) => self.import(i, s.span),
            StmtKind::Assert { cond, message } => {
                let fine = self.label();
                self.when(cond, fine);
                match message {
                    Some(m) => {
                        self.expr(m);
                        self.op(Op::Show, &[m.span]);
                        self.op(Op::AssertFailWith, &[cond.span]);
                    }
                    None => self.op(Op::AssertFail, &[cond.span]),
                }
                self.place(fine);
            }
            StmtKind::Del(list) => list.iter().for_each(|e| self.delete(e)),
        }
    }

    /// تعريف دالة. `made` رقمها إن تُرجمت من قبل.
    fn define(&mut self, f: &Rc<FuncDecl>, made: Option<u32>) {
        f.decorators.iter().for_each(|d| {
            self.expr(d);
        });
        let i = made.unwrap_or_else(|| self.function(f, None));
        self.emit(Op::MakeClosure, i, &[f.head]);
        self.decorate(&f.decorators);
        match &f.name {
            Some(name) => self.store(name),
            None => self.op(Op::Pop, &[]),
        }
    }

    /// على القمة المزخرفات ثم ما تزخرفه. الأقرب إليه يعمل أولاً.
    fn decorate(&mut self, all: &[Expr]) {
        for d in all.iter().rev() {
            self.call_plain(1, d.span);
        }
    }

    /// ```text
    ///     [المصدر] GET_ASYNC_ITER
    /// أعلى: ASYNC_NEXT، وانتظار الناتج      ← محمي إلى «انتهى المكرر»
    ///     [الجسم] LOOP أعلى
    /// انتهى المكرر: END_ASYNC_ITER
    /// نهاية: END_ITER
    /// ```
    fn async_for(&mut self, pattern: &Pattern, iter: &Expr, body: &Block) {
        let at = iter.span;
        self.expr(iter);
        self.op(Op::GetAsyncIter, &[at]);
        let top = self.here();
        let (end, stop) = (self.label(), self.label());
        self.f().level += 1;
        let begin = self.at();
        self.op(Op::AsyncNext, &[at]);
        self.wait(at);
        let to = self.at();
        self.protect(begin, to, Action::Catch(stop.0));
        self.body(body, true, top, end, at, |c| c.unpack(pattern, at));
        self.f().level -= 1;
        // نهاية الحلقة وُضعت قبل هنا، فنقفز من فوق المعالج.
        let after = self.label();
        self.jump(Op::Jump, after, &[]);
        self.place(stop);
        self.op(Op::EndAsyncIter, &[at]);
        self.op(Op::EndIter, &[]);
        self.place(after);
    }

    /// جسم حلقة بعد الشرط أو العنصر التالي. `fill` يضع متغيرات الحلقة.
    fn body(
        &mut self,
        b: &Block,
        iter: bool,
        top: crate::assemble::Label,
        end: crate::assemble::Label,
        tick: Span,
        fill: impl FnOnce(&mut Self),
    ) {
        let next = self.label();
        self.f().controls.push(Control::Loop { iter, next, end });
        let (base, before) = (self.f().next_local, self.captured());
        self.open(b.slots);
        fill(self);
        self.stmts(&b.stmts);
        self.close(b.slots);
        self.f().controls.pop();
        self.place(next);
        // كل دورة لها متغيراتها، فتحفظ كل دالة تُنشأ هنا قيمتها.
        if self.captured_since(before, base) {
            self.emit(Op::CloseUpvalue, base, &[]);
        }
        self.jump(Op::Loop, top, &[tick]);
        self.place(end);
        if iter {
            self.op(Op::EndIter, &[]);
        }
        self.clear(base, before);
    }

    // ───── الإسناد ─────

    /// يوزع القيمة التي على القمة على الأسماء.
    pub fn unpack(&mut self, p: &Pattern, from: Span) {
        if p.names.len() != 1 {
            self.emit(Op::Unpack, p.names.len() as u32, &[from, p.span]);
        }
        p.names.iter().for_each(|n| self.store(n));
    }

    /// يضع القيمة التي على القمة في الهدف.
    fn assign(&mut self, target: &Expr) {
        match &target.kind {
            ExprKind::Name(n) => self.store(n),
            ExprKind::Attr { obj, name } => {
                self.expr(obj);
                self.named(Op::SetAttr, name.sym, &[target.span]);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
                self.op(Op::SetIndex, &[obj.span, index.span]);
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                self.expr(obj);
                let step = self.bounds([start, end, step], target.span);
                self.op(Op::SetSlice, &[target.span, step]);
            }
            _ => self.op(Op::Pop, &[]),
        }
    }

    /// `ق[ف()] += ١`: الكائن والفهرس يُحسبان مرة واحدة.
    fn update(&mut self, target: &Expr, op: BinOp, value: &Expr) {
        let at = [target.span, value.span];
        match &target.kind {
            ExprKind::Name(n) => {
                self.load(n);
                self.expr(value);
                let done = self.label();
                if op == BinOp::Add {
                    self.jump(Op::AddInPlace, done, &at);
                } else {
                    self.op(crate::expr::binary(op), &at);
                }
                self.store(n);
                self.place(done);
            }
            ExprKind::Attr { obj, name } => {
                self.expr(obj);
                self.op(Op::Dup, &[]);
                self.named(Op::GetAttr, name.sym, &[name.span, obj.span]);
                self.expr(value);
                self.op(crate::expr::binary(op), &at);
                self.op(Op::Swap, &[]);
                self.named(Op::SetAttr, name.sym, &[target.span]);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
                self.op(Op::DupTwo, &[]);
                self.op(Op::GetIndex, &[obj.span, index.span]);
                self.expr(value);
                self.op(crate::expr::binary(op), &at);
                self.op(Op::RotThree, &[]);
                self.op(Op::SetIndex, &[obj.span, index.span]);
            }
            _ => {
                self.expr(target);
                self.expr(value);
                self.op(crate::expr::binary(op), &at);
                self.assign(target);
            }
        }
    }

    fn delete(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Name(n) => {
                self.load(n);
                self.op(Op::Pop, &[]);
                self.op(Op::LoadUnset, &[]);
                self.store(n);
            }
            ExprKind::Attr { obj, name } => {
                self.expr(obj);
                self.named(Op::DelAttr, name.sym, &[name.span, obj.span]);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
                self.op(Op::DelIndex, &[obj.span, index.span]);
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                self.expr(obj);
                let step = self.bounds([start, end, step], e.span);
                self.op(Op::DelSlice, &[e.span, step]);
            }
            _ => {}
        }
    }

    // ───── الأصناف ─────

    fn class(&mut self, c: &ClassDecl) {
        let name = self.names.shown(c.name.sym).to_owned();
        c.decorators.iter().for_each(|d| {
            self.expr(d);
        });
        let at = c.parent.as_ref().map_or(c.name.span, |p| p.span);
        if let Some(p) = &c.parent {
            self.expr(p);
        }
        let f = self.f();
        f.classes.push(ClassInfo {
            name: name.clone(),
            has_parent: c.parent.is_some(),
            doc: c.doc.clone(),
        });
        let i = f.classes.len() as u32 - 1;
        self.emit(Op::MakeClass, i, &[at]);
        for s in &c.body.stmts {
            match &s.kind {
                StmtKind::VarDecl { name, value, .. } => {
                    self.expr(value);
                    self.named(Op::SetClassAttr, name.sym, &[name.span]);
                }
                StmtKind::FuncDecl(f) if !f.decorators.is_empty() => {
                    let Some(n) = &f.name else { continue };
                    f.decorators.iter().for_each(|d| {
                        self.expr(d);
                    });
                    self.emit(Op::Pick, f.decorators.len() as u32, &[]);
                    let i = self.function(f, Some(&name));
                    self.emit(Op::MakeOwned, i, &[f.head]);
                    self.decorate(&f.decorators);
                    self.named(Op::SetClassAttr, n.sym, &[n.span]);
                }
                StmtKind::FuncDecl(f) if f.name.is_some() => {
                    let i = self.function(f, Some(&name));
                    self.emit(Op::MakeMethod, i, &[f.head]);
                }
                _ => {}
            }
        }
        self.decorate(&c.decorators);
        self.store(&c.name);
    }

    // ───── الاستثناءات ─────

    /// ```text
    ///     [الجسم]                      ← محمي إلى المعالجات
    ///     JUMP نهاية
    /// المعالجات: الخطأ معلق
    ///     [النوع] MATCH_ERROR، JUMP_IF_FALSE التالي
    ///     ENTER_HANDLER [جسم التقط] EXIT_HANDLER، JUMP نهاية
    ///     RERAISE
    /// نهاية:                            ← كل ما سبق محمي إلى «خطأ»
    ///     عدم، ٠، JUMP أخيراً
    /// خطأ: عدم، ١
    /// أخيراً: [قيمة، سبب]
    ///     [جسم أخيراً] END_FINALLY
    /// ```
    ///
    /// جسم «أخيراً» نسخة واحدة مهما تعددت طرق الوصول إليه، فلا يكبر البرنامج بالتداخل.
    fn try_stmt(&mut self, body: &Block, handlers: &[CatchClause], finally: Option<&Block>) {
        let begin = self.at();
        let (base, before) = (self.f().next_local, self.captured());
        let start = self.label();
        if finally.is_some() {
            self.f().controls.push(Control::Finally {
                start,
                exits: vec![],
            });
        }
        let after = self.label();
        self.block(body);
        let end = self.at();
        self.jump(Op::Jump, after, &[]);
        if !handlers.is_empty() {
            let caught = self.here();
            self.protect(begin, end, Action::Catch(caught.0));
            self.detach(base, before);
            handlers.iter().for_each(|h| self.handler(h, after));
            self.op(Op::Reraise, &[]);
        }
        self.place(after);
        if let Some(f) = finally {
            self.finally(|c| c.block(f), begin, start, (base, before));
        }
    }

    /// مثل «حاول» مع «أخيراً»، وجسم «أخيراً» استدعاء «خروج». دالتها محفوظة في خانة مخفية.
    fn with_stmt(&mut self, context: &Expr, name: Option<&Ident>, body: &Block, is_async: bool) {
        let at = context.span;
        let slot = self.f().next_local;
        self.open(1);
        // الخانة ليست نطاقاً، فلا تدخل في حساب عمق الأسماء.
        self.f().scopes.pop();
        self.expr(context);
        let open = if is_async {
            Op::WithOpenAsync
        } else {
            Op::WithOpen
        };
        self.op(open, &[at]);
        self.call_plain(0, at);
        if is_async {
            self.wait(at);
        }
        self.op(Op::Swap, &[]);
        self.emit(Op::StoreLocal, slot, &[at]);

        let (base, before) = (self.f().next_local, self.captured());
        let start = self.label();
        self.f().controls.push(Control::Finally {
            start,
            exits: vec![],
        });
        // القيمة على القمة يستهلكها أول سطر في الجسم، والحماية تبدأ بعده.
        self.open(body.slots);
        match name {
            Some(n) => self.store(n),
            None => self.op(Op::Pop, &[]),
        }
        let begin = self.at();
        self.stmts(&body.stmts);
        self.close(body.slots);
        if body.slots > 0 {
            self.clear(base, before);
        }
        let exit = |c: &mut Self| {
            c.emit(Op::LoadLocal, slot, &[at]);
            c.op(Op::WithArgs, &[at]);
            c.call_plain(3, at);
            if is_async {
                c.wait(at);
            }
            c.op(Op::WithEnd, &[]);
        };
        self.finally(exit, begin, start, (base, before));
        self.f().next_local = slot;
        self.emit(Op::ClearLocals, slot, &[]);
    }

    /// استدعاء ليس مكتوباً في البرنامج، ومكانه كله واحد.
    pub fn call_plain(&mut self, count: usize, at: Span) {
        let arg = ArgSite {
            kind: ArgKind::Positional,
            span: at,
        };
        let f = self.f();
        f.sites.push(CallSite {
            span: at,
            callee: at,
            args: vec![arg; count],
        });
        let site = f.sites.len() as u32 - 1;
        self.emit(Op::Call, site, &[at]);
    }

    /// وصلنا هنا بقفزة من داخل «حاول»، فلم تعمل نهايات كتلها. ما التُقط منها ينفصل عن الخانات
    /// قبل أن يستعملها غيره.
    fn detach(&mut self, base: u32, before: usize) {
        if self.captured_since(before, base) {
            self.emit(Op::CloseUpvalue, base, &[]);
        }
    }

    fn handler(&mut self, h: &CatchClause, after: crate::assemble::Label) {
        let next = self.label();
        let from = self.at();
        self.expr(&h.error);
        let mut spans = vec![h.error.span];
        if let ExprKind::Tuple(parts) = &h.error.kind {
            spans.extend(parts.iter().map(|p| p.span));
        }
        self.emit(Op::MatchError, spans.len() as u32 - 1, &spans);
        self.jump(Op::JumpIfFalse, next, &[h.error.span]);
        let to = self.at();
        self.protect(from, to, Action::Matching);
        self.op(Op::EnterHandler, &[h.span]);
        let from = self.at();
        self.f().controls.push(Control::Handler);
        self.f().level += 1;
        self.block_with(&h.body, |c| match &h.name {
            Some(n) => c.store(n),
            None => c.op(Op::Pop, &[]),
        });
        self.f().level -= 1;
        self.f().controls.pop();
        let to = self.at();
        self.protect(from, to, Action::Handling);
        self.op(Op::ExitHandler, &[]);
        self.jump(Op::Jump, after, &[]);
        self.place(next);
    }

    fn finally(
        &mut self,
        body: impl FnOnce(&mut Self),
        begin: usize,
        start: crate::assemble::Label,
        (base, before): (u32, usize),
    ) {
        let exits = match self.f().controls.pop() {
            Some(Control::Finally { exits, .. }) => exits,
            _ => vec![],
        };
        let end = self.at();
        let reason = |c: &mut Self, n: i64| {
            c.op(Op::LoadNull, &[]);
            let k = c.f().constant(Constant::Int(n));
            c.emit(Op::LoadConst, k, &[]);
        };
        reason(self, 0);
        self.jump(Op::Jump, start, &[]);
        let failed = self.here();
        self.protect(begin, end, Action::Catch(failed.0));
        reason(self, 1);
        self.place(start);
        self.detach(base, before);
        let from = self.at();
        self.f().controls.push(Control::FinallyBody);
        self.f().level += 2;
        body(self);
        self.f().level -= 2;
        self.f().controls.pop();
        let to = self.at();
        self.protect(from, to, Action::Finally);
        let Some((last, others)) = exits.split_last() else {
            return self.op(Op::EndFinally, &[]);
        };
        // خرجنا من «حاول» بـ «أرجع» أو أختيها: نكمل الخروج من حيث توقف.
        let (leave, done) = (self.label(), self.label());
        self.jump(Op::EndFinallyOr, leave, &[]);
        self.jump(Op::Jump, done, &[]);
        self.place(leave);
        for kind in others {
            let next = self.label();
            self.op(Op::Dup, &[]);
            let k = self.f().constant(Constant::Int(kind.tag()));
            self.emit(Op::LoadConst, k, &[]);
            self.op(Op::Eq, &[]);
            self.jump(Op::JumpIfFalse, next, &[]);
            self.leave(*kind);
            self.place(next);
        }
        self.leave(*last);
        self.place(done);
    }

    /// على القمة [قيمة، سبب].
    fn leave(&mut self, kind: Exit) {
        self.op(Op::Pop, &[]);
        if kind != Exit::Return {
            self.op(Op::Pop, &[]);
        }
        self.exit(kind);
    }

    // ───── الاستيراد ─────

    fn import(&mut self, i: &ImportStmt, span: Span) {
        let (ImportStmt::Module { path, targets, .. } | ImportStmt::Names { path, targets, .. }) =
            i;
        let all: Vec<_> = targets.iter().zip(path).map(|(t, p)| (*t, p.sym)).collect();
        let bind = match i {
            ImportStmt::Module { alias: None, .. } => targets.first(),
            _ => targets.last(),
        };
        let bind = bind.copied();
        // «من . استورد ب» ليس فيها مسار، فكل أسمائها وحدات.
        if let Some(bind) = bind {
            let f = self.f();
            f.imports.push(ImportSite { targets: all, bind });
            let site = f.imports.len() as u32 - 1;
            self.emit(Op::Import, site, &[span]);
            match i {
                ImportStmt::Module { path, alias, .. } => match alias.as_ref().or(path.first()) {
                    Some(name) => self.store(name),
                    None => self.op(Op::Pop, &[]),
                },
                ImportStmt::Names { .. } => self.op(Op::Pop, &[]),
            }
        }
        let ImportStmt::Names { names, .. } = i else {
            return;
        };
        for n in names {
            let f = self.f();
            f.import_names.push(ImportedName {
                from: bind,
                name: n.name.sym,
                module: n.module,
            });
            let at = f.import_names.len() as u32 - 1;
            self.emit(Op::ImportFrom, at, &[n.name.span, span]);
            self.store(n.alias.as_ref().unwrap_or(&n.name));
        }
    }
}
