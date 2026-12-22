use crate::iter::Iter;
use crate::number::{format_float, western_to};
use crate::raise::ErrorInfo;
use crate::text::DadStr;
use crate::{Eval, Interp};
use dad_ast::{FuncDecl, ModuleId};
use dad_span::{Span, Symbol};
use indexmap::{IndexMap, IndexSet};
use num_bigint::BigInt;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::rc::Rc;

/// قيمة وقت التشغيل. النسخ رخيص: القيم الكبيرة خلف `Rc`، فهي مشتركة لا منسوخة.
#[derive(Clone)]
pub enum Value {
    /// خانة لم تُعرَّف بعد. لا يراها البرنامج أبداً.
    Unset,
    Null,
    Bool(bool),
    Int(i64),
    /// خارج نطاق i64 دائماً، فلكل عدد تمثيل واحد.
    BigInt(Rc<BigInt>),
    Float(f64),
    Str(Rc<DadStr>),
    Range(Rc<Range>),
    List(Rc<ListObj>),
    Tuple(Rc<Vec<Value>>),
    Dict(Rc<DictObj>),
    Set(Rc<SetObj>),
    Function(Rc<Function>),
    Native(&'static NativeFn),
    /// دالة مربوطة بكائنها: ق.أضف
    Bound(Rc<Bound>),
    Class(Rc<Class>),
    Instance(Rc<Instance>),
    Module(ModuleId),
    Iter(Rc<RefCell<Iter>>),
}

/// مجموعة قابلة للتغيير. `locks` عدد الحلقات التي تمر عليها الآن، وعندها لا يتغير عدد عناصرها.
pub struct Shared<T> {
    pub data: RefCell<T>,
    pub locks: Cell<u32>,
}

impl<T> Shared<T> {
    pub fn new(data: T) -> Rc<Self> {
        Rc::new(Shared {
            data: RefCell::new(data),
            locks: Cell::new(0),
        })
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

/// تطابق بلا شيفرة المستخدم: الأعداد والنصوص بقيمتها، وما يتغير بهويته.
pub fn same(a: &Value, b: &Value) -> bool {
    use Value::*;
    match (a, b) {
        (Unset, Unset) | (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Str(a), Str(b)) => a.as_str() == b.as_str(),
        (Range(a), Range(b)) => a == b,
        (List(a), List(b)) => Rc::ptr_eq(a, b),
        (Tuple(a), Tuple(b)) => {
            Rc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(&**b).all(|(a, b)| same(a, b)))
        }
        (Dict(a), Dict(b)) => Rc::ptr_eq(a, b),
        (Set(a), Set(b)) => Rc::ptr_eq(a, b),
        (Function(a), Function(b)) => Rc::ptr_eq(a, b),
        (Native(a), Native(b)) => std::ptr::eq(*a, *b),
        (Bound(a), Bound(b)) => same(&a.this, &b.this) && same(&a.func, &b.func),
        (Class(a), Class(b)) => Rc::ptr_eq(a, b),
        (Instance(a), Instance(b)) => Rc::ptr_eq(a, b),
        (Module(a), Module(b)) => a == b,
        (Iter(a), Iter(b)) => Rc::ptr_eq(a, b),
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

/// نطاق على الذاكرة العامة، فيبقى حياً ما دامت دالة تستخدمه.
pub struct Scope {
    pub slots: RefCell<Vec<Value>>,
    pub parent: Option<Rc<Scope>>,
}

impl Scope {
    pub fn new(size: usize, parent: Option<Rc<Scope>>) -> Rc<Scope> {
        Rc::new(Scope {
            slots: RefCell::new(vec![Value::Unset; size]),
            parent,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuncKind {
    Normal,
    /// @خاصية
    Property,
    /// @ثابتة
    Static,
    /// @صنفية
    ClassMethod,
}

/// دالة كتبها المستخدم، مع النطاق الذي عُرّفت فيه.
pub struct Function {
    pub name: String,
    pub decl: Rc<FuncDecl>,
    pub scope: Option<Rc<Scope>>,
    pub module: ModuleId,
    /// الصنف الذي كُتبت داخله، ومنه يعرف «الأصل» أين يبحث.
    pub owner: Option<Rc<Class>>,
    pub kind: FuncKind,
}

pub struct Bound {
    pub this: Value,
    pub func: Value,
}

/// قيم الاستدعاء بعد حسابها، ومكان كل منها.
pub struct Args {
    pub span: Span,
    pub name: Span,
    /// الكائن الذي قبل النقطة، للدوال الملحقة.
    pub this: Value,
    pub positional: Vec<(Value, Span)>,
    pub named: Vec<(Symbol, Value, Span)>,
}

impl Args {
    /// استدعاء من داخل المفسّر نفسه.
    pub fn inner(span: Span, values: impl IntoIterator<Item = Value>) -> Args {
        Args {
            span,
            name: span,
            this: Value::Unset,
            positional: values.into_iter().map(|v| (v, span)).collect(),
            named: vec![],
        }
    }

    pub fn get(&self, i: usize) -> Option<&Value> {
        self.positional.get(i).map(|(v, _)| v)
    }

    pub fn at(&self, i: usize) -> Span {
        self.positional.get(i).map_or(self.span, |(_, s)| *s)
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
    pub func: fn(&mut Interp, Args) -> Eval<Value>,
    /// مثال استعمال يظهر في رسائل الخطأ وفي مساعدة().
    pub example: &'static str,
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
    pub name: String,
    /// الأصول، الأقرب أولاً. فيها كل ما يلزم لإضافة الوراثة المتعددة لاحقاً.
    pub mro: Vec<Rc<Class>>,
    pub attrs: RefCell<IndexMap<Symbol, Value>>,
    pub layout: Layout,
    pub builtin: bool,
    /// منشئ الأنواع المدمجة.
    pub make: Option<&'static NativeFn>,
    pub doc: Option<String>,
}

impl Class {
    pub fn find(&self, name: Symbol) -> Option<Value> {
        self.find_owner(name).map(|(v, _)| v)
    }

    /// الخاصية، وهل جاءت من صنف كتبه المستخدم.
    pub fn find_owner(&self, name: Symbol) -> Option<(Value, bool)> {
        if let Some(v) = self.attrs.borrow().get(&name) {
            return Some((v.clone(), !self.builtin));
        }
        self.mro
            .iter()
            .find_map(|c| Some((c.attrs.borrow().get(&name)?.clone(), !c.builtin)))
    }

    pub fn is_a(&self, other: &Class) -> bool {
        std::ptr::eq(self, other) || self.mro.iter().any(|c| std::ptr::eq(&**c, other))
    }
}

pub struct Instance {
    pub class: Rc<Class>,
    pub fields: RefCell<IndexMap<Symbol, Value>>,
    /// القائمة أو القاموس أو المجموعة، لصنف يرث واحداً منها.
    pub inner: Option<Value>,
    /// للاستثناءات فقط.
    pub error: Option<RefCell<ErrorInfo>>,
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.type_name())
    }
}

impl Value {
    pub fn text(s: impl Into<Box<str>>) -> Value {
        Value::Str(Rc::new(DadStr::new(s)))
    }

    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Shared::new(items))
    }

    pub fn tuple(items: Vec<Value>) -> Value {
        Value::Tuple(Rc::new(items))
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// القيمة المدمجة داخل كائن يرث نوعاً مدمجاً، أو القيمة نفسها.
    pub fn base(&self) -> &Value {
        match self {
            Value::Instance(i) => i.inner.as_ref().unwrap_or(self),
            _ => self,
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
            Value::Range(_) => "مدى",
            Value::List(_) => "قائمة",
            Value::Tuple(_) => "صف",
            Value::Dict(_) => "قاموس",
            Value::Set(_) => "مجموعة",
            Value::Function(_) | Value::Native(_) | Value::Bound(_) => "دالة",
            Value::Class(_) => "صنف",
            Value::Module(_) => "وحدة",
            Value::Iter(_) => "مكرر",
            Value::Instance(i) => return Cow::Owned(i.class.name.clone()),
        })
    }

    /// وصف النوع داخل جملة في رسالة خطأ.
    pub fn described(&self) -> Cow<'static, str> {
        match self {
            Value::Bool(_) => "قيمة منطقية".into(),
            Value::Int(_) | Value::BigInt(_) => "عدد صحيح".into(),
            Value::Float(_) => "عدد عشري".into(),
            Value::Instance(i) => format!("كائن من الصنف «{}»", i.class.name).into(),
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
            Value::BigInt(n) => western_to(n.to_string(), western),
            Value::Float(v) => western_to(format_float(*v), western),
            Value::Range(r) => {
                let step = if r.step == 1 {
                    String::new()
                } else {
                    format!("، {}", r.step)
                };
                western_to(format!("مدى({}، {}{step})", r.start, r.end), western)
            }
            Value::Function(f) => format!("<دالة {}>", f.name),
            Value::Native(f) => format!("<دالة {}>", f.name),
            Value::Class(c) => format!("<صنف {}>", c.name),
            Value::Iter(_) => "<مكرر>".into(),
            _ => return None,
        })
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
        assert!(std::mem::size_of::<Value>() <= 16);
    }
}
