//! ما يحتاجه المنقّح من وقت التشغيل: أين نحن، وما قيم الأسماء، ومتى يُسأل.
//!
//! المنقّح نفسه في `dad_cli`. هنا السمة [`Debugger`] التي تناديها الآلة عند كل `Pause`، وهي
//! تعليمة لا تُكتب إلا في وضع التنقيح، فالبرنامج العادي لا يدفع ثمنها.

use crate::value::{Body, Class, Gc, Up, Upvalue, Value};
use crate::{Eval, Frame, Raise, Runtime};
use dad_ast::ModuleId;
use dad_bytecode::{Action, Op};
use dad_span::{FileId, Span, Symbol};

pub trait Debugger {
    /// البرنامج على وشك تنفيذ الجملة `at`. الخطأ يوقفه.
    fn statement(&mut self, rt: &mut Runtime, at: Span) -> Eval<()>;

    /// رُفع خطأ، والإطارات كلها ما زالت في مكانها.
    fn raised(&mut self, rt: &mut Runtime, error: &Raise, caught: bool);
}

/// أين توجد قيمة اسم في برنامج متوقف.
#[derive(Clone, Copy)]
pub enum Place {
    /// خانة على المكدس.
    Stack(usize),
    Captured(Gc<Upvalue>),
    Global(ModuleId, u32),
}

impl Runtime {
    pub fn set_debugger(&mut self, d: Box<dyn Debugger>) {
        self.debugger = Some(d);
    }

    /// هل تُترجم شيفرة هذا الملف ليقف المنقّح فيها؟ المكتبة القياسية لا.
    pub fn debugging(&self, file: FileId) -> bool {
        self.debugger.is_some() && !dad_loader::is_std(&self.sm.file(file).name)
    }

    /// المنقّح خارج مكانه أثناء عمله، فما يحسبه من شيفرة المستخدم لا يقف فيه.
    pub fn statement(&mut self, at: Span) -> Eval<()> {
        let Some(mut d) = self.debugger.take() else {
            return Ok(());
        };
        let result = d.statement(self, at);
        self.debugger = Some(d);
        result
    }

    pub fn raised(&mut self, error: &Raise) {
        if self.debugger.is_none() || self.passing() {
            return;
        }
        if let Some(mut d) = self.debugger.take() {
            let caught = self.will_catch(error);
            d.raised(self, error, caught);
            self.debugger = Some(d);
        }
    }

    /// خطأ قديم يكمل طريقه بعد «أخيراً» أو بعد «التقط» لا تناسبه. سُئل المنقّح عنه حين رُفع.
    fn passing(&self) -> bool {
        let op = self.vm.frames.last().and_then(|f| {
            let i = f.code.instrs.get(f.ip.checked_sub(1)?)?;
            Some(i.op)
        });
        matches!(op, Some(Op::Reraise | Op::EndFinally | Op::EndFinallyOr))
    }

    /// مكان ما ينفذه هذا الإطار الآن.
    pub fn frame_place(&self, f: &Frame) -> Option<Span> {
        let place = f.code.places.get(f.ip.checked_sub(1)?)?;
        f.code.spans.get(*place as usize).copied()
    }

    /// الأسماء المحلية التي لها قيمة في الإطار رقم `frame`: الملتقطة أولاً، ثم الأقرب إلى السطر.
    pub fn locals(&self, frame: usize) -> Vec<(Symbol, Place)> {
        let Some(f) = self.vm.frames.get(frame) else {
            return vec![];
        };
        let mut all = vec![];
        if let Some(func) = &f.func {
            if let Body::Code(code, cells) = &func.get().body {
                let cells = code.upvalues.iter().zip(cells);
                all.extend(cells.map(|(u, c)| (u.name, Place::Captured(*c))));
            }
        }
        // آخر جملة بدأت قبل هذه التعليمة. ما خرجنا من كتلته خاناته فارغة.
        let before = f.code.instrs[..f.ip.min(f.code.instrs.len())].iter();
        let last = before.rev().find(|i| i.op == Op::Pause);
        if let Some(p) = last.and_then(|i| f.code.object.pauses.get(i.arg as usize)) {
            let slots = p.names.iter();
            all.extend(slots.map(|(n, s)| (*n, Place::Stack(f.base + *s as usize))));
        }
        all.retain(|(_, p)| !matches!(self.value_at(*p), Value::Unset));
        all
    }

    /// أسماء المستوى الأعلى من وحدة، بترتيب ظهورها.
    pub fn globals(&self, id: ModuleId) -> Vec<(Symbol, Place)> {
        let Some(m) = self.modules.get(id.0 as usize) else {
            return vec![];
        };
        let mut all: Vec<_> = m.slots.iter().map(|(n, s)| (*s, *n)).collect();
        all.sort_unstable_by_key(|(s, _)| *s);
        let all = all.into_iter().map(|(s, n)| (n, Place::Global(id, s)));
        all.filter(|(_, p)| !matches!(self.value_at(*p), Value::Unset))
            .collect()
    }

    pub fn value_at(&self, p: Place) -> Value {
        let stack = |i: usize| self.vm.stack.get(i).copied().unwrap_or(Value::Unset);
        match p {
            Place::Stack(i) => stack(i),
            Place::Captured(c) => match c.get() {
                Up::Open(i) => stack(i),
                Up::Closed(v) => v,
            },
            Place::Global(id, i) => {
                let m = &self.modules[id.0 as usize];
                m.globals.get(i as usize).copied().unwrap_or(Value::Unset)
            }
        }
    }

    pub fn put_at(&mut self, p: Place, v: Value) {
        let i = match p {
            Place::Stack(i) => i,
            Place::Captured(c) => match c.get() {
                Up::Open(i) => i,
                Up::Closed(_) => return c.set(Up::Closed(v)),
            },
            Place::Global(id, i) => {
                self.modules[id.0 as usize].globals[i as usize] = v;
                return;
            }
        };
        if let Some(slot) = self.vm.stack.get_mut(i) {
            *slot = v;
        }
    }

    /// هل كتب المستخدم «التقط» تناسب هذا الخطأ؟
    ///
    /// حلقة الأحداث تلتقط كل خطأ لتوصله إلى من ينتظر المهمة، فلا نحسبها.
    fn will_catch(&self, error: &Raise) -> bool {
        let class = self.raised_class(error);
        let mut all = self.vm.frames.iter().rev();
        all.any(|f| !self.is_events(f) && self.frame_catches(f, class))
    }

    /// هل هذا الإطار من حلقة الأحداث؟
    pub fn is_events(&self, f: &Frame) -> bool {
        let name = &self.sm.file(f.code.info.head.file).name;
        let events = ["متزامن.dad", "_أحداث.dad"];
        dad_loader::is_std(name) && events.iter().any(|n| name.ends_with(n))
    }

    fn frame_catches(&self, f: &Frame, class: Gc<Class>) -> bool {
        let Some(at) = f.ip.checked_sub(1).map(|i| i as u32) else {
            return false;
        };
        let covers = f.code.object.exceptions.iter();
        covers
            .filter(|t| (t.start..t.end).contains(&at))
            .any(|t| match t.action {
                Action::Catch(target) => self.handler_takes(f, target as usize, class),
                _ => false,
            })
    }

    /// يقرأ أول تعليمات المعالج دون تنفيذها. ما ليس اسماً بسيطاً نفترض أنه يناسب الخطأ.
    fn handler_takes(&self, f: &Frame, mut at: usize, class: Gc<Class>) -> bool {
        let mut wanted = vec![];
        while let Some(i) = f.code.instrs.get(at) {
            let arg = i.arg as usize;
            at += 1;
            match i.op {
                Op::CloseUpvalue | Op::BuildTuple => {}
                Op::LoadBuiltin => wanted.extend(self.builtins.get(arg)),
                Op::LoadGlobal => {
                    let m = &self.modules[f.module.0 as usize];
                    wanted.extend(m.globals.get(arg));
                }
                Op::MatchError => {
                    let mut classes = wanted.drain(..);
                    if classes.any(|v| match v {
                        Value::Class(c) => class.is_a(c),
                        _ => true,
                    }) {
                        return true;
                    }
                }
                // النوع لا يناسب: «التقط» التالية.
                Op::JumpIfFalse => at = arg,
                // آخر المعالجات، أو «أخيراً» و«مع»: الخطأ يتابع طريقه.
                Op::Reraise | Op::LoadNull => return false,
                _ => return true,
            }
        }
        false
    }
}
