pub use crate::fields::Attrs;
use crate::generator::generator;
pub use crate::heap::Gc;
use crate::heap::{Heap, Marker, Pool, Trace};
use crate::iter::IterObj;
use crate::number::{format_float, western_to};
use crate::raise::ErrorInfo;
use crate::text::DadStr;
use crate::{Eval, Runtime};
use dad_ast::{FuncDecl, ModuleId};
use dad_bytecode::{ArgSite, CodeObject, Op, UpvalueDesc};
pub use dad_bytecode::{FuncInfo, FuncKind};
use dad_span::{Span, Symbol};
use indexmap::{IndexMap, IndexSet};
use num_bigint::BigInt;
use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;

/// قيمة وقت التشغيل. الصغيرة مباشرة، والكبيرة مقبض إلى الكومة، فالنسخ نقل ١٦ بايتاً فقط.
#[derive(Clone, Copy)]
pub enum Value {
    /// خانة لم تُعرَّف بعد. لا يراها البرنامج أبداً.
    Unset,
    Null,
    Bool(bool),
    Int(i64),
    /// خارج نطاق i64 دائماً، فلكل عدد تمثيل واحد.
    BigInt(Gc<Big>),
    Float(f64),
    Str(Gc<Str>),
    /// محتوى خام: ملف ثنائي، أو جزء من طلب.
    Bytes(Gc<Blob>),
    Range(Gc<Cell<Range>>),
    List(Gc<ListObj>),
    Tuple(Gc<Tuple>),
    Dict(Gc<DictObj>),
    Set(Gc<SetObj>),
    Function(Gc<Func>),
    Native(&'static NativeFn),
    /// دالة مربوطة بكائنها: ق.أضف
    Bound(Gc<Cell<Bound>>),
    Class(Gc<Class>),
    Instance(Gc<Instance>),
    Module(ModuleId),
    Iter(Gc<IterObj>),
    /// مرجع لا يمنع تحرير ما يشير إليه.
    Weak(Gc<Weak>),
    /// مورد من Rust: ملف مفتوح، أو اتصال. وحدات المكتبة وحدها تعرف ما فيه.
    Handle(Gc<Handle>),
}

/// مجموعة قابلة للتغيير. `locks` عدد الحلقات التي تمر عليها الآن، وعندها لا يتغير عدد عناصرها.
pub struct Shared<T> {
    pub data: RefCell<T>,
    pub locks: Cell<u32>,
}

impl<T> Shared<T>
where
    Shared<T>: Trace,
{
    pub fn new(data: T) -> Gc<Self> {
        Gc::new(Shared {
            data: RefCell::new(data),
            locks: Cell::new(0),
        })
    }

    /// تغيير قد يزيد حجم المجموعة، فتعرف به الكومة. لا يستدعي `f` شيفرة المستخدم.
    #[inline]
    pub fn grow<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let before = self.weight();
        let r = f(&mut self.data.borrow_mut());
        let after = self.weight();
        if after > before {
            crate::heap::heap().charge(after - before);
        }
        r
    }
}

/// محتوى لا يتغير بعد إنشائه.
pub struct Fixed<T>(RefCell<T>);

impl<T> Fixed<T> {
    #[inline(always)]
    pub fn get(&self) -> Ref<'_, T> {
        self.0.borrow()
    }
}

pub type Str = Fixed<DadStr>;
pub type Big = Fixed<BigInt>;
pub type Blob = Fixed<Vec<u8>>;
pub type Tuple = Fixed<Vec<Value>>;
pub type Func = Fixed<Function>;

impl Gc<Str> {
    #[inline]
    pub fn as_str(self) -> Ref<'static, str> {
        Ref::map(self.object().get(), DadStr::as_str)
    }
}

pub type Map = IndexMap<Key, Value, BuildHasherDefault<Ready>>;
pub type KeySet = IndexSet<Key, BuildHasherDefault<Ready>>;
pub type ListObj = Shared<Vec<Value>>;
pub type DictObj = Shared<Map>;
pub type SetObj = Shared<KeySet>;

/// مفتاح قاموس أو عنصر مجموعة، مع تجزئته المحسوبة مرة واحدة.
#[derive(Clone)]
pub struct Key {
    pub hash: u64,
    pub value: Value,
    /// فيه كائن يعرّف `عامل ==`، فالمساواة تحتاج استدعاء شيفرة المستخدم.
    pub custom: bool,
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        self.hash == other.hash && same(&self.value, &other.value)
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.hash);
    }
}

/// التجزئة جاهزة في المفتاح، فلا نحسبها من جديد.
#[derive(Default)]
pub struct Ready(u64);

impl Hasher for Ready {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {}
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// تجزئة سريعة تأخذ ٨ بايتات في كل خطوة. لا تقاوم مدخلات اختيرت لتتصادم.
#[derive(Default)]
pub struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        // نخلط البتات العليا بالدنيا، فالجداول تستعمل الطرفين.
        let h = self.0 ^ (self.0 >> 32);
        let h = h.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^ (h >> 29)
    }
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        self.write_u64(u64::from_le_bytes(last));
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(23) ^ n).wrapping_mul(0xF135_7AEA_2E62_A9C5);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

/// تطابق بلا شيفرة المستخدم: الأعداد والنصوص بقيمتها، وما يتغير بهويته.
pub fn same(a: &Value, b: &Value) -> bool {
    use Value::*;
    match (*a, *b) {
        (Unset, Unset) | (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Str(a), Str(b)) => a.same(b) || *a.as_str() == *b.as_str(),
        (Bytes(a), Bytes(b)) => a.same(b) || *a.get() == *b.get(),
        (Range(a), Range(b)) => a.get() == b.get(),
        (List(a), List(b)) => a.same(b),
        (Tuple(a), Tuple(b)) => {
            let (x, y) = (a.get(), b.get());
            a.same(b) || (x.len() == y.len() && x.iter().zip(&*y).all(|(a, b)| same(a, b)))
        }
        (Dict(a), Dict(b)) => a.same(b),
        (Set(a), Set(b)) => a.same(b),
        (Function(a), Function(b)) => a.same(b),
        (Native(a), Native(b)) => std::ptr::eq(a, b),
        (Bound(a), Bound(b)) => {
            let (a, b) = (a.get(), b.get());
            same(&a.this, &b.this) && same(&a.func, &b.func)
        }
        (Class(a), Class(b)) => a.same(b),
        (Instance(a), Instance(b)) => a.same(b),
        (Module(a), Module(b)) => a == b,
        (Iter(a), Iter(b)) => a.same(b),
        (Weak(a), Weak(b)) => a.same(b),
        (Handle(a), Handle(b)) => a.same(b) || a.alike(b.object()),
        (Float(a), Float(b)) if a.is_nan() && b.is_nan() => true,
        _ => crate::ops::compare_numbers(a, b) == Some(std::cmp::Ordering::Equal),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: i64,
    pub end: i64,
    /// لا تساوي صفراً أبداً.
    pub step: i64,
}

impl Range {
    #[allow(clippy::len_without_is_empty)] // لا أحد يحتاجها
    pub fn len(self) -> u64 {
        let (lo, hi) = if self.step > 0 {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        };
        if lo >= hi {
            return 0;
        }
        (hi.abs_diff(lo) - 1) / self.step.unsigned_abs() + 1
    }

    pub fn contains(self, n: i64) -> bool {
        let inside = if self.step > 0 {
            self.start <= n && n < self.end
        } else {
            self.end < n && n <= self.start
        };
        inside && (i128::from(n) - i128::from(self.start)) % i128::from(self.step) == 0
    }

    /// العنصر رقم `i`، و`i` ضمن الطول.
    pub fn nth(self, i: u64) -> i64 {
        (i128::from(self.start) + i128::from(self.step) * i128::from(i)) as i64
    }
}

/// نطاق المفسّر الشجري. يبقى حياً ما دامت دالة تستخدمه.
pub struct Scope {
    pub slots: RefCell<Vec<Value>>,
    pub parent: Cell<Option<Gc<Scope>>>,
}

impl Scope {
    pub fn new(size: usize, parent: Option<Gc<Scope>>) -> Gc<Scope> {
        Gc::new(Scope {
            slots: RefCell::new(vec![Value::Unset; size]),
            parent: Cell::new(parent),
        })
    }
}

/// دالة كتبها المستخدم.
pub struct Function {
    /// كما يظهر في سلسلة الاستدعاء، مثل «نقطة.بناء».
    pub name: Rc<str>,
    pub info: Rc<FuncInfo>,
    pub module: ModuleId,
    /// الصنف الذي كُتبت داخله، ومنه يعرف «الأصل» أين يبحث.
    pub owner: Option<Gc<Class>>,
    pub body: Body,
}

/// ما ينفذه كل محرك.
pub enum Body {
    /// للمفسّر الشجري: التعريف، والنطاق الذي عُرّفت فيه.
    Tree(Rc<FuncDecl>, Option<Gc<Scope>>),
    /// للآلة الافتراضية: الشيفرة، والمتغيرات الملتقطة.
    Code(Rc<Code>, Vec<Gc<Upvalue>>),
}

/// متغير التقطته دالة داخلية.
pub type Upvalue = Cell<Up>;

#[derive(Clone, Copy)]
pub enum Up {
    /// ما زال في مكانه على مكدس الآلة.
    Open(usize),
    /// انتهت كتلته، فصارت قيمته هنا.
    Closed(Value),
}

/// كائن شيفرة جاهز للتنفيذ: التعليمات مفكوكة، والقفزات أرقام تعليمات، والثوابت قيم.
pub struct Code {
    pub name: Rc<str>,
    pub info: Rc<FuncInfo>,
    pub instrs: Vec<Instr>,
    /// لكل تعليمة: أول أماكنها في `spans`.
    pub places: Vec<u32>,
    pub spans: Vec<Span>,
    pub constants: Vec<Value>,
    pub functions: Vec<Rc<Code>>,
    pub upvalues: Vec<UpvalueDesc>,
    pub num_locals: usize,
    /// أول تعليمة بعد حساب القيم الافتراضية.
    pub body_start: usize,
    /// كل المعاملات عادية، فتصبح القيم على المكدس خاناتها مباشرة.
    pub simple: bool,
    /// أقل عدد قيم يكفي، إن كانت بقية المعاملات لها قيم افتراضية.
    pub required: usize,
    /// عدد المعاملات.
    pub most: usize,
    /// العناوين فيه أرقام تعليمات، لا بايتات.
    pub object: CodeObject,
    /// لكل تعليمة خاصية مكانها في `caches`. ليس في [`Instr`] لأن ذلك أبطأ كل الحلقات ٣٪.
    pub cached: Vec<u32>,
    pub caches: Box<[AttrCache]>,
    /// رقم آخر جمع زار ثوابته.
    pub seen: Cell<u32>,
}

#[derive(Clone, Copy)]
pub struct Instr {
    pub op: Op,
    pub arg: u32,
}

/// ما وجدته تعليمة خاصية آخر مرة. تخمين يُتحقق منه قبل استعماله، فلا يغير ناتجاً.
///
/// المقبضان هنا ليسا جذرين للجامع، ولا يُقرآن إلا بعد المطابقة: إن حُرر الصنف فلا كائن حياً منه،
/// وإن أُعيد استعمال خانته لصنف آخر تغيّر [`Heap::shapes`].
pub struct AttrCache {
    /// مكان الحقل في الكائن.
    pub place: Cell<u32>,
    /// الصنف، والرقم الذي حُفظ عنده.
    class: Cell<(usize, u64)>,
    /// الاسم، والدالة التي في الصنف به.
    method: Cell<Option<(Symbol, Value)>>,
}

impl Default for AttrCache {
    fn default() -> Self {
        AttrCache {
            place: Cell::new(0),
            class: Cell::new((0, 0)),
            method: Cell::new(None),
        }
    }
}

impl AttrCache {
    /// هل حقول كائنات الصنف تُقرأ مباشرة، بلا @خاصية؟
    #[inline(always)]
    pub fn plain(&self, class: Gc<Class>) -> bool {
        let now = (class.address(), crate::heap::heap().shapes());
        if self.class.get() == now {
            return true;
        }
        if class.has_computed() {
            return false;
        }
        self.class.set(now);
        self.method.set(None);
        true
    }

    /// دالة عادية من الصنف بهذا الاسم. تُستدعى بعد [`AttrCache::plain`] للصنف نفسه.
    #[inline(always)]
    pub fn method(&self, class: Gc<Class>, name: Symbol) -> Option<Value> {
        match self.method.get() {
            Some((n, v)) if n == name => return Some(v),
            _ => {}
        }
        let v = class.find(name)?;
        let Value::Function(f) = v else { return None };
        if f.get().info.kind != FuncKind::Normal {
            return None;
        }
        self.method.set(Some((name, v)));
        Some(v)
    }
}

#[derive(Clone, Copy)]
pub struct Bound {
    pub this: Value,
    pub func: Value,
}

pub type Named = (Symbol, Value, Span);

/// قيم الاستدعاء بعد حسابها، ومكان كل منها.
#[derive(Clone)]
pub struct Args<'a> {
    pub span: Span,
    /// ما قبل القوس.
    pub name: Span,
    /// الكائن الذي قبل النقطة، للدوال الملحقة.
    pub this: Value,
    pub positional: &'a [Value],
    pub spans: Spans<'a>,
    pub named: &'a [Named],
}

/// أماكن القيم. لا نحتاجها إلا لرسائل الأخطاء، فلا ننسخها عند كل استدعاء.
#[derive(Clone, Copy)]
pub enum Spans<'a> {
    /// كلها في مكان واحد.
    One(Span),
    Each(&'a [Span]),
    Site(&'a [ArgSite]),
}

impl<'a> Args<'a> {
    /// استدعاء من داخل وقت التشغيل نفسه.
    pub fn inner(span: Span, values: &'a [Value]) -> Args<'a> {
        Args {
            span,
            name: span,
            this: Value::Unset,
            positional: values,
            spans: Spans::One(span),
            named: &[],
        }
    }

    pub fn get(&self, i: usize) -> Option<&'a Value> {
        self.positional.get(i)
    }

    pub fn at(&self, i: usize) -> Span {
        if i >= self.positional.len() {
            return self.span;
        }
        match self.spans {
            Spans::One(s) => s,
            Spans::Each(all) => all.get(i).copied().unwrap_or(self.span),
            Spans::Site(all) => all.get(i).map_or(self.span, |a| a.span),
        }
    }

    pub fn each(&self) -> impl Iterator<Item = (&'a Value, Span)> + '_ {
        let all = self.positional.iter().enumerate();
        all.map(|(i, v)| (v, self.at(i)))
    }

    /// مكان ما أُعطي للمعامل رقم `i` واسمه `name`.
    pub fn place(&self, i: usize, name: Symbol) -> Span {
        let this = usize::from(!matches!(self.this, Value::Unset));
        let named = self.named.iter().find(|(n, ..)| *n == name);
        match (named, i.checked_sub(this)) {
            (Some((.., at)), _) => *at,
            (None, Some(i)) => self.at(i),
            (None, None) => self.name,
        }
    }

    /// قائمة.أضف(ق، ١): الكائن أول قيمة.
    pub fn shift(&mut self) {
        let Some((first, rest)) = self.positional.split_first() else {
            return;
        };
        self.this = *first;
        self.positional = rest;
        self.spans = match self.spans {
            Spans::Each([_, rest @ ..]) => Spans::Each(rest),
            Spans::Site([_, rest @ ..]) => Spans::Site(rest),
            all => all,
        };
    }

    /// أول قيمة أُعطيت، وهي «ذات» في دوال الأصناف.
    pub fn first(&self) -> Option<&Value> {
        match &self.this {
            Value::Unset => self.positional.first(),
            v => Some(v),
        }
    }
}

/// دالة مدمجة مكتوبة بـ Rust.
pub struct NativeFn {
    pub name: &'static str,
    pub min: usize,
    /// None يعني بلا حد أعلى.
    pub max: Option<usize>,
    /// أسماء المعاملات المسماة التي تقبلها، بشكلها المطبَّع.
    pub named: &'static [&'static str],
    pub func: fn(&mut Runtime, &Args) -> Eval<Value>,
    /// مثال استعمال يظهر في رسائل الخطأ وفي مساعدة().
    pub example: &'static str,
    /// شرحها لمساعدة() وموقع التوثيق، ورأسها. فارغان للدوال الملحقة بالأنواع.
    pub doc: &'static str,
    pub head: &'static str,
    /// دالة ملحقة تأخذ الكائن الذي قبل النقطة.
    pub method: bool,
}

/// ما يحمله كائن الصنف في داخله.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// حقول فقط.
    Object,
    List,
    Dict,
    Set,
    Error,
    /// نوع مدمج لا يُورَث، مثل صحيح ونص.
    Closed,
}

pub struct Class {
    info: RefCell<ClassInfo>,
    pub attrs: RefCell<Attrs>,
    /// هل عُرّفت فيه @خاصية؟ إن خلا منها هو وأصوله فحقول الكائن تُقرأ مباشرة.
    computes: Cell<bool>,
}

/// ما لا يتغير في الصنف بعد تعريفه.
pub struct ClassInfo {
    pub name: String,
    /// الأصول، الأقرب أولاً. فيها كل ما يلزم لإضافة الوراثة المتعددة لاحقاً.
    pub mro: Vec<Gc<Class>>,
    pub layout: Layout,
    pub builtin: bool,
    /// منشئ الأنواع المدمجة.
    pub make: Option<&'static NativeFn>,
    pub doc: Option<String>,
}

impl Class {
    pub fn new(info: ClassInfo, attrs: Attrs) -> Gc<Class> {
        crate::heap::heap().reshaped();
        Gc::new(Class {
            info: RefCell::new(info),
            attrs: RefCell::new(attrs),
            computes: Cell::new(false),
        })
    }

    pub fn put(&self, name: Symbol, v: Value) {
        if let Value::Function(f) = &v {
            if f.get().info.kind == FuncKind::Property {
                self.computes.set(true);
            }
        }
        crate::heap::heap().reshaped();
        self.attrs.borrow_mut().insert(name, v);
    }

    pub fn has_computed(&self) -> bool {
        self.computes.get() || self.info.borrow().mro.iter().any(|c| c.computes.get())
    }

    pub fn find(&self, name: Symbol) -> Option<Value> {
        self.find_owner(name).map(|(v, _)| v)
    }

    /// الخاصية، وهل جاءت من صنف كتبه المستخدم.
    pub fn find_owner(&self, name: Symbol) -> Option<(Value, bool)> {
        let info = self.info.borrow();
        if let Some(v) = self.attrs.borrow().get(name) {
            return Some((*v, !info.builtin));
        }
        info.mro.iter().find_map(|c| {
            let v = *c.attrs.borrow().get(name)?;
            Some((v, !c.info.borrow().builtin))
        })
    }
}

impl Gc<Class> {
    #[inline]
    pub fn info(self) -> Ref<'static, ClassInfo> {
        self.object().info.borrow()
    }

    pub fn is_a(self, other: Gc<Class>) -> bool {
        self.same(other) || self.info().mro.iter().any(|c| c.same(other))
    }
}

pub struct Instance {
    class: Cell<Gc<Class>>,
    pub fields: RefCell<Attrs>,
    /// القائمة أو القاموس أو المجموعة، لصنف يرث واحداً منها.
    inner: Cell<Option<Value>>,
    /// للاستثناءات فقط.
    pub error: RefCell<Option<Box<ErrorInfo>>>,
}

impl Instance {
    pub fn new(class: Gc<Class>, inner: Option<Value>) -> Instance {
        Instance {
            class: Cell::new(class),
            fields: RefCell::default(),
            inner: Cell::new(inner),
            error: RefCell::default(),
        }
    }

    #[inline]
    pub fn class(&self) -> Gc<Class> {
        self.class.get()
    }

    #[inline]
    pub fn inner(&self) -> Option<Value> {
        self.inner.get()
    }

    pub fn is_error(&self) -> bool {
        self.error.borrow().is_some()
    }

    /// حقل جديد أو قيمة جديدة لحقل موجود.
    pub fn put(&self, name: Symbol, v: Value) {
        let mut fields = self.fields.borrow_mut();
        let before = fields.weight();
        fields.insert(name, v);
        let after = fields.weight();
        if after > before {
            crate::heap::heap().charge(after - before);
        }
    }
}

/// مرجع ضعيف. فارغ بعد تحرير ما كان يشير إليه.
pub struct Weak(Cell<Option<Value>>);

impl Weak {
    pub fn new(v: Value) -> Gc<Weak> {
        Gc::new(Weak(Cell::new(Some(v))))
    }

    pub fn get(&self) -> Option<Value> {
        self.0.get()
    }

    pub(crate) fn forget_dead(&self) {
        if self.0.get().is_some_and(|v| !v.reached()) {
            self.0.set(None);
        }
    }
}

/// ما تحفظه وحدة من المكتبة بين استدعاء وآخر. لا قيم فيه، فلا يحتاج تتبعاً.
///
/// يُغلق ما فيه عند تحرير المقبض، لكن متى؟ لا أحد يعلم. فعلى المكتبة أن تغلقه بنفسها.
pub struct Handle {
    kind: Cell<&'static str>,
    /// رقم ما يشير إليه، حين قد يشير إليه أكثر من مقبض. وإلا صفر.
    id: Cell<u64>,
    pub data: RefCell<Option<Box<dyn std::any::Any>>>,
}

impl Handle {
    pub fn holding<T: 'static>(kind: &'static str, data: T) -> Value {
        Handle::known(kind, 0, data)
    }

    pub fn known<T: 'static>(kind: &'static str, id: u64, data: T) -> Value {
        Value::Handle(Gc::new(Handle {
            kind: Cell::new(kind),
            id: Cell::new(id),
            data: RefCell::new(Some(Box::new(data))),
        }))
    }

    pub fn kind(&self) -> &'static str {
        self.kind.get()
    }

    pub fn id(&self) -> u64 {
        self.id.get()
    }

    fn alike(&self, other: &Handle) -> bool {
        self.id() != 0 && self.id() == other.id() && self.kind() == other.kind()
    }

    /// يعمل على ما فيه. None إن كان من نوع آخر، أو أُغلق.
    pub fn with<T: 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.data.borrow_mut().as_mut()?.downcast_mut::<T>().map(f)
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.type_name())
    }
}

impl Value {
    pub fn text(s: impl Into<Box<str>>) -> Value {
        Value::Str(Gc::new(Fixed(RefCell::new(DadStr::new(s)))))
    }

    /// جمع نصين، بلا نسخ الأول في كل مرة إن كان طويلاً.
    pub fn joined(a: &DadStr, b: &str) -> Value {
        Value::Str(Gc::new(Fixed(RefCell::new(a.joined(b)))))
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Shared::new(items))
    }

    pub fn tuple(items: Vec<Value>) -> Value {
        Value::Tuple(Gc::new(Fixed(RefCell::new(items))))
    }

    pub fn big(n: BigInt) -> Value {
        Value::BigInt(Gc::new(Fixed(RefCell::new(n))))
    }

    pub fn bytes(b: Vec<u8>) -> Value {
        Value::Bytes(Gc::new(Fixed(RefCell::new(b))))
    }

    pub fn range(r: Range) -> Value {
        Value::Range(Gc::new(Cell::new(r)))
    }

    pub fn function(f: Function) -> Value {
        Value::Function(Gc::new(Fixed(RefCell::new(f))))
    }

    pub fn bound(this: Value, func: Value) -> Value {
        Value::Bound(Gc::new(Cell::new(Bound { this, func })))
    }

    pub fn is_text(&self, s: &str) -> bool {
        self.as_str().is_some_and(|x| *x == *s)
    }

    pub fn as_str(&self) -> Option<Ref<'static, str>> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// القيمة المدمجة داخل كائن يرث نوعاً مدمجاً، أو القيمة نفسها.
    pub fn base(&self) -> Value {
        match self {
            Value::Instance(i) => i.inner().unwrap_or(*self),
            _ => *self,
        }
    }

    /// اسم النوع كما يعرضه نوع().
    pub fn type_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Value::Unset | Value::Null => "عدم",
            Value::Bool(_) => "منطقي",
            Value::Int(_) | Value::BigInt(_) => "صحيح",
            Value::Float(_) => "عشري",
            Value::Str(_) => "نص",
            Value::Bytes(_) => "بايتات",
            Value::Range(_) => "مدى",
            Value::List(_) => "قائمة",
            Value::Tuple(_) => "صف",
            Value::Dict(_) => "قاموس",
            Value::Set(_) => "مجموعة",
            Value::Function(_) | Value::Native(_) | Value::Bound(_) => "دالة",
            Value::Class(_) => "صنف",
            Value::Module(_) => "وحدة",
            Value::Iter(_) => match generator(self) {
                Some(g) if g.is_async() => "عملية",
                Some(_) => "مولد",
                None => "مكرر",
            },
            Value::Weak(_) => "مرجع_ضعيف",
            Value::Handle(h) if h.kind() == crate::FOREIGN => crate::FOREIGN,
            Value::Handle(_) => "مقبض",
            Value::Instance(i) => return Cow::Owned(i.class().info().name.clone()),
        })
    }

    /// وصف النوع داخل جملة في رسالة خطأ.
    pub fn described(&self) -> Cow<'static, str> {
        match self {
            Value::Bool(_) => "قيمة منطقية".into(),
            Value::Int(_) | Value::BigInt(_) => "عدد صحيح".into(),
            Value::Float(_) => "عدد عشري".into(),
            Value::Instance(i) => format!("كائن من الصنف «{}»", i.class().info().name).into(),
            _ => self.type_name(),
        }
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::BigInt(_) | Value::Float(_))
    }

    /// شكل القيم البسيطة التي لا تحتوي غيرها ولا تستدعي شيفرة المستخدم.
    pub fn simple(&self, western: bool) -> Option<String> {
        Some(match self {
            Value::Unset | Value::Null => "عدم".into(),
            Value::Bool(true) => "صح".into(),
            Value::Bool(false) => "خطأ".into(),
            Value::Int(n) => western_to(n.to_string(), western),
            Value::BigInt(n) => western_to(n.get().to_string(), western),
            Value::Float(v) => western_to(format_float(*v), western),
            Value::Bytes(b) => crate::bytes::shown(&b.get(), western),
            Value::Range(r) => {
                let r = r.get();
                let step = if r.step == 1 {
                    String::new()
                } else {
                    format!("، {}", r.step)
                };
                western_to(format!("مدى({}، {}{step})", r.start, r.end), western)
            }
            Value::Function(f) => format!("<دالة {}>", f.get().name),
            Value::Native(f) => format!("<دالة {}>", f.name),
            Value::Class(c) => format!("<صنف {}>", c.info().name),
            Value::Iter(_) => match generator(self) {
                Some(g) => format!("<{} {}>", self.type_name(), g.name()),
                None => "<مكرر>".into(),
            },
            Value::Weak(_) => "<مرجع_ضعيف>".into(),
            Value::Handle(h) => format!("<{}>", h.kind()),
            _ => return None,
        })
    }
}

// ───── التتبع ─────

/// كل ما فيه مقبض يُزار هنا. البنى مفككة بكل حقولها، فإضافة حقل جديد توقف الترجمة حتى يُذكر.
impl Value {
    #[inline]
    pub(crate) fn mark(&self, m: &mut Marker) {
        match *self {
            Value::Unset
            | Value::Null
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Native(_)
            | Value::Module(_) => {}
            Value::BigInt(g) => m.mark(g),
            Value::Str(g) => m.mark(g),
            Value::Bytes(g) => m.mark(g),
            Value::Range(g) => m.mark(g),
            Value::List(g) => m.mark(g),
            Value::Tuple(g) => m.mark(g),
            Value::Dict(g) => m.mark(g),
            Value::Set(g) => m.mark(g),
            Value::Function(g) => m.mark(g),
            Value::Bound(g) => m.mark(g),
            Value::Class(g) => m.mark(g),
            Value::Instance(g) => m.mark(g),
            Value::Iter(g) => m.mark(g),
            Value::Weak(g) => m.mark(g),
            Value::Handle(g) => m.mark(g),
        }
    }

    /// هل وصل إليها التعليم الجاري؟
    fn reached(&self) -> bool {
        match *self {
            Value::Unset
            | Value::Null
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Native(_)
            | Value::Module(_) => true,
            Value::BigInt(g) => g.marked(),
            Value::Str(g) => g.marked(),
            Value::Bytes(g) => g.marked(),
            Value::Range(g) => g.marked(),
            Value::List(g) => g.marked(),
            Value::Tuple(g) => g.marked(),
            Value::Dict(g) => g.marked(),
            Value::Set(g) => g.marked(),
            Value::Function(g) => g.marked(),
            Value::Bound(g) => g.marked(),
            Value::Class(g) => g.marked(),
            Value::Instance(g) => g.marked(),
            Value::Iter(g) => g.marked(),
            Value::Weak(g) => g.marked(),
            Value::Handle(g) => g.marked(),
        }
    }
}

impl Code {
    /// الشيفرة ليست في الكومة، لكن ثوابتها فيها.
    pub fn mark(&self, m: &mut Marker) {
        if self.seen.replace(m.cycle) != m.cycle {
            m.values(&self.constants);
            for f in &self.functions {
                f.mark(m);
            }
        }
    }
}

impl Trace for Str {
    const LEAF: bool = true;
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.strings
    }
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.0.replace(new.0.into_inner());
    }
    fn clear(&self) {
        self.0.replace(DadStr::new(""));
    }
    fn weight(&self) -> usize {
        self.0.borrow().weight()
    }
}

impl Trace for Big {
    const LEAF: bool = true;
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.bigs
    }
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.0.replace(new.0.into_inner());
    }
    fn clear(&self) {
        self.0.take();
    }
    fn weight(&self) -> usize {
        self.0.borrow().bits() as usize / 8
    }
}

impl Trace for Blob {
    const LEAF: bool = true;
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.blobs
    }
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.0.replace(new.0.into_inner());
    }
    fn clear(&self) {
        self.0.take();
    }
    fn weight(&self) -> usize {
        self.0.borrow().capacity()
    }
}

impl Trace for Cell<Range> {
    const LEAF: bool = true;
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.ranges
    }
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.set(new.get());
    }
    fn clear(&self) {}
}

/// كلفة عنصر واحد في قاموس أو مجموعة، مع مكانه في الجدول.
const ENTRY: usize = 16;

impl Trace for ListObj {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.lists
    }
    fn trace(&self, m: &mut Marker) {
        let Shared { data, locks: _ } = self;
        m.values(&*data.borrow());
    }
    fn fill(&self, new: Self) {
        self.data.replace(new.data.into_inner());
        self.locks.set(0);
    }
    fn clear(&self) {
        self.data.take();
    }
    fn weight(&self) -> usize {
        self.data.borrow().capacity() * size_of::<Value>()
    }
}

impl Trace for DictObj {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.dicts
    }
    fn trace(&self, m: &mut Marker) {
        let Shared { data, locks: _ } = self;
        for (k, v) in &*data.borrow() {
            k.mark(m);
            v.mark(m);
        }
    }
    fn fill(&self, new: Self) {
        self.data.replace(new.data.into_inner());
        self.locks.set(0);
    }
    fn clear(&self) {
        self.data.take();
    }
    fn weight(&self) -> usize {
        self.data.borrow().capacity() * (size_of::<(Key, Value)>() + ENTRY)
    }
}

impl Trace for SetObj {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.sets
    }
    fn trace(&self, m: &mut Marker) {
        let Shared { data, locks: _ } = self;
        for k in &*data.borrow() {
            k.mark(m);
        }
    }
    fn fill(&self, new: Self) {
        self.data.replace(new.data.into_inner());
        self.locks.set(0);
    }
    fn clear(&self) {
        self.data.take();
    }
    fn weight(&self) -> usize {
        self.data.borrow().capacity() * (size_of::<Key>() + ENTRY)
    }
}

impl Key {
    fn mark(&self, m: &mut Marker) {
        let Key {
            hash: _,
            value,
            custom: _,
        } = self;
        value.mark(m);
    }
}

impl Trace for Tuple {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.tuples
    }
    fn trace(&self, m: &mut Marker) {
        m.values(&*self.0.borrow());
    }
    fn fill(&self, new: Self) {
        self.0.replace(new.0.into_inner());
    }
    fn clear(&self) {
        self.0.take();
    }
    fn weight(&self) -> usize {
        self.0.borrow().capacity() * size_of::<Value>()
    }
}

impl Trace for Func {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.functions
    }
    fn trace(&self, m: &mut Marker) {
        let Function {
            name: _,
            info: _,
            module: _,
            owner,
            body,
        } = &*self.0.borrow();
        if let Some(c) = owner {
            m.mark(*c);
        }
        match body {
            Body::Tree(_, scope) => {
                if let Some(s) = scope {
                    m.mark(*s);
                }
            }
            Body::Code(code, upvalues) => {
                code.mark(m);
                for u in upvalues {
                    m.mark(*u);
                }
            }
        }
    }
    fn fill(&self, new: Self) {
        self.0.replace(new.0.into_inner());
    }
    fn clear(&self) {
        // الشيفرة مشتركة، والباقي صغير يُستبدل عند إعادة استعمال الخانة.
        if let Body::Code(_, upvalues) = &mut self.0.borrow_mut().body {
            *upvalues = vec![];
        }
    }
    fn weight(&self) -> usize {
        match &self.0.borrow().body {
            Body::Tree(..) => 0,
            Body::Code(_, all) => all.capacity() * size_of::<Gc<Upvalue>>(),
        }
    }
}

impl Trace for Cell<Bound> {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.bounds
    }
    fn trace(&self, m: &mut Marker) {
        let Bound { this, func } = self.get();
        m.values(&[this, func]);
    }
    fn fill(&self, new: Self) {
        self.set(new.get());
    }
    fn clear(&self) {}
}

impl Trace for Class {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.classes
    }
    fn trace(&self, m: &mut Marker) {
        let Class {
            info,
            attrs,
            computes: _,
        } = self;
        let ClassInfo {
            name: _,
            mro,
            layout: _,
            builtin: _,
            make: _,
            doc: _,
        } = &*info.borrow();
        for c in mro {
            m.mark(*c);
        }
        m.values(attrs.borrow().values());
    }
    fn fill(&self, new: Self) {
        self.info.replace(new.info.into_inner());
        self.attrs.replace(new.attrs.into_inner());
        self.computes.set(new.computes.get());
    }
    fn clear(&self) {
        self.attrs.take();
    }
    fn weight(&self) -> usize {
        self.attrs.borrow().weight()
    }
}

impl Trace for Instance {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.instances
    }
    fn trace(&self, m: &mut Marker) {
        let Instance {
            class,
            fields,
            inner,
            // تشخيص وأماكن، بلا قيم.
            error: _,
        } = self;
        m.mark(class.get());
        m.values(fields.borrow().values());
        m.values(&inner.get());
    }
    fn fill(&self, new: Self) {
        self.class.set(new.class.get());
        self.fields.replace(new.fields.into_inner());
        self.inner.set(new.inner.get());
        self.error.replace(new.error.into_inner());
    }
    fn clear(&self) {
        self.fields.take();
        self.error.take();
    }
    fn weight(&self) -> usize {
        self.fields.borrow().weight()
    }
}

impl Trace for Upvalue {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.upvalues
    }
    fn trace(&self, m: &mut Marker) {
        match self.get() {
            Up::Open(_) => {} // قيمته على المكدس، وهو جذر
            Up::Closed(v) => v.mark(m),
        }
    }
    fn fill(&self, new: Self) {
        self.set(new.get());
    }
    fn clear(&self) {}
}

impl Trace for Scope {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.scopes
    }
    fn trace(&self, m: &mut Marker) {
        let Scope { slots, parent } = self;
        m.values(&*slots.borrow());
        if let Some(p) = parent.get() {
            m.mark(p);
        }
    }
    fn fill(&self, new: Self) {
        self.slots.replace(new.slots.into_inner());
        self.parent.set(new.parent.get());
    }
    fn clear(&self) {
        self.slots.take();
    }
    fn weight(&self) -> usize {
        self.slots.borrow().capacity() * size_of::<Value>()
    }
}

impl Trace for Weak {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.weaks
    }
    /// لا يزور ما يشير إليه عمداً.
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.0.set(new.0.get());
    }
    fn clear(&self) {
        self.0.set(None);
    }
}

impl Trace for Handle {
    const LEAF: bool = true;
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.handles
    }
    fn trace(&self, _: &mut Marker) {}
    fn fill(&self, new: Self) {
        self.kind.set(new.kind.get());
        self.id.set(new.id.get());
        self.data.replace(new.data.into_inner());
    }
    fn clear(&self) {
        self.data.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(start: i64, end: i64, step: i64) -> Range {
        Range { start, end, step }
    }

    fn all(x: Range) -> Vec<i64> {
        (0..x.len()).map(|i| x.nth(i)).collect()
    }

    #[test]
    fn range_length_matches_iteration() {
        assert_eq!(all(r(1, 10, 3)), [1, 4, 7]);
        assert_eq!(all(r(10, 0, -3)), [10, 7, 4, 1]);
        for x in [
            r(0, 5, 1),
            r(1, 10, 3),
            r(10, 0, -3),
            r(5, 5, 1),
            r(5, 0, 1),
            r(0, 1, 100),
        ] {
            for n in -2..12 {
                assert_eq!(x.contains(n), all(x).contains(&n), "{x:?} {n}");
            }
        }
    }

    #[test]
    fn range_at_the_edge_of_i64() {
        assert_eq!(all(r(i64::MAX - 2, i64::MAX, 5)), [i64::MAX - 2]);
        assert_eq!(r(i64::MIN, i64::MAX, 1).len(), u64::MAX);
    }

    #[test]
    fn values_stay_small() {
        // وضع الفحص يضيف رقم الجيل إلى كل مقبض.
        let most = if crate::heap::detects() { 24 } else { 16 };
        assert!(std::mem::size_of::<Value>() <= most);
    }
}
