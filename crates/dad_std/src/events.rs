//! حلقة الأحداث: من يوقظ المهام المنتظرة.
//!
//! المهام نفسها مكتوبة بضاد في `std/متزامن.dad`. هنا الطابور الجاهز، والمؤقتات، وما يعمل في خيوط
//! أخرى. الحلقة خلف [`EventLoop`]، فنسخة المتصفح تستطيع أن تنتظر أحداثه بدل النوم.

use crate::background::{self, Finish};
use dad_host::time::Instant;
use dad_macros::dad_module;
use dad_runtime::bridge::Cx;
use dad_runtime::{Eval, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

thread_local! {
    /// يزيد كلما أخذت مهمة دورها.
    static TURN: Cell<u64> = const { Cell::new(0) };
}

/// رقم الدور الحالي. إن تغير بين لحظتين فقد عملت مهمة أخرى بينهما، أو قد تكون عملت.
#[cfg(not(web))]
pub fn turn() -> u64 {
    TURN.get()
}

/// مصدر الأحداث. كل حدث له رقم يأخذه من ينتظره.
pub trait EventLoop {
    /// حدث يقع بعد هذه المدة.
    fn timer(&mut self, after: Duration) -> i64;
    /// لم يعد أحد ينتظر هذا الحدث.
    fn cancel(&mut self, id: i64);
    /// حدث وقع. وإن لم يقع شيء: ننتظر إن كان `block`. None إن لم يبق ما نترقبه.
    fn next(&mut self, cx: &mut Cx, block: bool) -> Eval<Option<i64>>;
    /// ناتج عمل وقع حدثه. None للمؤقتات.
    fn take(&mut self, id: i64) -> Option<Finish>;
}

/// مؤقتات هذا الجهاز، وعمل الشبكة في خيوط `background`.
#[derive(Default)]
struct Threads {
    timers: BTreeSet<(Instant, i64)>,
    when: HashMap<i64, Instant>,
    done: HashMap<i64, Finish>,
}

impl Threads {
    fn due(&mut self) -> Option<i64> {
        let (at, id) = *self.timers.first()?;
        if at > Instant::now() {
            return None;
        }
        self.timers.pop_first();
        self.when.remove(&id);
        Some(id)
    }
}

impl EventLoop for Threads {
    fn timer(&mut self, after: Duration) -> i64 {
        let id = background::new_id();
        // مدة أطول من عمر الساعة: كأنها بلا نهاية.
        let far = Duration::from_secs(100 * 365 * 24 * 3600);
        let now = Instant::now();
        let at = now.checked_add(after.min(far)).unwrap_or(now);
        self.timers.insert((at, id));
        self.when.insert(id, at);
        id
    }

    fn cancel(&mut self, id: i64) {
        match self.when.remove(&id) {
            Some(at) => {
                self.timers.remove(&(at, id));
            }
            None => background::cancel(id),
        }
        self.done.remove(&id);
    }

    fn next(&mut self, cx: &mut Cx, block: bool) -> Eval<Option<i64>> {
        loop {
            if let Some(id) = self.due() {
                return Ok(Some(id));
            }
            let first = self.timers.first().map(|(at, _)| *at);
            if first.is_none() && !background::busy() {
                return Ok(None);
            }
            if block {
                cx.rt.flush();
            }
            let left = first.map(|at| at.saturating_duration_since(Instant::now()));
            let wait = if block { left } else { Some(Duration::ZERO) };
            if let Some((id, finish)) = background::next(cx, wait)? {
                self.done.insert(id, finish);
                return Ok(Some(id));
            }
            if !block {
                return Ok(None);
            }
        }
    }

    fn take(&mut self, id: i64) -> Option<Finish> {
        self.done.remove(&id)
    }
}

thread_local! {
    static LOOP: RefCell<Threads> = RefCell::default();
}

/// الكائن التالي الذي حان دوره.
fn next_ready(cx: &mut Cx) -> Eval<Option<Value>> {
    loop {
        // بعد كل دورة على الجاهزين نلتفت إلى المؤقتات والشبكة، فلا تحجبها مهام لا تتوقف.
        let e = &mut cx.rt.events;
        if e.turn > 0 {
            e.turn -= 1;
            if let Some(v) = e.ready.pop_front() {
                return Ok(Some(v));
            }
        }
        LOOP.with_borrow_mut(|l| -> Eval<()> {
            while let Some(id) = l.next(cx, cx.rt.events.ready.is_empty())? {
                if let Some(v) = cx.rt.events.waiting.remove(&id) {
                    cx.rt.events.ready.push_back(v);
                }
            }
            Ok(())
        })?;
        let e = &mut cx.rt.events;
        e.turn = e.ready.len();
        if e.turn == 0 {
            return Ok(None);
        }
    }
}

#[dad_module("_متزامن")]
mod module {
    use super::{next_ready, EventLoop, LOOP};
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{generator, Eval, Gc, Handle, Raise, Resume, Step, Value, What};
    use dad_span::Span;
    use std::time::Duration;

    /// يضع كائناً في طابور الجاهزين.
    #[dad_function("_جاهز")]
    fn ready(cx: &mut Cx, #[ar("الكائن")] v: Value) -> Eval<()> {
        cx.rt.events.ready.push_back(v);
        Ok(())
    }

    /// يبدأ مؤقتاً، ويرجع رقمه.
    #[dad_function("_مؤقت")]
    fn timer(cx: &mut Cx, #[ar("الثواني")] seconds: f64) -> Eval<i64> {
        if seconds == f64::INFINITY {
            return Ok(LOOP.with_borrow_mut(|l| l.timer(Duration::MAX)));
        }
        let Ok(after) = Duration::try_from_secs_f64(seconds) else {
            return Err(cx
                .invalid(0, "مدة لا تصلح للانتظار", "عدد ثوانٍ غير سالب")
                .into());
        };
        Ok(LOOP.with_borrow_mut(|l| l.timer(after)))
    }

    /// يوقظ الكائن عندما يقع الحدث.
    #[dad_function("_ترقب")]
    fn watch(cx: &mut Cx, #[ar("الرقم")] id: i64, #[ar("الكائن")] v: Value) -> Eval<()> {
        cx.rt.events.waiting.insert(id, v);
        Ok(())
    }

    /// لم يعد أحد ينتظر الحدث.
    #[dad_function("_أهمل")]
    fn forget(cx: &mut Cx, #[ar("الرقم")] id: i64) -> Eval<()> {
        cx.rt.events.waiting.remove(&id);
        LOOP.with_borrow_mut(|l| l.cancel(id));
        Ok(())
    }

    /// الكائن التالي، أو عدم إن لم يبق ما ننتظره.
    #[dad_function("_التالي")]
    fn next(cx: &mut Cx) -> Eval<Value> {
        Ok(next_ready(cx)?.unwrap_or(Value::Null))
    }

    /// ناتج الحدث الذي وقع. وقد يرفع خطأ العمل نفسه.
    #[dad_function("_ناتج")]
    fn result(cx: &mut Cx, #[ar("الرقم")] id: i64) -> Eval<Value> {
        match LOOP.with_borrow_mut(|l| l.take(id)) {
            Some(finish) => finish(cx),
            None => Ok(Value::Null),
        }
    }

    /// يحفظ مهمة لم تنته، ويرجع رقمها.
    #[dad_function("_سجل")]
    fn enlist(cx: &mut Cx, #[ar("المهمة")] v: Value) -> Eval<i64> {
        let e = &mut cx.rt.events;
        e.last += 1;
        e.tasks.insert(e.last, v);
        Ok(e.last)
    }

    /// انتهت المهمة، فلا نلغيها عند نهاية الحلقة.
    #[dad_function("_اشطب")]
    fn strike(cx: &mut Cx, #[ar("الرقم")] id: i64) -> Eval<()> {
        cx.rt.events.tasks.remove(&id);
        Ok(())
    }

    /// المهام التي لم تنته، الأقدم أولاً.
    #[dad_function("_الباقية")]
    fn unfinished(cx: &mut Cx) -> Eval<Vec<Value>> {
        Ok(cx.rt.events.tasks.values().copied().collect())
    }

    /// ما بعد «انتظر» أو ما نصنع منه مهمة: (المولد الذي يعمل، اسمه).
    #[dad_function("_كعملية")]
    fn operation(cx: &mut Cx, #[ar("العملية")] v: Value) -> Eval<Value> {
        let made = cx.rt.awaitable(&v, cx.a.span)?;
        let name = generator(&made).map_or_else(|| "".into(), |g| g.name());
        Ok(Value::tuple(vec![made, Value::text(&*name)]))
    }

    /// هل القيمة عملية غير متزامنة؟
    #[dad_function("_هل_عملية")]
    fn is_operation(_cx: &mut Cx, #[ar("القيمة")] v: Value) -> Eval<bool> {
        Ok(generator(&v).is_some_and(|g| g.is_async()))
    }

    /// يكمل العملية إلى نقطة الانتظار التالية: (هل انتهت؟، ما تنتظره أو ناتجها).
    /// إن أُعطي خطأً رفعه داخلها عند النقطة التي توقفت فيها.
    #[dad_function("_خطوة")]
    fn step(
        cx: &mut Cx, #[ar("العملية")] v: Value, #[ar("الخطأ")] raised: Value
    ) -> Eval<Value> {
        let Some(g) = generator(&v) else {
            return Err(cx.wrong(0, "عملية غير متزامنة"));
        };
        let at = cx.a.span;
        let how = match raised {
            Value::Null => Resume::Send(Value::Null),
            v => {
                let made = cx.rt.as_error(v, at)?;
                Resume::Raise(cx.rt.raise(made, None, at))
            }
        };
        // لا نحمل هنا قيمة نحتاجها بعد الخطوة، فليعمل جامع المهملات أثناءها كالعادة.
        let _aside = cx.rt.heap.step_aside(&[]);
        super::TURN.set(super::TURN.get() + 1);
        let (done, v) = match cx.rt.resume(g, how, at)? {
            Step::Yield(v) => (false, v),
            Step::Done(v) => (true, v),
        };
        Ok(Value::tuple(vec![Value::Bool(done), v]))
    }

    /// السطر الذي كتبه المستخدم ووصل إلى هنا.
    #[dad_function("_مكان")]
    fn place(cx: &mut Cx) -> Eval<Value> {
        let at = cx.rt.user_place().unwrap_or(cx.a.span);
        Ok(Handle::holding("مكان", at))
    }

    /// سلسلة استدعاء خطأ خرج من مهمة، ومكان إنشائها.
    struct Path {
        trace: Vec<(String, Span)>,
    }

    /// يحفظ طريق الخطأ داخل المهمة، قبل أن يغيره من يلتقطه لاحقاً.
    #[dad_function("_أثر")]
    fn path(
        cx: &mut Cx,
        #[ar("الخطأ")] e: Value,
        #[ar("الاسم")] name: String,
        #[ar("المكان")] place: Gc<Handle>,
    ) -> Eval<Value> {
        let created = place.with(|s: &mut Span| *s).unwrap_or(cx.a.span);
        let mut trace = match &e {
            Value::Instance(i) => i
                .error
                .borrow()
                .as_ref()
                .map(|e| e.trace.clone())
                .unwrap_or_default(),
            _ => vec![],
        };
        trace.push((format!("المهمة «{name}»"), created));
        Ok(Handle::holding("أثر", Path { trace }))
    }

    /// يرفع خطأ المهمة عند من ينتظرها، بطريقه كله.
    #[dad_function("_أعد_رفع")]
    fn again(
        cx: &mut Cx, #[ar("الخطأ")] e: Value, #[ar("الأثر")] path: Gc<Handle>
    ) -> Eval<()> {
        let Value::Instance(i) = e else {
            return Err(cx.wrong(0, "خطأ"));
        };
        let trace = path
            .with(|p: &mut Path| p.trace.clone())
            .unwrap_or_default();
        Err(Box::new(Raise {
            what: What::Object(i),
            trace,
            at: Some(cx.a.span),
        }))
    }

    /// يعرض خطأ مهمة لم ينتظرها أحد، ويكمل البرنامج.
    #[dad_function("_بلغ")]
    fn report(
        cx: &mut Cx,
        #[ar("الخطأ")] e: Value,
        #[ar("الأثر")] path: Gc<Handle>,
        #[ar("الاسم")] name: String,
    ) -> Eval<()> {
        let Value::Instance(i) = e else {
            return Err(cx.error(ErrorCode::BAD_ARGUMENT, "ليس خطأ", "هنا").into());
        };
        if let Some(trace) = path.with(|p: &mut Path| p.trace.clone()) {
            if let Some(e) = &mut *i.error.borrow_mut() {
                (e.trace, e.at) = (trace, None);
            }
        }
        cx.rt.report(
            &i,
            format!("فشلت المهمة «{name}» ولم ينتظرها أحد، فلم يعرف البرنامج بهذا الخطأ"),
        );
        Ok(())
    }
}

pub use module::MODULE;
