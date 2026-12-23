//! الاستثناءات: البحث في جدول كل إطار، من الأعمق إلى الأول.

use crate::Vm;
use dad_bytecode::Action;
use dad_runtime::{By, Eval, FrameKind, Raise, Value};
use dad_span::Span;

impl Vm<'_> {
    /// يجد من يعالج الخطأ. عند النجاح يكون الإطار الأعلى جاهزاً لإكمال التنفيذ، وعند الفشل
    /// يكون الإطار الذي بدأت به الحلقة قد أُزيل.
    pub fn unwind(&mut self, mut r: Box<Raise>, called: Span) -> Eval<()> {
        self.raised(&r);
        loop {
            let Some(frame) = self.vm.frames.last() else {
                return Err(r);
            };
            let (code, ip, locals) = (
                frame.code.clone(),
                frame.ip - 1,
                frame.base + frame.code.num_locals,
            );
            let at = ip as u32;
            let all = code.object.exceptions.iter();
            for t in all.filter(|t| (t.start..t.end).contains(&at)) {
                let depth = locals + t.depth as usize;
                match t.action {
                    Action::Catch(target) => {
                        self.shrink(depth);
                        self.vm.pending.push(r);
                        if let Some(f) = self.vm.frames.last_mut() {
                            f.ip = target as usize;
                        }
                        return Ok(());
                    }
                    // المعلق لم يعالجه أحد، فيصبح سياق الجديد.
                    Action::Matching => r = self.during_pending(r),
                    Action::Handling => {
                        if let Some(caught) = self.handling {
                            r = self.during(*r, &caught);
                        }
                        self.handling = match self.vm.stack.get(depth) {
                            Some(Value::Instance(i)) => Some(*i),
                            _ => None,
                        };
                    }
                    Action::Finally => {
                        if matches!(self.vm.stack.get(depth + 1), Some(Value::Int(1))) {
                            r = self.during_pending(r);
                        }
                    }
                }
            }
            let kind = self.leave_frame(&mut r, called);
            let entry = match kind {
                Some(FrameKind::Generator(g, by)) => {
                    self.ended(g);
                    r = self.leaked_stop(g, r, called);
                    by == By::Engine
                }
                Some(FrameKind::Entry) | None => true,
                Some(_) => false,
            };
            if entry {
                return Err(r);
            }
        }
    }

    /// يقصّ المكدس، وينهي الحلقات التي خرج منها الخطأ.
    fn shrink(&mut self, to: usize) {
        for v in self.vm.stack.drain(to..) {
            if let Value::Iter(it) = v {
                it.iter.borrow_mut().release();
            }
        }
    }

    fn during_pending(&mut self, r: Box<Raise>) -> Box<Raise> {
        match self.vm.pending.pop() {
            Some(old) => {
                let old = self.to_instance(*old);
                self.during(*r, &old)
            }
            None => r,
        }
    }

    /// يزيل الإطار الأعلى والخطأ يخرج منه، ويضيفه إلى السلسلة.
    fn leave_frame(&mut self, r: &mut Raise, called: Span) -> Option<FrameKind> {
        let frame = self.vm.frames.pop()?;
        let entry = matches!(
            frame.kind,
            FrameKind::Entry | FrameKind::Generator(_, By::Engine)
        );
        self.close(frame.base);
        self.shrink(frame.ret);
        let called = if entry {
            called
        } else {
            self.current().unwrap_or(called)
        };
        if let Some(f) = &frame.func {
            self.calls -= 1;
            // الخطأ في حساب القيم الافتراضية يخص مكان الاستدعاء، لا الدالة.
            if frame.ip > frame.code.body_start {
                r.leave(format!("«{}»", f.get().name), called);
            }
        }
        Some(frame.kind)
    }
}
