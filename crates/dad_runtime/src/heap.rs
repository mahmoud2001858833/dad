//! الكومة وجامع المهملات (تعليم وكنس).
//!
//! كل قيمة ليست عدداً صغيراً أو منطقية تعيش في خانة، و[`Gc`] مقبض إليها يُنسخ بلا كلفة. الخانة
//! لا تُعاد إلى النظام أبداً: عند تحرير ما فيها تُفرَّغ وتدخل قائمة الخانات الحرة. لذلك المقبض
//! مرجع ثابت بلا `unsafe`، وأسوأ ما يفعله مقبض معلّق أن يرى كائناً آخر من النوع نفسه، ووضع
//! الفحص يكشفه برقم الجيل.
//!
//! الجمع لا يحدث وسط أي عملية، بل عند نقاط آمنة يحددها المحركان: بين التعليمات، وبين الجمل.
//! عندها كل قيمة يحتاجها البرنامج موجودة في جذر معروف، إلا ما تحمله دوال Rust المعلّقة، أي
//! التي استدعت شيفرة المستخدم وتنتظرها. هذه تحميها [`Hold`].

use crate::value::Value;
use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::time::Duration;

use dad_host::time::Instant;

/// أقل ما نخصصه قبل أن نفكر بالجمع.
const FIRST_LIMIT: usize = 16 << 20;

// ───── المقابض والخانات ─────

pub struct Slot<T> {
    /// وقت الميلاد في البتات العليا، ثم USED ثم MARKED.
    state: Cell<u64>,
    #[cfg(any(debug_assertions, feature = "gc-stress"))]
    generation: Cell<u32>,
    value: T,
}

const USED: u64 = 1;
const MARKED: u64 = 2;
const BIRTH: u32 = 2;

pub struct Gc<T: 'static> {
    slot: &'static Slot<T>,
    #[cfg(any(debug_assertions, feature = "gc-stress"))]
    generation: u32,
}

impl<T> Clone for Gc<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Gc<T> {}

impl<T: Trace> Gc<T> {
    pub fn new(value: T) -> Gc<T> {
        heap().add(value)
    }
}

impl<T> Gc<T> {
    #[inline]
    fn at(slot: &'static Slot<T>) -> Gc<T> {
        Gc {
            slot,
            #[cfg(any(debug_assertions, feature = "gc-stress"))]
            generation: slot.generation.get(),
        }
    }

    /// ما في الخانة. تبقى الخانة نفسها ما بقي البرنامج، فالمرجع ثابت.
    #[inline(always)]
    pub fn object(self) -> &'static T {
        #[cfg(any(debug_assertions, feature = "gc-stress"))]
        assert!(
            self.generation == self.slot.generation.get(),
            "مقبض معلّق: {} حُرِّر وما زال مستعملاً",
            std::any::type_name::<T>()
        );
        &self.slot.value
    }

    pub(crate) fn marked(self) -> bool {
        self.slot.state.get() & MARKED != 0
    }

    #[inline]
    pub fn same(self, other: Gc<T>) -> bool {
        std::ptr::eq(self.slot, other.slot)
    }

    /// رقم يميز الكائن ما دام حياً.
    pub fn address(self) -> usize {
        std::ptr::from_ref(self.slot) as usize
    }
}

impl<T> Deref for Gc<T> {
    type Target = T;
    #[inline(always)]
    fn deref(&self) -> &T {
        self.object()
    }
}

// ───── ما يعيش في الكومة ─────

/// كل نوع في الكومة. لا يمكن إنشاء [`Gc`] من نوع لا يعرّفه.
pub trait Trace: Sized + 'static {
    /// ليس فيه أي مقبض، فلا نعود إليه بعد تعليمه.
    const LEAF: bool = false;

    fn pool(h: &Heap) -> &Pool<Self>;

    /// يزور كل مقبض داخله. فكّك البنية بكل حقولها هنا، فيرفض المترجم حقلاً جديداً نُسي.
    fn trace(&self, m: &mut Marker);

    /// يضع محتوى جديداً مكان القديم.
    fn fill(&self, new: Self);

    /// يحرر ما يملكه من ذاكرة خارج الخانة.
    fn clear(&self);

    /// حجم ما يملكه خارج الخانة بالبايت، تقريباً.
    fn weight(&self) -> usize {
        0
    }
}

/// خانات نوع واحد.
pub struct Pool<T: 'static> {
    all: RefCell<Vec<&'static Slot<T>>>,
    free: RefCell<Vec<&'static Slot<T>>>,
}

impl<T> Default for Pool<T> {
    fn default() -> Self {
        Pool {
            all: RefCell::default(),
            free: RefCell::default(),
        }
    }
}

trait Node {
    fn visit(&self, m: &mut Marker);
}

impl<T: Trace> Node for Slot<T> {
    fn visit(&self, m: &mut Marker) {
        self.value.trace(m);
    }
}

/// مرحلة التعليم: قائمة عمل بدل التكرار الذاتي، فلا يتكدس مكدس الخيط مهما طالت السلسلة.
pub struct Marker {
    work: Vec<&'static dyn Node>,
    /// رقم هذا الجمع، فلا نزور الشيفرة الواحدة مرتين.
    pub cycle: u32,
    /// حجم ما لم يصل إليه إلا [`Hold`]. قد يكون مهملات.
    doubtful: usize,
    doubting: bool,
}

impl Marker {
    #[inline]
    pub fn mark<T: Trace>(&mut self, g: Gc<T>) {
        g.object(); // يفحص الجيل في وضع الفحص
        self.slot(g.slot);
    }

    #[inline]
    fn slot<T: Trace>(&mut self, slot: &'static Slot<T>) {
        let state = slot.state.get();
        if state & MARKED != 0 {
            return;
        }
        slot.state.set(state | MARKED);
        if self.doubting {
            self.doubtful += size(slot);
        }
        if !T::LEAF {
            self.work.push(slot);
        }
    }

    pub fn values<'a>(&mut self, all: impl IntoIterator<Item = &'a Value>) {
        for v in all {
            v.mark(self);
        }
    }

    fn drain(&mut self) {
        while let Some(node) = self.work.pop() {
            node.visit(self);
        }
    }
}

fn size<T: Trace>(slot: &Slot<T>) -> usize {
    size_of::<Slot<T>>() + slot.value.weight()
}

impl<T: Trace> Pool<T> {
    /// كل ما وُلد قبل `barrier`.
    fn mark_older(&self, barrier: u64, m: &mut Marker) {
        for slot in self.all.borrow().iter() {
            let state = slot.state.get();
            if state & USED != 0 && state >> BIRTH < barrier {
                m.slot(slot);
            }
        }
    }

    fn sweep(&self, live: &mut Tally, freed: &mut Tally) {
        let mut free = self.free.borrow_mut();
        for slot in self.all.borrow().iter() {
            let state = slot.state.get();
            if state & MARKED != 0 {
                slot.state.set(state & !MARKED);
                live.objects += 1;
                live.bytes += size(slot);
            } else if state & USED != 0 {
                freed.objects += 1;
                freed.bytes += size(slot);
                slot.value.clear();
                slot.state.set(0);
                #[cfg(any(debug_assertions, feature = "gc-stress"))]
                slot.generation.set(slot.generation.get().wrapping_add(1));
                free.push(slot);
            }
        }
    }

    fn objects(&self) -> usize {
        self.all.borrow().len() - self.free.borrow().len()
    }
}

#[derive(Clone, Copy, Default)]
pub struct Tally {
    pub objects: usize,
    pub bytes: usize,
}

// ───── الكومة ─────

macro_rules! heap {
    ($($name:ident: $of:ty,)*) => {
        #[derive(Default)]
        pub struct Heap {
            $(pub(crate) $name: Pool<$of>,)*
            pub(crate) state: Gauges,
        }

        impl Heap {
            fn mark_older(&self, barrier: u64, m: &mut Marker) {
                $(self.$name.mark_older(barrier, m);)*
            }

            fn sweep(&self) -> (Tally, Tally) {
                let (mut live, mut freed) = (Tally::default(), Tally::default());
                $(self.$name.sweep(&mut live, &mut freed);)*
                (live, freed)
            }

            fn objects(&self) -> usize {
                0 $(+ self.$name.objects())*
            }
        }
    };
}

heap! {
    strings: crate::value::Str,
    bigs: crate::value::Big,
    blobs: crate::value::Blob,
    ranges: Cell<crate::value::Range>,
    lists: crate::value::ListObj,
    tuples: crate::value::Tuple,
    dicts: crate::value::DictObj,
    sets: crate::value::SetObj,
    functions: crate::value::Func,
    bounds: Cell<crate::value::Bound>,
    classes: crate::value::Class,
    instances: crate::value::Instance,
    iters: crate::iter::IterObj,
    generators: crate::generator::GenObj,
    upvalues: crate::value::Upvalue,
    scopes: crate::value::Scope,
    weaks: crate::value::Weak,
    handles: crate::value::Handle,
}

/// أكثر ما يجوز أن يبقى حياً، وما يُستدعى إن زاد. للوضع المعزول.
type Cap = (usize, fn());

#[derive(Default)]
pub(crate) struct Gauges {
    /// بلغنا الحد، فاجمع عند أقرب نقطة آمنة.
    wanted: Cell<bool>,
    /// الحي بعد آخر جمع، وما خُصص بعده.
    used: Cell<usize>,
    limit: Cell<usize>,
    cap: Cell<Option<Cap>>,
    /// يزيد عند كل صنف جديد وكل تغيير في صنف. ما حُفظ عن صنف يصلح ما بقي الرقم.
    shapes: Cell<u64>,
    /// يزيد عند كل [`Hold`].
    clock: Cell<u64>,
    /// ما وُلد قبل هذا الوقت لا يُحرَّر الآن.
    barrier: Cell<u64>,
    /// الدالة المدمجة القادمة تستدعيها الآلة لا دالة Rust.
    direct: Cell<bool>,
    /// الحماية التي كانت قبل الدالة المدمجة الحالية، إن كان لها أن ترفع حمايتها.
    behind: Cell<Option<u64>>,
    /// الحد الذي منع جمع مهملات كثيرة. نعيد المحاولة حين ننزل عنه.
    retry: Cell<u64>,
    /// الاستدعاء التالي لا يحتاج حماية جديدة.
    trusted: Cell<bool>,
    kept: RefCell<Vec<Value>>,
    runtimes: Cell<usize>,
    collections: Cell<u32>,
    longest: Cell<Duration>,
}

thread_local! {
    static HEAP: Cell<Option<&'static Heap>> = const { Cell::new(None) };
}

/// كومة هذا الخيط.
#[inline]
pub fn heap() -> &'static Heap {
    match HEAP.get() {
        Some(h) => h,
        None => first_use(),
    }
}

#[cold]
fn first_use() -> &'static Heap {
    let h: &'static Heap = Box::leak(Box::default());
    h.state.limit.set(FIRST_LIMIT);
    h.state.clock.set(1);
    HEAP.set(Some(h));
    h
}

impl Heap {
    #[inline]
    fn add<T: Trace>(&'static self, value: T) -> Gc<T> {
        self.charge(size_of::<Slot<T>>() + value.weight());
        let state = self.state.clock.get() << BIRTH | USED;
        let pool = T::pool(self);
        let reused = pool.free.borrow_mut().pop();
        if let Some(slot) = reused {
            slot.value.fill(value);
            slot.state.set(state);
            return Gc::at(slot);
        }
        let slot: &'static Slot<T> = Box::leak(Box::new(Slot {
            state: Cell::new(state),
            #[cfg(any(debug_assertions, feature = "gc-stress"))]
            generation: Cell::new(0),
            value,
        }));
        pool.all.borrow_mut().push(slot);
        Gc::at(slot)
    }

    /// كبر كائن موجود بهذا القدر.
    #[inline]
    pub fn charge(&self, bytes: usize) {
        let s = &self.state;
        let used = s.used.get() + bytes;
        s.used.set(used);
        if used >= s.limit.get() || cfg!(feature = "gc-stress") {
            s.wanted.set(true);
            // الحد التالي ضعف الحي، فما فوق ضعف السقف جاء دفعة واحدة ولا ينتظر جمعاً.
            self.check_cap(used / 2);
        }
    }

    #[inline(always)]
    pub fn shapes(&self) -> u64 {
        self.state.shapes.get()
    }

    pub(crate) fn reshaped(&self) {
        self.state.shapes.set(self.state.shapes.get() + 1);
    }

    /// لا يرجع `over` عادة: ينهي العملية، فلا يلتقطه البرنامج.
    pub fn set_cap(&self, bytes: usize, over: fn()) {
        self.state.cap.set(Some((bytes, over)));
    }

    fn check_cap(&self, live: usize) {
        if let Some((cap, over)) = self.state.cap.get() {
            if live > cap {
                over();
            }
        }
    }

    #[inline(always)]
    pub fn wanted(&self) -> bool {
        self.state.wanted.get()
    }

    /// يطلب جمعاً عند أقرب نقطة آمنة، ويستخدمه «نظام.اجمع()».
    pub fn request(&self) {
        self.state.wanted.set(true);
    }

    /// يحمي كل كائن موجود الآن إلى أن يُحذف الناتج.
    ///
    /// دالة Rust التي تستدعي شيفرة المستخدم تحمل قيماً لا يعرفها الجامع. لكنها معلّقة، فكل ما
    /// تحمله وُلد قبل الاستدعاء. لذلك يكفي ألا نحرر أثناءه إلا ما وُلد بعده.
    #[inline]
    pub fn hold(&'static self) -> Hold {
        let s = &self.state;
        s.trusted.set(false);
        s.clock.set(s.clock.get() + 1);
        Hold {
            heap: self,
            outer: s.barrier.replace(s.clock.get()),
        }
    }

    /// مثل [`Heap::hold`]، إلا إن تعهد المستدعي أن ما يحمله محمي بـ [`Each`].
    #[inline]
    pub fn hold_unless_trusted(&'static self) -> Option<Hold> {
        if self.state.trusted.replace(false) {
            return None;
        }
        Some(self.hold())
    }

    /// قبل دالة مدمجة تستدعيها الآلة مباشرة: ليس فوقها دالة Rust أخرى تحمل قيماً.
    #[inline]
    pub fn direct(&self) {
        self.state.direct.set(true);
    }

    /// حماية قيم دالة مدمجة. ينتهي معها حقها في [`Heap::step_aside`].
    #[inline]
    pub(crate) fn hold_native(&'static self) -> NativeHold {
        let s = &self.state;
        let direct = s.direct.replace(false);
        let outer = s.barrier.get();
        let hold = self.hold();
        s.behind.set(direct.then_some(outer));
        NativeHold(hold)
    }

    /// الدالة المدمجة ستكمل مولداً، ولا تحمل إلا `keep`. قد يعمل طويلاً، كحلقة الأحداث التي
    /// يعمل البرنامج كله داخل خطواتها، فنرفع الحماية العامة كي تُجمع المهملات القديمة أثناءه.
    pub fn step_aside(&'static self, keep: &[Value]) -> Aside {
        let s = &self.state;
        let kept = s.kept.borrow().len();
        let lowered = s.behind.take().map(|outer| {
            s.kept.borrow_mut().extend(keep);
            s.barrier.replace(outer)
        });
        self.trust(lowered.is_some());
        Aside {
            heap: self,
            lowered,
            kept,
        }
    }

    pub fn trust(&self, yes: bool) {
        self.state.trusted.set(yes);
    }

    pub fn trusted(&self) -> bool {
        self.state.trusted.replace(false)
    }

    /// قبل حلقة تستدعي شيفرة المستخدم مرات كثيرة.
    pub fn each(&'static self) -> Each {
        Each {
            kept: self.state.kept.borrow().len(),
            hold: self.hold(),
        }
    }

    pub(crate) fn opened(&'static self) {
        let s = &self.state;
        s.runtimes.set(s.runtimes.get() + 1);
        if s.runtimes.get() == 1 && self.objects() > 0 {
            // بقايا وقت تشغيل سابق في هذا الخيط.
            self.sweep();
        }
    }

    pub(crate) fn closed(&self) {
        let s = &self.state;
        s.runtimes.set(s.runtimes.get() - 1);
    }

    pub(crate) fn restart(&self) {
        self.state.barrier.set(0);
        self.state.retry.set(0);
        self.state.trusted.set(false);
        self.state.kept.borrow_mut().clear();
    }

    /// `roots` يعلّم الجذور كلها.
    #[cold]
    pub(crate) fn collect(&self, log: bool, roots: impl FnOnce(&mut Marker)) {
        let s = &self.state;
        s.wanted.set(false);
        // جذور وقت تشغيل آخر في هذا الخيط لا نعرفها.
        if s.runtimes.get() > 1 {
            s.limit.set(s.used.get() * 2);
            return;
        }
        let started = Instant::now();
        s.collections.set(s.collections.get().wrapping_add(1));
        let mut m = Marker {
            work: vec![],
            cycle: s.collections.get(),
            doubtful: 0,
            doubting: false,
        };
        roots(&mut m);
        m.values(s.kept.borrow().iter());
        m.drain();
        let barrier = s.barrier.get();
        if barrier > 0 {
            m.doubting = true;
            self.mark_older(barrier, &mut m);
            m.drain();
        }
        for slot in self.weaks.all.borrow().iter() {
            if slot.state.get() & MARKED != 0 {
                slot.value.forget_dead();
            }
        }
        let (live, freed) = self.sweep();
        s.used.set(live.bytes);
        self.check_cap(live.bytes);
        s.limit.set((live.bytes * 2).max(FIRST_LIMIT));
        let many = m.doubtful > (live.bytes / 2).max(FIRST_LIMIT / 4);
        s.retry.set(if many { barrier } else { 0 });
        let took = started.elapsed();
        s.longest.set(s.longest.get().max(took));
        if log {
            eprintln!(
                "جمع {}: استغرق {:.3} مللي ثانية، وحُرر {} كائن ({} بايت)، وبقي {} كائن ({} بايت)",
                m.cycle,
                took.as_secs_f64() * 1000.0,
                freed.objects,
                freed.bytes,
                live.objects,
                live.bytes
            );
        }
    }

    pub fn stats(&self) -> Stats {
        Stats {
            bytes: self.state.used.get(),
            objects: self.objects(),
            collections: self.state.collections.get(),
            longest: self.state.longest.get(),
        }
    }
}

/// حال الكومة الآن. ما لم يُجمع بعد محسوب فيها.
pub struct Stats {
    pub bytes: usize,
    pub objects: usize,
    pub collections: u32,
    pub longest: Duration,
}

// ───── الجذور المؤقتة ─────

/// ما وُلد قبله لا يُحرَّر حتى يُحذف.
#[must_use]
pub struct Hold {
    heap: &'static Heap,
    outer: u64,
}

impl Drop for Hold {
    #[inline]
    fn drop(&mut self) {
        let s = &self.heap.state;
        s.barrier.set(self.outer);
        if self.outer < s.retry.get() {
            // نقرّب الجمع التالي ولا نبدؤه فوراً، وإلا تكرر عند كل خروج من استدعاء متداخل.
            s.retry.set(0);
            let used = s.used.get();
            s.limit
                .set(s.limit.get().min(used + (used / 4).max(FIRST_LIMIT / 4)));
        }
    }
}

pub(crate) struct NativeHold(#[allow(dead_code)] Hold);

impl Drop for NativeHold {
    fn drop(&mut self) {
        self.0.heap.state.behind.set(None);
    }
}

/// يعيد الحماية التي رفعها [`Heap::step_aside`].
#[must_use]
pub struct Aside {
    heap: &'static Heap,
    lowered: Option<u64>,
    kept: usize,
}

impl Drop for Aside {
    fn drop(&mut self) {
        let s = &self.heap.state;
        s.trusted.set(false);
        if let Some(barrier) = self.lowered {
            s.barrier.set(barrier);
            s.kept.borrow_mut().truncate(self.kept);
        }
    }
}

/// حماية حلقة في دالة مدمجة تستدعي شيفرة المستخدم لكل عنصر.
///
/// [`Hold`] وحدها عند كل استدعاء آمنة، لكنها تُبقي مهملات كل الاستدعاءات السابقة. هنا نحمي ما
/// وُلد قبل الحلقة مرة واحدة، وعلى الحلقة أن تسجل بـ [`Each::keep`] ما تحمله من قيم وُلدت فيها،
/// أو تضعه فوراً في قائمة أُنشئت قبلها.
#[must_use]
pub struct Each {
    hold: Hold,
    kept: usize,
}

impl Each {
    pub fn keep(&self, v: Value) {
        self.hold.heap.state.kept.borrow_mut().push(v);
    }

    /// ينسى ما سُجّل في هذه الحلقة.
    pub fn forget(&self) {
        self.hold.heap.state.kept.borrow_mut().truncate(self.kept);
    }

    /// قبل كل استدعاء: كل ما نحمله محمي.
    pub fn ready(&self) {
        self.hold.heap.trust(true);
    }
}

impl Drop for Each {
    fn drop(&mut self) {
        self.forget();
        self.hold.heap.trust(false);
    }
}

/// هل نفحص المقابض المعلقة؟
#[cfg(test)]
pub const fn detects() -> bool {
    cfg!(any(debug_assertions, feature = "gc-stress"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::{GenObj, Saved};
    use crate::iter::{Iter, IterObj};
    use crate::value::*;
    use crate::Attrs;
    use dad_bytecode::{CodeObject, FuncInfo, FuncKind};
    use dad_span::{FileId, Span};
    use std::rc::Rc;

    fn collect(roots: &[Value]) {
        heap().collect(false, |m| m.values(roots));
    }

    fn alive(v: Value) -> bool {
        // الخانة تفقد وقت ميلادها عند تحريرها.
        let Value::Str(s) = v else { return false };
        s.slot.state.get() & USED != 0
    }

    fn class(attrs: Attrs, mro: Vec<Gc<Class>>) -> Gc<Class> {
        let info = ClassInfo {
            name: "صنف".into(),
            mro,
            layout: Layout::Object,
            builtin: false,
            make: None,
            doc: None,
        };
        Class::new(info, attrs)
    }

    fn named(v: Value) -> Attrs {
        [(dad_span::Interner::new().intern("أ"), v)]
            .into_iter()
            .collect()
    }

    fn function(owner: Option<Gc<Class>>, body: Body) -> Value {
        Value::function(Function {
            name: "د".into(),
            info: Rc::new(FuncInfo {
                name: None,
                kind: FuncKind::Normal,
                flow: dad_bytecode::Flow::Normal,
                params: vec![],
                head: dad_span::Span::new(dad_span::FileId(0), 0, 0),
                doc: None,
                ..FuncInfo::default()
            }),
            module: dad_ast::ModuleId(0),
            owner,
            body,
        })
    }

    /// كل نوع يحمل قيمة، بكل طريقة يحملها بها.
    fn holders(v: Value) -> Vec<(&'static str, Value)> {
        let list = |v| Shared::new(vec![v]);
        let key = Key {
            hash: 1,
            value: v,
            custom: false,
        };
        let empty = class(Attrs::default(), vec![]);
        let tree = |scope| {
            let decl = dad_ast::FuncDecl {
                name: None,
                decorators: vec![],
                is_async: false,
                generator: false,
                in_class: false,
                doc: None,
                head: dad_span::Span::new(dad_span::FileId(0), 0, 0),
                params: vec![],
                ret: None,
                body: dad_ast::Block::new(vec![]),
            };
            Body::Tree(Rc::new(decl), Some(scope))
        };
        let scope = |v| {
            let s = Scope::new(1, None);
            s.slots.borrow_mut()[0] = v;
            s
        };
        let instance = Instance::new(empty, None);
        instance.fields.replace(named(v));
        let iter = |it| Value::Iter(IterObj::new(it));
        let dict = |k: Key, v| Shared::new([(k, v)].into_iter().collect::<Map>());
        let one = || Key {
            hash: 2,
            value: Value::Int(1),
            custom: false,
        };
        let Value::Tuple(tuple) = Value::tuple(vec![v]) else {
            unreachable!()
        };
        let Value::Str(text) = v else { unreachable!() };
        let source = |v| IterObj::new(Iter::User(v));
        let other = || source(Value::Null);
        let error = |v| {
            let d = dad_diagnostics::Diagnostic::error(dad_diagnostics::ErrorCode::USER_ERROR, "");
            Box::<crate::Raise>::from(d).with("أ", v)
        };
        let info = FuncInfo {
            name: None,
            kind: FuncKind::Normal,
            flow: dad_bytecode::Flow::Generator,
            params: vec![],
            head: Span::new(FileId(0), 0, 0),
            doc: None,
            ..FuncInfo::default()
        };
        let object = CodeObject {
            name: String::new(),
            code: vec![],
            constants: vec![],
            names: vec![],
            info: info.clone(),
            num_locals: 0,
            local_names: vec![],
            upvalues: vec![],
            lines: Default::default(),
            exceptions: vec![],
            max_stack: 0,
            body_start: 0,
            functions: vec![],
            sites: vec![],
            classes: vec![],
            imports: vec![],
            import_names: vec![],
            pauses: vec![],
        };
        let code = || Code {
            name: "م".into(),
            info: Rc::new(info.clone()),
            instrs: vec![],
            places: vec![],
            spans: vec![],
            constants: vec![],
            functions: vec![],
            upvalues: vec![],
            num_locals: 0,
            body_start: 0,
            simple: true,
            required: 0,
            most: 0,
            object: object.clone(),
            cached: vec![],
            caches: Box::default(),
            seen: Cell::new(0),
        };
        let generator = |fill: &dyn Fn(&mut Saved)| {
            let mut saved = Saved::default();
            fill(&mut saved);
            let Value::Function(f) = function(None, tree(scope(Value::Null))) else {
                unreachable!()
            };
            iter(Iter::Generator(GenObj::new(
                Rc::new(code()),
                f,
                dad_ast::ModuleId(0),
                saved,
            )))
        };
        vec![
            ("قائمة", Value::List(list(v))),
            ("صف", Value::tuple(vec![v])),
            ("قيمة في قاموس", Value::Dict(dict(one(), v))),
            (
                "مفتاح في قاموس",
                Value::Dict(dict(key.clone(), Value::Null)),
            ),
            (
                "مجموعة",
                Value::Set(Shared::new([key.clone()].into_iter().collect())),
            ),
            ("كائن دالة مربوطة", Value::bound(v, Value::Null)),
            ("دالة مربوطة", Value::bound(Value::Null, v)),
            ("خاصية صنف", Value::Class(class(named(v), vec![]))),
            (
                "أصل الصنف",
                Value::Class(class(Attrs::default(), vec![class(named(v), vec![])])),
            ),
            ("حقل كائن", Value::Instance(Gc::new(instance))),
            (
                "داخل كائن",
                Value::Instance(Gc::new(Instance::new(empty, Some(Value::List(list(v)))))),
            ),
            (
                "صنف كائن",
                Value::Instance(Gc::new(Instance::new(class(named(v), vec![]), None))),
            ),
            (
                "صنف دالة",
                function(Some(class(named(v), vec![])), tree(scope(Value::Null))),
            ),
            ("نطاق دالة", function(None, tree(scope(v)))),
            (
                "نطاق محيط",
                function(None, tree(Scope::new(0, Some(scope(v))))),
            ),
            ("مكرر نص", iter(Iter::Str(text, 0))),
            ("مكرر صف", iter(Iter::Tuple(tuple, 0))),
            ("مكرر قائمة", iter(Iter::List(list(v), 0, false))),
            (
                "مكرر قاموس",
                iter(Iter::Dict(dict(key.clone(), v), 0, false)),
            ),
            (
                "مكرر مجموعة",
                iter(Iter::Set(
                    Shared::new([key].into_iter().collect()),
                    0,
                    false,
                )),
            ),
            ("مكرر مكرر", iter(Iter::Shared(IterObj::new(Iter::User(v))))),
            ("مكرر كائن", iter(Iter::User(v))),
            ("دالة خريطة", iter(Iter::Map(v, other()))),
            ("مصدر خريطة", iter(Iter::Map(Value::Null, source(v)))),
            (
                "دالة مصفّاة",
                iter(Iter::Filter(v, Span::new(FileId(0), 0, 0), other())),
            ),
            (
                "مصدر مصفّاة",
                iter(Iter::Filter(
                    Value::Null,
                    Span::new(FileId(0), 0, 0),
                    source(v),
                )),
            ),
            ("ادمج", iter(Iter::Zip([other(), source(v)].into()))),
            ("مرقّمة", iter(Iter::Numbered(source(v), 0))),
            ("خانة مولد", generator(&|s| s.values.push(v))),
            (
                "متغير ملتقط من مولد",
                generator(&|s| s.open.push((0, Gc::new(Cell::new(Up::Closed(v)))))),
            ),
            ("خطأ معلق في مولد", generator(&|s| s.pending.push(error(v)))),
            (
                "خطأ يعالجه مولد",
                generator(&|s| {
                    let i = Instance::new(empty, None);
                    i.fields.replace(named(v));
                    s.handling = Some(Gc::new(i));
                }),
            ),
            ("حلقة في مولد", generator(&|s| s.locked.push(source(v)))),
        ]
    }

    #[test]
    fn every_type_keeps_what_it_holds() {
        let count = holders(Value::text("عد")).len();
        for i in 0..count {
            let v = Value::text("ابن");
            let (name, holder) = holders(v)[i];
            collect(&[holder]);
            assert!(alive(v), "{name} لا يزور ما بداخله");
            collect(&[]);
            assert!(!alive(v), "{name} حُرر وبقي ما بداخله");
            assert_eq!(heap().objects(), 0, "{name}");
        }
    }

    #[test]
    fn upvalues_keep_only_closed_values() {
        let v = Value::text("ابن");
        let up: Gc<Upvalue> = Gc::new(Cell::new(Up::Closed(v)));
        heap().collect(false, |m| m.mark(up));
        assert!(alive(v));
        up.set(Up::Open(0)); // القيمة الآن على المكدس، وهو ليس من جذور هذا الاختبار
        heap().collect(false, |m| m.mark(up));
        assert!(!alive(v));
    }

    #[test]
    fn weak_references_do_not_keep() {
        let list = Value::list(vec![]);
        let weak = Weak::new(list);
        collect(&[Value::Weak(weak), list]);
        assert!(weak.get().is_some());
        collect(&[Value::Weak(weak)]);
        assert!(weak.get().is_none());
    }

    #[test]
    fn long_chains_do_not_overflow_the_stack() {
        let mut v = Value::Null;
        for _ in 0..200_000 {
            v = Value::list(vec![v]);
        }
        collect(&[v]);
        assert_eq!(heap().objects(), 200_000);
        collect(&[]);
        assert_eq!(heap().objects(), 0);
        // والخانات الفارغة يُعاد استعمالها.
        let slots = heap().lists.all.borrow().len();
        Value::list(vec![]);
        assert_eq!(heap().lists.all.borrow().len(), slots);
    }

    #[test]
    fn hold_protects_only_what_is_older() {
        let old = Value::text("قديم");
        let hold = heap().hold();
        let new = Value::text("جديد");
        collect(&[]);
        assert!(alive(old) && !alive(new));
        drop(hold);
        collect(&[]);
        assert!(!alive(old));
    }

    #[test]
    fn each_protects_what_it_was_told() {
        let old = Value::text("قديم");
        let each = heap().each();
        let (kept, lost) = (Value::text("مسجل"), Value::text("منسي"));
        each.keep(kept);
        collect(&[]);
        assert!(alive(old) && alive(kept) && !alive(lost));
        drop(each);
        collect(&[]);
        assert!(!alive(old) && !alive(kept));
    }

    #[test]
    #[cfg(any(debug_assertions, feature = "gc-stress"))]
    #[should_panic(expected = "مقبض معلّق")]
    fn dangling_handles_are_caught() {
        let list = Value::list(vec![]);
        collect(&[]);
        let _again = Value::list(vec![]);
        if let Value::List(l) = list {
            l.object();
        }
    }

    #[test]
    fn growth_counts() {
        let list = Shared::new(vec![]);
        let before = heap().stats().bytes;
        for _ in 0..1000 {
            list.grow(|l| l.push(Value::Null));
        }
        assert!(heap().stats().bytes - before >= 1000 * size_of::<Value>());
    }
}
