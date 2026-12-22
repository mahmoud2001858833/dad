//! المولدات والعمليات غير المتزامنة: دوال تتوقف في وسطها وتكمل لاحقاً.
//!
//! كائن المولد يحمل إطاره كاملاً: خاناته، وقيمه المؤقتة، ورقم تعليمته. الآلة الافتراضية تنقله
//! إلى مكدسها عند الاستئناف وتعيده إلى هنا عند التوقف، فالمولد المتوقف كائن عادي في الكومة.

use crate::collections::method;
use crate::heap::{Gc, Heap, Marker, Pool, Trace};
use crate::iter::{Iter, IterObj};
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Code, Func, Instance, NativeFn, Upvalue, Value};
use crate::{Eval, Runtime};
use dad_ast::ModuleId;
use dad_bytecode::Flow;
use dad_diagnostics::ErrorCode;
use dad_span::Span;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenState {
    /// لم يبدأ جسمه بعد.
    Fresh,
    Suspended,
    Running,
    Done,
}

/// ما نحتاجه لإكمال الإطار. فارغ أثناء العمل وبعد الانتهاء.
#[derive(Default)]
pub struct Saved {
    pub ip: usize,
    /// الخانات المحلية، ثم القيم المؤقتة.
    pub values: Vec<Value>,
    /// المتغيرات الملتقطة، ورقم خانة كل منها.
    pub open: Vec<(usize, Gc<Upvalue>)>,
    /// أخطاء بانتظار «أخيراً» توقفنا داخلها.
    pub pending: Vec<Box<Raise>>,
    /// الخطأ الذي يعالجه «التقط» توقفنا داخله.
    pub handling: Option<Gc<Instance>>,
    /// حلقات تمنع تغيير عدد العناصر. نفتحها أثناء التوقف، فقد لا نعود أبداً.
    pub locked: Vec<Gc<IterObj>>,
}

pub struct GenObj {
    pub state: Cell<GenState>,
    pub code: RefCell<Rc<Code>>,
    pub func: Cell<Gc<Func>>,
    pub module: Cell<ModuleId>,
    pub saved: RefCell<Saved>,
    /// أثناء العمل: الخطأ الذي كان من استأنفنا يعالجه، وكم خطأ كان معلقاً عنده.
    pub outer: Cell<(Option<Gc<Instance>>, usize)>,
}

impl GenObj {
    pub fn new(code: Rc<Code>, func: Gc<Func>, module: ModuleId, saved: Saved) -> Gc<GenObj> {
        Gc::new(GenObj {
            state: Cell::new(GenState::Fresh),
            code: RefCell::new(code),
            func: Cell::new(func),
            module: Cell::new(module),
            saved: RefCell::new(saved),
            outer: Cell::new((None, 0)),
        })
    }

    pub fn is_async(&self) -> bool {
        self.code.borrow().info.flow == Flow::Async
    }

    pub fn name(&self) -> Rc<str> {
        self.code.borrow().name.clone()
    }

    pub fn finish(&self) {
        self.state.set(GenState::Done);
        self.saved.take();
        self.outer.set((None, 0));
    }
}

impl Trace for GenObj {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.generators
    }
    fn trace(&self, m: &mut Marker) {
        let GenObj {
            state: _,
            code,
            func,
            module: _,
            saved,
            outer,
        } = self;
        code.borrow().mark(m);
        m.mark(func.get());
        let Saved {
            ip: _,
            values,
            open,
            pending,
            handling,
            locked,
        } = &*saved.borrow();
        m.values(values);
        for (_, u) in open {
            m.mark(*u);
        }
        for r in pending {
            r.mark(m);
        }
        for i in locked {
            m.mark(*i);
        }
        for i in handling.iter().chain(&outer.get().0) {
            m.mark(*i);
        }
    }
    fn fill(&self, new: Self) {
        self.state.set(new.state.get());
        self.code.replace(new.code.into_inner());
        self.func.set(new.func.get());
        self.module.set(new.module.get());
        self.saved.replace(new.saved.into_inner());
        self.outer.set(new.outer.get());
    }
    fn clear(&self) {
        self.saved.take();
        self.outer.set((None, 0));
    }
    fn weight(&self) -> usize {
        self.saved.borrow().values.capacity() * size_of::<Value>()
    }
}

/// بماذا نكمل المولد؟
pub enum Resume {
    /// ناتج «أنتج» التي توقف عندها. `عدم` من «التالي».
    Send(Value),
    /// خطأ يُرفع عندها.
    Raise(Box<Raise>),
}

/// أين توقف بعد الاستئناف؟
pub enum Step {
    Yield(Value),
    /// انتهى، وهذا ما أرجعه.
    Done(Value),
}

pub static GENERATOR: &[NativeFn] = &[
    method!(
        "أرسل",
        1,
        Some(1),
        "المولد.أرسل(٥)",
        |i, a| {
            let g = this(i, a)?;
            let v = a.get(0).copied().unwrap_or(Value::Null);
            let _aside = i.heap.step_aside(&[]);
            let step = i.resume(g, Resume::Send(v), a.span)?;
            given(step, a.span)
        }
    ),
    method!(
        "ارفع_داخل",
        1,
        Some(1),
        "المولد.ارفع_داخل(خطأ_قيمة(\"توقف\"))",
        |i, a| {
            let g = this(i, a)?;
            let v = a.get(0).copied().unwrap_or(Value::Null);
            let made = i.as_error(v, a.at(0))?;
            let r = i.raise(made, None, a.at(0));
            let _aside = i.heap.step_aside(&[]);
            let step = i.resume(g, Resume::Raise(r), a.span)?;
            given(step, a.span)
        }
    ),
    method!("أغلق", 0, Some(0), "المولد.أغلق()", |i, a| {
        let g = this(i, a)?;
        let _aside = i.heap.step_aside(&[]);
        i.close_generator(g, a.span)?;
        Ok(Value::Null)
    }),
];

fn this(i: &Runtime, a: &Args) -> Eval<Gc<GenObj>> {
    match generator(&a.this) {
        Some(g) => Ok(g),
        None => Err(i.wrong_this(&a.this, a, "مولد")),
    }
}

/// المولد الذي في القيمة، متزامناً كان أم لا.
pub fn generator(v: &Value) -> Option<Gc<GenObj>> {
    match v {
        Value::Iter(i) => match &*i.iter.borrow() {
            Iter::Generator(g) => Some(*g),
            _ => None,
        },
        _ => None,
    }
}

fn given(step: Step, span: Span) -> Eval<Value> {
    match step {
        Step::Yield(v) => Ok(v),
        Step::Done(v) => Err(stopped(v, span)),
    }
}

/// انتهى المكرر، و`v` ما أرجعه المولد.
pub fn stopped(v: Value, span: Span) -> Box<Raise> {
    let r: Box<Raise> = error(ErrorCode::STOP_ITERATION, "انتهت عناصر المكرر")
        .label(span, "لا يوجد عنصر تالٍ")
        .help("أعط قيمة بديلة: التالي(المكرر، عدم)")
        .into();
    r.with("القيمة", v)
}

fn bad_state(message: String, span: Span, label: &str, help: &str) -> Box<Raise> {
    error(ErrorCode::GENERATOR_STATE, message)
        .label(span, label)
        .help(help)
        .into()
}

impl Runtime {
    pub fn resume(&mut self, g: Gc<GenObj>, how: Resume, span: Span) -> Eval<Step> {
        self.engine.resume(self, g, how, span)
    }

    /// هل يمكن استئنافه الآن؟ خطأ إن كان منتهياً، فلا نستأنفه.
    pub fn may_resume(&self, g: Gc<GenObj>, sent: &Value, span: Span) -> Eval<bool> {
        match g.state.get() {
            GenState::Done => Ok(false),
            GenState::Suspended => Ok(true),
            GenState::Running => Err(bad_state(
                format!("المولد «{}» يعمل الآن", g.name()),
                span,
                "طلبنا منه قيمة وهو يحسب التي قبلها",
                "لا تستعمل المولد داخل جسمه نفسه، وأنشئ لكل مرور مولداً جديداً",
            )),
            GenState::Fresh if !matches!(sent, Value::Null) => Err(bad_state(
                format!("المولد «{}» لم يبدأ بعد", g.name()),
                span,
                "لا توجد «أنتج» تستقبل هذه القيمة",
                "خذ منه أول قيمة بـ «التالي»، ثم أرسل إليه",
            )),
            GenState::Fresh => Ok(true),
        }
    }

    /// «توقف_التكرار» الخارج من جسم المولد خلل فيه، لا نهاية طبيعية: لو تركناه لاختفى بصمت.
    pub fn leaked_stop(&mut self, g: Gc<GenObj>, r: Box<Raise>, span: Span) -> Box<Raise> {
        if g.is_async() || !self.raise_is(&r, "توقف_التكرار") {
            return r;
        }
        let new = bad_state(
            format!("خرج «توقف_التكرار» من المولد «{}»", g.name()),
            r.trace.first().map_or(r.at.unwrap_or(span), |t| t.1),
            "انتهى هنا مكرر آخر داخل المولد",
            "لإنهاء المولد استخدم «أرجع»، وعند أخذ العناصر أعط قيمة بديلة: التالي(المكرر، عدم)",
        );
        let (trace, at) = (r.trace.clone(), r.at);
        let old = self.to_instance(*r);
        let mut new = self.during(*new, &old);
        (new.trace, new.at) = (trace, at);
        new
    }

    /// ينفذ ما في «أخيراً» و«مع»، ثم لا يعود المولد ينتج شيئاً.
    pub fn close_generator(&mut self, g: Gc<GenObj>, span: Span) -> Eval<()> {
        match g.state.get() {
            GenState::Fresh => {
                g.finish();
                return Ok(());
            }
            GenState::Done => return Ok(()),
            GenState::Suspended | GenState::Running => {}
        }
        let r: Box<Raise> = error(ErrorCode::GENERATOR_STATE, "أُغلق المولد قبل أن يكتمل")
            .label(span, "أُغلق هنا")
            .into();
        match self.resume(g, Resume::Raise(r.class("إغلاق_المولد")), span) {
            Ok(Step::Done(_)) => Ok(()),
            Ok(Step::Yield(_)) => Err(bad_state(
                format!("المولد «{}» أنتج قيمة أثناء إغلاقه", g.name()),
                span,
                "طلبنا منه أن ينتهي هنا",
                "لا تضع «أنتج» داخل «أخيراً»، ولا بعد التقاط «إغلاق_المولد»",
            )),
            Err(r) if self.raise_is(&r, "إغلاق_المولد") => Ok(()),
            Err(r) => Err(r),
        }
    }

    pub fn cannot_send(&self, span: Span) -> Box<Raise> {
        bad_state(
            "المصدر بعد «أنتج من» لا يستقبل قيماً".into(),
            span,
            "أُرسلت قيمة إلى مكرر عادي",
            "«أرسل» تصل إلى المولدات فقط. استخدم «التالي» مع غيرها",
        )
    }

    /// مصدر «أنتج من»، ومصدر أول «لكل» في تعبير كسول.
    pub fn source(&mut self, v: &Value, span: Span) -> Eval<Value> {
        Ok(match self.iterate(v, span, false)? {
            Iter::Shared(i) => Value::Iter(i),
            it => Value::Iter(IterObj::new(it)),
        })
    }

    /// ما بعد «انتظر»: عملية لم تبدأ، أو كائن يعرّف «انتظار».
    pub fn awaitable(&mut self, v: &Value, span: Span) -> Eval<Value> {
        if let Value::Instance(i) = v {
            if let Some(f) = i.class().find(self.syms.wait) {
                let made = self.call_method(v, &f, span, [])?;
                if generator(&made).is_some() {
                    return Ok(made);
                }
                return Err(error(
                    ErrorCode::TYPE_MISMATCH,
                    format!(
                        "الدالة «انتظار» يجب أن تكون مولداً، لكنها أرجعت {}",
                        made.described()
                    ),
                )
                .label(span, "لا يمكن انتظار هذا الكائن")
                .into());
            }
        }
        match generator(v) {
            Some(g) if g.is_async() && g.state.get() == GenState::Fresh => Ok(*v),
            Some(g) if g.is_async() => Err(bad_state(
                format!("العملية «{}» انتُظرت من قبل", g.name()),
                span,
                "كل عملية تعمل مرة واحدة",
                "استدع الدالة من جديد، أو احفظ الناتج في متغير، أو حوّلها إلى مهمة: متزامن.أنشئ_مهمة(...)",
            )),
            _ => {
                let mut d = error(
                    ErrorCode::TYPE_MISMATCH,
                    format!("لا يمكن انتظار {}", v.described()),
                )
                .label(span, "المطلوب هنا عملية غير متزامنة أو مهمة");
                d = match v {
                    Value::Function(_) | Value::Bound(_) => {
                        d.help("أضف قوسين بعد اسم الدالة لتستدعيها")
                    }
                    _ => d.help("احذف «انتظر» إن كانت القيمة جاهزة، أو اكتب «غير_متزامن» قبل تعريف الدالة"),
                };
                Err(d.into())
            }
        }
    }

    /// المكرر الذي بعد «لكل غير_متزامن»: كائن فيه «التالي» غير متزامنة.
    pub fn async_iter(&mut self, v: &Value, span: Span) -> Eval<Value> {
        let mut made = *v;
        if let Value::Instance(i) = v {
            if let Some((f, true)) = i.class().find_owner(self.syms.iter) {
                made = self.call_method(v, &f, span, [])?;
            }
        }
        match &made {
            Value::Instance(i) if i.class().find(self.syms.next).is_some() => Ok(made),
            _ => Err(error(
                ErrorCode::NOT_ITERABLE,
                format!("لا يمكن المرور على {} بـ «لكل غير_متزامن»", v.described()),
            )
            .label(span, "عناصره جاهزة، أو ليس فيه عناصر")
            .help("احذف «غير_متزامن» إن كانت العناصر جاهزة")
            .help("وللكائن: عرّف في صنفه غير_متزامن دالة التالي(ذات)")
            .into()),
        }
    }

    /// عملية تأتي بالعنصر التالي.
    pub fn async_next(&mut self, v: &Value, span: Span) -> Eval<Value> {
        match self.class_of(v).find(self.syms.next) {
            Some(f) => self.call_method(v, &f, span, []),
            None => Ok(Value::Null),
        }
    }
}
