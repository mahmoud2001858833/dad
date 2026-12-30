//! ما يستعمله ماكرو الربط: تحويل قيم ضاد إلى أنواع Rust وبالعكس، ورسائل الأخطاء للمكتبة.

use crate::call::example;
use crate::ops::{error, from_big, to_float};
use crate::raise::Raise;
use crate::value::{Args, Gc, Handle, Map, NativeFn, Shared, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::Span;
use num_bigint::BigInt;
use std::path::PathBuf;

/// وحدة مكتوبة بـ Rust. يبنيها `#[dad_module]`.
pub struct Native {
    pub name: &'static str,
    pub doc: &'static str,
    pub names: &'static [&'static str],
    pub functions: &'static [NativeFn],
    /// الاسم، والشرح، وما يحسب القيمة عند الاستيراد.
    pub values: &'static [(&'static str, &'static str, MakeValue)],
}

pub type MakeValue = fn(&mut Runtime) -> Value;

/// ما تراه دالة المكتبة: وقت التشغيل، والقيم كما أُعطيت، واسمها.
pub struct Cx<'a, 'b> {
    pub rt: &'a mut Runtime,
    pub a: &'a Args<'b>,
    pub name: &'static str,
}

impl Cx<'_, '_> {
    pub fn span(&self) -> Span {
        self.a.span
    }

    /// خطأ مكانه الاستدعاء كله.
    pub fn error(&self, code: ErrorCode, message: impl Into<String>, label: &str) -> Diagnostic {
        error(code, message).label(self.a.span, label)
    }

    /// القيمة رقم `i` نوعها صحيح لكن محتواها لا يصلح.
    pub fn invalid(&self, i: usize, message: impl Into<String>, label: &str) -> Diagnostic {
        error(ErrorCode::BAD_ARGUMENT, message).label(self.a.at(i), label)
    }

    /// القيمة رقم `i` من نوع لا تقبله الدالة.
    pub fn wrong(&self, i: usize, wants: &str) -> Box<Raise> {
        self.rt.bad(self.a, i, self.name, wants)
    }

    pub fn show(&mut self, v: &Value) -> Eval<String> {
        self.rt.show(v, self.a.span)
    }

    pub fn collect(&mut self, v: &Value) -> Eval<Vec<Value>> {
        self.rt.collect(v, self.a.span)
    }

    /// يستدعي دالة أعطاها المستخدم.
    pub fn call(&mut self, f: &Value, values: &[Value]) -> Eval<Value> {
        self.rt.call_with(f, None, Args::inner(self.a.span, values))
    }

    /// مورد فتحته هذه الوحدة من قبل. `gone` الرسالة إن أُغلق.
    pub fn handle<T: 'static, R>(
        &self,
        h: Gc<Handle>,
        gone: &str,
        f: impl FnOnce(&mut T) -> R,
    ) -> Eval<R> {
        h.with(f).ok_or_else(|| {
            self.error(ErrorCode::BAD_ARGUMENT, gone, "أُغلق من قبل")
                .into()
        })
    }

    /// قاموس مفاتيحه نصوص.
    pub fn dict(&mut self, pairs: Vec<(&str, Value)>) -> Eval<Value> {
        let mut all = Map::default();
        for (k, v) in pairs {
            let key = self.rt.key(&Value::text(k), self.a.span)?;
            all.insert(key, v);
        }
        Ok(Value::Dict(Shared::new(all)))
    }
}

// ───── من ضاد إلى Rust ─────

/// نوع Rust يؤخذ من قيمة. `WANTS` وصفه في رسالة الخطأ.
pub trait Take: Sized {
    const WANTS: &'static str;
    /// None إن كانت القيمة من نوع آخر.
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>>;
}

fn converted<T: Take>(
    rt: &mut Runtime,
    a: &Args,
    i: usize,
    v: &Value,
    at: Span,
    name: &str,
) -> Eval<T> {
    if let Some(v) = T::read(rt, v, at)? {
        return Ok(v);
    }
    if a.get(i).is_some() {
        return Err(rt.bad(a, i, name, T::WANTS));
    }
    let d = rt.not_accepted(name, v, at, T::WANTS);
    Err(Box::<Raise>::from(d).class("خطأ_نوع"))
}

/// معامل إلزامي. فحص العدد جرى قبله.
pub fn take<T: Take>(rt: &mut Runtime, a: &Args, i: usize, name: &str) -> Eval<T> {
    let v = a.get(i).copied().unwrap_or(Value::Null);
    converted(rt, a, i, &v, a.at(i), name)
}

/// معامل اختياري، بترتيبه أو باسمه.
pub fn option<T: Take>(
    rt: &mut Runtime,
    a: &Args,
    i: usize,
    key: &str,
    name: &str,
) -> Eval<Option<T>> {
    let named = a.named.iter().find(|(n, _, _)| rt.names.resolve(*n) == key);
    let (v, at) = match (a.get(i), named) {
        (Some(_), Some((n, _, at))) => {
            let shown = rt.names.shown(*n);
            return Err(error(
                ErrorCode::BAD_ARITY,
                format!("المعامل «{shown}» أُعطي مرتين"),
            )
            .label(*at, "له قيمة من قبل")
            .help("احذف واحدة من القيمتين")
            .into());
        }
        (Some(v), None) => (*v, a.at(i)),
        (None, Some((_, v, at))) => (*v, *at),
        (None, None) => return Ok(None),
    };
    converted(rt, a, i, &v, at, name).map(Some)
}

pub fn rest<T: Take>(rt: &mut Runtime, a: &Args, from: usize, name: &str) -> Eval<Vec<T>> {
    let mut all = vec![];
    for i in from..a.positional.len() {
        all.push(converted(rt, a, i, &a.positional[i], a.at(i), name)?);
    }
    Ok(all)
}

macro_rules! simple {
    ($($t:ty, $wants:literal, $p:pat => $e:expr;)*) => {$(
        impl Take for $t {
            const WANTS: &'static str = $wants;
            fn read(_: &mut Runtime, v: &Value, _: Span) -> Eval<Option<Self>> {
                Ok(match v {
                    $p => Some($e),
                    _ => None,
                })
            }
        }
    )*};
}

simple! {
    String, "نص", Value::Str(s) => s.as_str().to_owned();
    bool, "صح أو خطأ", Value::Bool(b) => *b;
    i64, "عدد صحيح", Value::Int(n) => *n;
    Gc<Handle>, "مقبض", Value::Handle(h) => *h;
}

/// محتوى خام.
pub struct Raw(pub Vec<u8>);

/// محتوى خام، أو نص يُكتب بترميز UTF-8.
pub struct TextOrRaw(pub Vec<u8>);

simple! {
    Raw, "بايتات", Value::Bytes(b) => Raw(b.get().clone());
}

impl Take for TextOrRaw {
    const WANTS: &'static str = "نص أو بايتات";
    fn read(_: &mut Runtime, v: &Value, _: Span) -> Eval<Option<Self>> {
        Ok(match v {
            Value::Str(s) => Some(TextOrRaw(s.as_str().as_bytes().to_vec())),
            Value::Bytes(b) => Some(TextOrRaw(b.get().clone())),
            _ => None,
        })
    }
}

impl Take for Value {
    const WANTS: &'static str = "أي قيمة";
    fn read(_: &mut Runtime, v: &Value, _: Span) -> Eval<Option<Self>> {
        Ok(Some(*v))
    }
}

impl Take for f64 {
    const WANTS: &'static str = "عدد";
    fn read(_: &mut Runtime, v: &Value, _: Span) -> Eval<Option<Self>> {
        Ok(to_float(v))
    }
}

impl Take for BigInt {
    const WANTS: &'static str = "عدد صحيح";
    fn read(_: &mut Runtime, v: &Value, _: Span) -> Eval<Option<Self>> {
        Ok(match v {
            Value::Int(n) => Some(BigInt::from(*n)),
            Value::BigInt(n) => Some(n.get().clone()),
            _ => None,
        })
    }
}

impl<T: Take> Take for Option<T> {
    const WANTS: &'static str = T::WANTS;
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>> {
        match v {
            Value::Null => Ok(Some(None)),
            v => Ok(T::read(rt, v, at)?.map(Some)),
        }
    }
}

impl<T: Take> Take for Vec<T> {
    const WANTS: &'static str = crate::collections::ELEMENTS;
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>> {
        if matches!(v, Value::Str(_)) || v.is_number() {
            return Ok(None);
        }
        let mut out = vec![];
        for x in rt.collect(v, at)? {
            match T::read(rt, &x, at)? {
                Some(x) => out.push(x),
                None => return Ok(None),
            }
        }
        Ok(Some(out))
    }
}

/// أزواج قاموس مفاتيحه نصوص، وقيمه تُحوَّل إلى نص.
pub struct Pairs(pub Vec<(String, String)>);

impl Take for Pairs {
    const WANTS: &'static str = "قاموس مفاتيحه نصوص";
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>> {
        let Value::Dict(d) = v.base() else {
            return Ok(None);
        };
        let all: Vec<_> = d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
        let mut out = vec![];
        for (k, v) in all {
            let Some(k) = k.as_str() else { return Ok(None) };
            let v = match v {
                // الأعداد في العناوين والترويسات بالأرقام الغربية.
                Value::Int(n) => n.to_string(),
                Value::Float(n) => n.to_string(),
                v => rt.show(&v, at)?,
            };
            out.push((k.to_owned(), v));
        }
        Ok(Some(Pairs(out)))
    }
}

/// ترويسات رد: كـ [`Pairs`]، والقيمة قد تكون قائمة، فتتكرر الترويسة.
pub struct Fields(pub Vec<(String, String)>);

impl Take for Fields {
    const WANTS: &'static str = Pairs::WANTS;
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>> {
        let Value::Dict(d) = v.base() else {
            return Ok(None);
        };
        let all: Vec<_> = d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
        let mut out = vec![];
        for (k, v) in all {
            let Some(k) = k.as_str() else { return Ok(None) };
            let each = match v {
                Value::List(l) => l.data.borrow().clone(),
                v => vec![v],
            };
            for v in each {
                let v = match v {
                    Value::Int(n) => n.to_string(),
                    v => rt.show(&v, at)?,
                };
                out.push((k.to_owned(), v));
            }
        }
        Ok(Some(Fields(out)))
    }
}

/// مسار: نص، أو كائن من صنف له «نص» مثل مسار.مسار.
pub struct PathArg(pub PathBuf);

impl Take for PathArg {
    const WANTS: &'static str = "مسار: نص، أو كائن مسار";
    fn read(rt: &mut Runtime, v: &Value, at: Span) -> Eval<Option<Self>> {
        let text = match v {
            Value::Str(s) => s.as_str().to_owned(),
            Value::Instance(i) if i.class().find(rt.syms.text).is_some() => rt.show(v, at)?,
            _ => return Ok(None),
        };
        Ok(Some(PathArg(PathBuf::from(text))))
    }
}

// ───── من Rust إلى ضاد ─────

pub trait Give {
    fn give(self) -> Value;
}

macro_rules! give {
    ($($t:ty, $v:ident => $e:expr;)*) => {$(
        impl Give for $t {
            fn give(self) -> Value {
                let $v = self;
                $e
            }
        }
    )*};
}

give! {
    Value, v => v;
    (), _v => Value::Null;
    bool, v => Value::Bool(v);
    i64, v => Value::Int(v);
    usize, v => from_big(BigInt::from(v));
    u64, v => from_big(BigInt::from(v));
    f64, v => Value::Float(v);
    Raw, v => Value::bytes(v.0);
    BigInt, v => from_big(v);
    String, v => Value::text(v);
    &str, v => Value::text(v);
}

impl<T: Give> Give for Option<T> {
    fn give(self) -> Value {
        self.map_or(Value::Null, Give::give)
    }
}

impl<T: Give> Give for Vec<T> {
    fn give(self) -> Value {
        Value::list(self.into_iter().map(Give::give).collect())
    }
}

macro_rules! give_tuple {
    ($($n:ident)*) => {
        impl<$($n: Give),*> Give for ($($n,)*) {
            #[allow(non_snake_case)]
            fn give(self) -> Value {
                let ($($n,)*) = self;
                Value::tuple(vec![$($n.give()),*])
            }
        }
    };
}
give_tuple!(A B);
give_tuple!(A B C);
give_tuple!(A B C D);
give_tuple!(A B C D E);
give_tuple!(A B C D E F G);

/// رأس الدالة وشرحها كما تعرضهما مساعدة().
pub fn describe(f: &NativeFn) -> String {
    match f.doc {
        "" => format!("دالة مدمجة: {}\n{}\n", f.name, example(f)),
        doc => format!("دالة {}\n{doc}\n", f.head),
    }
}
