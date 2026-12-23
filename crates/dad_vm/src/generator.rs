//! إطارات المولدات: تخرج من المكدس عند التوقف، وتعود إليه عند الاستئناف.
//!
//! المولد الذي تستأنفه حلقة «لكل» أو «أنتج من» أو «انتظر» يأخذ إطاراً في الحلقة نفسها، بلا
//! استدعاء من Rust، فلا كلفة تُذكر ولا حدّ لسلسلة طويلة منها غير حدّ الاستدعاءات.

use crate::Vm;
use dad_bytecode::Op;
use dad_runtime::{
    By, Code, Eval, Frame, FrameKind, Gc, GenObj, GenState, Iter, IterObj, Raise, Resume, Saved,
    Step, Up, Value,
};
use dad_span::Span;
use std::rc::Rc;

impl Vm<'_> {
    /// الإطار الأعلى دالة مولد وصلت إلى أول جسمها: يصير كائناً لم يبدأ. يرجع نوع إطاره.
    pub fn make_generator(&mut self, ip: usize) -> Option<(FrameKind, Value)> {
        let mut frame = self.vm.frames.pop()?;
        let func = frame.func?;
        frame.ip = ip;
        let saved = self.save(&frame, self.vm.pending.len(), vec![]);
        self.vm.stack.truncate(frame.ret);
        self.calls -= 1;
        let made = GenObj::new(frame.code, func, frame.module, saved);
        let made = Value::Iter(IterObj::new(Iter::Generator(made)));
        Some((frame.kind, made))
    }

    /// تعبير كسول: دالته لا تُستدعى أبداً، فننشئ مولدها مباشرة.
    pub fn make_lazy(&mut self, code: &Rc<Code>) -> Option<Value> {
        let owner = self.vm.frames.last()?.func.and_then(|f| f.get().owner);
        let f = self.closure(code, owner);
        let module = f.module;
        let first = self.vm.stack.len() - code.info.params.len();
        let mut values = self.vm.stack.split_off(first);
        values.resize(code.num_locals, Value::Unset);
        let Value::Function(func) = Value::function(f) else {
            return None;
        };
        let saved = Saved {
            values,
            ..Saved::default()
        };
        let made = GenObj::new(code.clone(), func, module, saved);
        Some(Value::Iter(IterObj::new(Iter::Generator(made))))
    }

    /// ينقل ما يخص الإطار من المكدس. `pending` ما كان معلقاً قبل أن يبدأ، و`values` قائمة فارغة
    /// نملؤها.
    fn save(&mut self, frame: &Frame, pending: usize, mut values: Vec<Value>) -> Saved {
        let m = &mut self.0.vm;
        let base = frame.base;
        let first = m.open.partition_point(|(slot, _)| *slot < base);
        let open = m.open.drain(first..).map(|(slot, u)| {
            u.set(Up::Closed(m.stack[slot]));
            (slot - base, u)
        });
        let open = open.collect();
        values.extend_from_slice(&m.stack[base..]);
        m.stack.truncate(base);
        let locked = values[frame.code.num_locals..]
            .iter()
            .filter_map(|v| match v {
                Value::Iter(i) => i.iter.try_borrow_mut().ok()?.release().then_some(*i),
                _ => None,
            });
        Saved {
            ip: frame.ip,
            locked: locked.collect(),
            open,
            pending: m.pending.split_off(pending),
            handling: None,
            values,
        }
    }

    /// «أنتج»: يتوقف المولد الذي على القمة. يرجع من استأنفه.
    pub fn suspend(&mut self, ip: usize) -> By {
        let Some(mut frame) = self.vm.frames.pop() else {
            return By::Engine;
        };
        frame.ip = ip;
        let FrameKind::Generator(g, by) = frame.kind else {
            return By::Engine;
        };
        let (outer, pending) = g.outer.replace((None, 0));
        // القائمة نفسها منذ التوقف السابق، فلا حجز جديداً لكل «أنتج».
        let values = std::mem::take(&mut g.saved.borrow_mut().values);
        let before = values.capacity();
        let mut saved = self.save(&frame, pending, values);
        saved.handling = std::mem::replace(&mut self.handling, outer);
        self.calls -= 1;
        self.heap
            .charge((saved.values.capacity() - before) * size_of::<Value>());
        g.saved.replace(saved);
        g.state.set(GenState::Suspended);
        by
    }

    /// خرج إطار المولد نهائياً، برجوع أو بخطأ.
    pub fn ended(&mut self, g: Gc<GenObj>) {
        self.handling = g.outer.get().0;
        g.finish();
    }

    /// يعيد إطار مولد متوقف إلى القمة.
    fn enter(&mut self, g: Gc<GenObj>, by: By, span: Span) -> Eval<()> {
        if self.attention() {
            self.step(span)?;
        }
        if self.calls >= self.max_calls || self.stack_low() {
            return Err(self.too_deep(span));
        }
        let mut saved = g.saved.take();
        let handling = std::mem::replace(&mut self.handling, saved.handling);
        let m = &mut self.0.vm;
        g.outer.set((handling, m.pending.len()));
        g.state.set(GenState::Running);
        let base = m.stack.len();
        m.stack.append(&mut saved.values);
        g.saved.borrow_mut().values = saved.values;
        for (slot, u) in saved.open {
            if let Up::Closed(v) = u.get() {
                m.stack[base + slot] = v;
            }
            u.set(Up::Open(base + slot));
            m.open.push((base + slot, u));
        }
        m.pending.extend(saved.pending);
        for i in saved.locked {
            i.iter.borrow_mut().hold();
        }
        m.frames.push(Frame {
            code: g.code.borrow().clone(),
            func: Some(g.func.get()),
            module: g.module.get(),
            ip: saved.ip,
            base,
            ret: base,
            kind: FrameKind::Generator(g, by),
        });
        self.calls += 1;
        Ok(())
    }

    /// يجهز المولد للعمل، و`sent` ناتج «أنتج» التي توقف عندها. خطأ إن كان قد انتهى.
    pub fn restart(&mut self, g: Gc<GenObj>, sent: Value, by: By, span: Span) -> Eval<bool> {
        if !self.may_resume(g, &sent, span)? {
            return Ok(false);
        }
        let started = g.state.get() == GenState::Suspended;
        self.enter(g, by, span)?;
        if started {
            self.push(sent);
        }
        Ok(true)
    }

    /// يرفع الخطأ عند المكان الذي توقف فيه المولد. إن كان ينتظر مولداً آخر فالخطأ لذاك أولاً.
    fn throw(&mut self, mut g: Gc<GenObj>, r: Box<Raise>, span: Span) -> Eval<Step> {
        if !self.may_resume(g, &Value::Null, span)? {
            return Err(r);
        }
        if g.state.get() == GenState::Fresh {
            g.finish();
            return Err(r);
        }
        let (first, mut by) = (g, By::Engine);
        let mut why = r;
        loop {
            if let Err(new) = self.enter(g, by, span) {
                if by == By::Engine {
                    return Err(new);
                }
                why = new;
                break;
            }
            let Some(inner) = self.inner() else { break };
            if let Some(f) = self.vm.frames.last_mut() {
                f.ip -= 1;
            }
            (g, by) = (inner, By::Send);
        }
        self.unwind(why, span)?;
        let v = self.execute(span)?;
        Ok(step(first, v))
    }

    /// المولد الذي ينتظره الإطار الأعلى بـ «أنتج من» أو «انتظر».
    fn inner(&self) -> Option<Gc<GenObj>> {
        let f = self.vm.frames.last()?;
        if f.code.instrs.get(f.ip.checked_sub(1)?)?.op != Op::YieldFrom {
            return None;
        }
        let g = dad_runtime::generator::generator(self.vm.stack.last()?)?;
        (g.state.get() == GenState::Suspended).then_some(g)
    }

    pub fn resume_from_rust(&mut self, g: Gc<GenObj>, how: Resume, span: Span) -> Eval<Step> {
        match how {
            Resume::Raise(r) => self.throw(g, r, span),
            Resume::Send(v) => {
                if !self.restart(g, v, By::Engine, span)? {
                    return Ok(Step::Done(Value::Null));
                }
                let v = self.execute(span)?;
                Ok(step(g, v))
            }
        }
    }
}

fn step(g: Gc<GenObj>, v: Value) -> Step {
    match g.state.get() {
        GenState::Done => Step::Done(v),
        _ => Step::Yield(v),
    }
}
