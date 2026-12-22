//! الدوال المدمجة ومنشئات الأنواع.

use crate::call::example;
use crate::iter::IterObj;
use crate::number::{parse_float, parse_int};
use crate::ops::{error, from_big, to_float};
use crate::raise::{Raise, What};
use crate::types::Types;
use crate::value::{Args, Map, NativeFn, Range, Shared, Value, Weak};
use crate::{Eval, Runtime};
use dad_ast::{BinOp, CmpOp};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::normalize_ident;
use dad_span::{Interner, Span, Symbol};
use num_bigint::BigInt;
use num_traits::FromPrimitive;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// هل ينتظر البرنامج الآن أن يكتب المستخدم سطراً؟ عندها لا توجد نقطة آمنة قريبة.
static READING: AtomicBool = AtomicBool::new(false);

pub fn reading_input() -> bool {
    READING.load(Ordering::Relaxed)
}

const fn native(
    name: &'static str,
    min: usize,
    max: Option<usize>,
    example: &'static str,
    func: fn(&mut Runtime, &Args) -> Eval<Value>,
) -> NativeFn {
    named(name, min, max, &[], example, func)
}

const fn named(
    name: &'static str,
    min: usize,
    max: Option<usize>,
    named: &'static [&'static str],
    example: &'static str,
    func: fn(&mut Runtime, &Args) -> Eval<Value>,
) -> NativeFn {
    NativeFn {
        name,
        min,
        max,
        named,
        func,
        example,
        method: false,
    }
}

pub static BUILTINS: &[NativeFn] = &[
    named(
        "اطبع",
        0,
        None,
        &["فاصل", "نهاية"],
        "اطبع(\"مرحبا\")",
        print,
    ),
    native("اقرأ", 0, Some(1), "اقرأ(\"ما اسمك؟ \")", input),
    native("طول", 1, Some(1), "طول(\"مرحبا\")", length),
    native("نوع", 1, Some(1), "نوع(٥)", type_of),
    native("عدد", 1, Some(1), "عدد(\"٥\")", to_int),
    native(
        "ضبط_الأرقام",
        1,
        Some(1),
        "ضبط_الأرقام(\"غربية\")",
        set_digits,
    ),
    native("مجموع", 1, Some(2), "مجموع([١، ٢، ٣])", sum),
    named(
        "أكبر",
        1,
        None,
        &["المفتاح", "الافتراضي"],
        "أكبر([٣، ٧، ٥]) أو أكبر(٣، ٧)",
        largest,
    ),
    named(
        "أصغر",
        1,
        None,
        &["المفتاح", "الافتراضي"],
        "أصغر([٣، ٧، ٥]) أو أصغر(٣، ٧)",
        smallest,
    ),
    named(
        "مرتبة",
        1,
        Some(1),
        &["المفتاح", "معكوس"],
        "مرتبة([٣، ١، ٢]، معكوس = صح)",
        sorted,
    ),
    named(
        "رتب",
        1,
        Some(1),
        &["المفتاح", "معكوس"],
        "رتب([٣، ١، ٢]، معكوس = صح)",
        sorted,
    ),
    native("معكوس", 1, Some(1), "معكوس([١، ٢، ٣])", reversed),
    native(
        "مرقّمة",
        1,
        Some(2),
        "لكل الرقم، الاسم في مرقّمة(الأسماء)",
        numbered,
    ),
    native(
        "ادمج",
        1,
        None,
        "لكل الاسم، العمر في ادمج(الأسماء، الأعمار)",
        zip,
    ),
    native("خريطة", 2, Some(2), "خريطة(دالة(س) => س * ٢، [١، ٢])", map),
    native(
        "مصفّاة",
        2,
        Some(2),
        "مصفّاة(دالة(س) => س > ٠، [-١، ٢])",
        filter,
    ),
    native("أي", 1, Some(1), "أي([خطأ، صح])", any),
    native("كل", 1, Some(1), "كل([صح، صح])", all),
    native("تمثيل", 1, Some(1), "تمثيل(\"أ\")", repr),
    native(
        "هو_من",
        2,
        Some(2),
        "هو_من(٥، صحيح) أو هو_من(٥، (صحيح، عشري))",
        is_a,
    ),
    native(
        "لديه_خاصية",
        2,
        Some(2),
        "لديه_خاصية(الكائن، \"الاسم\")",
        has_attr,
    ),
    native(
        "احصل_خاصية",
        2,
        Some(3),
        "احصل_خاصية(الكائن، \"الاسم\"، \"مجهول\")",
        get_attr,
    ),
    native(
        "ضع_خاصية",
        3,
        Some(3),
        "ضع_خاصية(الكائن، \"الاسم\"، \"سلمى\")",
        set_attr,
    ),
    native("خواص", 1, Some(1), "خواص(الكائن)", attrs),
    native("مساعدة", 0, Some(1), "مساعدة(اطبع)", help),
    native("مكرر", 1, Some(1), "مكرر([١، ٢])", iterator),
    native(
        "التالي",
        1,
        Some(2),
        "التالي(المكرر) أو التالي(المكرر، عدم)",
        next,
    ),
    native("تجزئة", 1, Some(1), "تجزئة((١، ٢))", hash),
    native("اخرج", 0, Some(1), "اخرج() أو اخرج(١)", exit),
];

static CONSTRUCTORS: &[NativeFn] = &[
    native("مرجع_ضعيف", 1, Some(1), "مرجع_ضعيف(الكائن)", weak),
    native("نص", 1, Some(1), "نص(٥)", to_text),
    native("عشري", 1, Some(1), "عشري(\"٢٫٥\")", to_decimal),
    native(
        "مدى",
        1,
        Some(3),
        "مدى(٥) أو مدى(١، ١٠) أو مدى(١٠، ٠، -١)",
        range,
    ),
    native("صحيح", 1, Some(1), "صحيح(\"٥\")", to_int),
    native("منطقي", 1, Some(1), "منطقي(\"صح\")", to_bool),
    native(
        "قائمة",
        0,
        Some(1),
        "قائمة(مدى(٣))",
        |i, a| Ok(Value::list(optional(i, a)?)),
    ),
    native("صف", 0, Some(1), "صف([١، ٢])", |i, a| {
        Ok(Value::tuple(optional(i, a)?))
    }),
    native(
        "قاموس",
        0,
        Some(1),
        "قاموس([(\"أ\"، ١)])",
        |i, a| {
            let d = Shared::new(Map::default());
            if let Some(v) = a.get(0) {
                i.fill_dict(&d, v, a.at(0))?;
            }
            Ok(Value::Dict(d))
        },
    ),
    native(
        "مجموعة",
        0,
        Some(1),
        "مجموعة([١، ٢، ٢])",
        |i, a| {
            let s = Shared::new(Default::default());
            if let Some(v) = a.get(0) {
                i.fill_set(&s, v, a.at(0))?;
            }
            Ok(Value::Set(s))
        },
    ),
];

pub static WEAK: &[NativeFn] = &[crate::collections::method!(
    "احصل",
    0,
    Some(0),
    "المرجع.احصل()",
    |i, a| match &a.this {
        Value::Weak(w) => Ok(w.get().unwrap_or(Value::Null)),
        v => Err(i.wrong_this(v, a, "مرجع ضعيف")),
    }
)];

fn weak(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, at) = first(a);
    match v {
        Value::List(_)
        | Value::Dict(_)
        | Value::Set(_)
        | Value::Function(_)
        | Value::Class(_)
        | Value::Instance(_)
        | Value::Iter(_) => Ok(Value::Weak(Weak::new(v))),
        // القيم الثابتة قد تكون في أكثر من مكان دون أن يعرف البرنامج، فمتى تُحرَّر؟
        _ => Err(bad_argument(
            i,
            "مرجع_ضعيف",
            &v,
            at,
            "كائن أو قائمة أو قاموس أو مجموعة، أي قيمة لها هوية",
        )),
    }
}

pub fn constructor(name: &str) -> Option<&'static NativeFn> {
    CONSTRUCTORS.iter().find(|f| f.name == name)
}

/// كل الأسماء المدمجة وأرقامها: الدوال ثم الأصناف.
pub fn table(names: &mut Interner, types: &Types) -> (Vec<Value>, HashMap<Symbol, u32>) {
    let functions = BUILTINS
        .iter()
        .map(|f| (f.name.to_owned(), Value::Native(f)));
    let classes = types.named();
    let classes = classes
        .iter()
        .map(|c| (c.info().name.clone(), Value::Class(**c)));
    let (mut values, mut ids) = (vec![], HashMap::new());
    for (name, v) in functions.chain(classes) {
        let sym = names.intern_as(&normalize_ident(&name), &name);
        ids.insert(sym, values.len() as u32);
        values.push(v);
    }
    (values, ids)
}

impl Runtime {
    pub fn write(&mut self, text: &str, span: Span) -> Eval<()> {
        self.out.write_all(text.as_bytes()).map_err(|e| {
            error(ErrorCode::INPUT_ENDED, "تعذرت الكتابة على الشاشة")
                .label(span, "توقفت الطباعة هنا")
                .note(format!("السبب من نظام التشغيل: {e}"))
                .into()
        })
    }
}

fn raise(d: Diagnostic) -> Box<Raise> {
    d.into()
}

fn first(a: &Args) -> (Value, Span) {
    (a.get(0).copied().unwrap_or(Value::Null), a.at(0))
}

fn optional(i: &mut Runtime, a: &Args) -> Eval<Vec<Value>> {
    match a.get(0) {
        Some(v) => i.collect(v, a.at(0)),
        None => Ok(vec![]),
    }
}

fn bad_argument(i: &Runtime, name: &str, v: &Value, span: Span, wants: &str) -> Box<Raise> {
    match BUILTINS.iter().chain(CONSTRUCTORS).find(|f| f.name == name) {
        Some(f) => i.wrong_argument(f, v, span, wants),
        None => error(ErrorCode::BAD_ARGUMENT, wants)
            .label(span, wants)
            .into(),
    }
}

// ───── المجموعات ─────

fn sum(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    let mut total = a.get(1).copied().unwrap_or(Value::Int(0));
    for x in i.collect(&v, span)? {
        if x.as_str().is_some() && a.get(1).is_none() {
            return Err(
                error(ErrorCode::TYPE_MISMATCH, "«مجموع» تجمع الأعداد لا النصوص")
                    .label(span, "في العناصر نص")
                    .help("لربط النصوص: \"\".اربط(القائمة). ولتحويلها: [عدد(س) لكل س في القائمة]")
                    .into(),
            );
        }
        total = i.binary(BinOp::Add, &total, &x, span, span)?;
    }
    Ok(total)
}

fn largest(i: &mut Runtime, a: &Args) -> Eval<Value> {
    extreme(i, a, CmpOp::Gt, "أكبر")
}

fn smallest(i: &mut Runtime, a: &Args) -> Eval<Value> {
    extreme(i, a, CmpOp::Lt, "أصغر")
}

fn extreme(i: &mut Runtime, a: &Args, op: CmpOp, name: &str) -> Eval<Value> {
    let items = match a.positional.len() {
        1 => i.collect(&a.positional[0], a.at(0))?,
        _ => a.positional.to_vec(),
    };
    let find = |i: &Runtime, name: &str| {
        let found = a.named.iter().find(|(n, _, _)| i.names.resolve(*n) == name);
        found.map(|(_, v, at)| (*v, *at))
    };
    let key = find(i, "المفتاح");
    let mut best: Option<(Value, Value)> = None;
    let each = i.heap.each();
    for v in items {
        // العناصر وُلدت قبل الحلقة، فلا نحمل مما بعدها إلا مفتاحين.
        each.ready();
        let k = match &key {
            Some((f, at)) => i.call_user(f, v, *at)?,
            None => v,
        };
        each.keep(k);
        each.ready();
        let better = match &best {
            None => true,
            Some((b, _)) => i.compare(op, &k, b, a.span, a.span)?,
        };
        if better {
            best = Some((k, v));
        }
        each.forget();
        if let Some((k, _)) = best {
            each.keep(k);
        }
    }
    match (best, find(i, "الافتراضي")) {
        (Some((_, v)), _) => Ok(v),
        (None, Some((v, _))) => Ok(v),
        (None, None) => Err(error(
            ErrorCode::BAD_ARGUMENT,
            format!("«{name}» لا تعمل على مجموعة فارغة"),
        )
        .label(a.at(0), "لا عناصر هنا")
        .help(format!(
            "أعطها قيمة للحالة الفارغة: {name}(القائمة، الافتراضي = ٠)"
        ))
        .into()),
    }
}

fn sorted(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    let items = i.collect(&v, span)?;
    Ok(Value::list(i.sorted(items, a)?))
}

fn reversed(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    if let Value::Str(s) = &v {
        return Ok(Value::text(s.as_str().chars().rev().collect::<String>()));
    }
    let mut items = i.collect(&v, span)?;
    items.reverse();
    Ok(Value::list(items))
}

fn numbered(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    let start = match a.get(1) {
        None => 0,
        Some(Value::Int(n)) => *n,
        Some(v) => {
            return Err(bad_argument(
                i,
                "مرقّمة",
                v,
                a.at(1),
                "عدد صحيح يبدأ منه العد",
            ))
        }
    };
    let items = i.collect(&v, span)?.into_iter().enumerate();
    let pairs = items.map(|(n, v)| {
        let n = BigInt::from(start) + BigInt::from(n);
        Value::tuple(vec![from_big(n), v])
    });
    Ok(Value::list(pairs.collect()))
}

/// يتوقف عند أقصر مجموعة.
fn zip(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let mut all = vec![];
    for (v, at) in a.each() {
        all.push(i.collect(v, at)?);
    }
    let shortest = all.iter().map(Vec::len).min().unwrap_or(0);
    let row = |n: usize| Value::tuple(all.iter().map(|x| x[n]).collect());
    Ok(Value::list((0..shortest).map(row).collect()))
}

/// «خريطة» و«مصفّاة»: الدالة أولاً ثم العناصر.
fn function_and_items(i: &mut Runtime, a: &Args, name: &str) -> Eval<(Value, Vec<Value>)> {
    let (f, at) = first(a);
    let callable = match &f {
        Value::Function(_) | Value::Native(_) | Value::Bound(_) | Value::Class(_) => true,
        Value::Instance(x) => x.class().find(i.syms.call).is_some(),
        _ => false,
    };
    if !callable {
        return Err(bad_argument(i, name, &f, at, "دالة، ثم العناصر بعدها"));
    }
    let items = i.collect(a.get(1).unwrap_or(&Value::Null), a.at(1))?;
    Ok((f, items))
}

fn map(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (f, items) = function_and_items(i, a, "خريطة")?;
    let out = Shared::new(Vec::with_capacity(items.len()));
    let each = i.heap.each();
    for v in items {
        each.ready();
        let made = i.call_user(&f, v, a.span)?;
        out.data.borrow_mut().push(made);
    }
    Ok(Value::List(out))
}

fn filter(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (f, items) = function_and_items(i, a, "مصفّاة")?;
    let mut out = vec![];
    let each = i.heap.each();
    for v in items {
        each.ready();
        let keep = i.call_user(&f, v, a.span)?;
        if i.answer(&keep, "الدالة المعطاة لمصفّاة", a.at(0))? {
            out.push(v);
        }
    }
    Ok(Value::list(out))
}

fn any(i: &mut Runtime, a: &Args) -> Eval<Value> {
    until(i, a, true)
}

fn all(i: &mut Runtime, a: &Args) -> Eval<Value> {
    until(i, a, false)
}

/// يتوقف عند أول عنصر يساوي `stop`.
fn until(i: &mut Runtime, a: &Args, stop: bool) -> Eval<Value> {
    let (v, span) = first(a);
    let mut it = i.iterate(&v, span, false)?;
    let each = i.heap.each();
    if let crate::iter::Iter::User(v) = &it {
        each.keep(*v);
    }
    loop {
        each.ready();
        let Some(v) = i.advance(&mut it, span)? else {
            break;
        };
        if i.boolean(&v, span)? == stop {
            return Ok(Value::Bool(stop));
        }
    }
    Ok(Value::Bool(!stop))
}

// ───── الأنواع والخصائص ─────

fn repr(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    Ok(Value::text(i.repr(&v, span)?))
}

fn is_a(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let class = i.class_of(&first(a).0);
    let wanted = match a.get(1) {
        Some(Value::Tuple(t)) => t.get().clone(),
        Some(v) => vec![*v],
        None => vec![],
    };
    for w in &wanted {
        match &i.class_value(w) {
            Value::Class(c) if class.is_a(*c) => return Ok(Value::Bool(true)),
            Value::Class(_) => {}
            v => return Err(bad_argument(i, "هو_من", v, a.at(1), "صنف، أو صف من الأصناف")),
        }
    }
    Ok(Value::Bool(false))
}

fn attr_name(i: &mut Runtime, a: &Args, name: &str) -> Eval<Symbol> {
    match a.get(1).and_then(Value::as_str) {
        Some(s) => {
            let s = s.to_owned();
            Ok(i.sym(&s))
        }
        None => Err(bad_argument(
            i,
            name,
            a.get(1).unwrap_or(&Value::Null),
            a.at(1),
            "اسم الخاصية نصاً",
        )),
    }
}

fn has_attr(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let name = attr_name(i, a, "لديه_خاصية")?;
    let found = i.attr_names(&first(a).0).contains(&name);
    Ok(Value::Bool(found))
}

fn get_attr(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let name = attr_name(i, a, "احصل_خاصية")?;
    let (o, at) = first(a);
    match (i.find_attr(&o, name, a.at(1))?, a.get(2)) {
        (Some(found), _) => Ok(crate::attrs::bind(found)),
        (None, Some(v)) => Ok(*v),
        (None, None) => Err(i.no_attr(&o, name, a.at(1), at)),
    }
}

fn set_attr(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let name = attr_name(i, a, "ضع_خاصية")?;
    let v = a.get(2).copied().unwrap_or(Value::Null);
    i.set_attr(&first(a).0, name, v, a.span)?;
    Ok(Value::Null)
}

fn attrs(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let all = i.attr_names(&first(a).0);
    let shown = all.iter().map(|s| Value::text(i.names.shown(*s)));
    Ok(Value::list(shown.collect()))
}

fn help(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let Some(v) = a.get(0) else {
        let text = "اكتب مساعدة(اسم) لأي دالة أو صنف، مثل: مساعدة(اطبع)\nولشرح خطأ برمزه، من الطرفية: dad explain ض٠٣٠١\n";
        i.write(text, a.span)?;
        return Ok(Value::Null);
    };
    let func = match v {
        Value::Bound(b) => b.get().func,
        v => *v,
    };
    let mut text = match &func {
        Value::Function(f) => {
            let f = f.get();
            let doc = f.info.doc.clone();
            let head = format!("دالة {}\n", i.signature(&f));
            head + &doc.map_or("بلا شرح. اكتبه فوق الدالة بعد ##\n".into(), |d| d + "\n")
        }
        Value::Native(f) => format!("دالة مدمجة: {}\n{}\n", f.name, example(f)),
        v => {
            let class = match v {
                Value::Class(c) => *c,
                v => i.class_of(v),
            };
            let mut text = format!("صنف {}", class.info().name);
            if let Some(p) = class.info().mro.first() {
                text += &format!(" يرث {}", p.info().name);
            }
            text.push('\n');
            if let Some(d) = &class.info().doc {
                text += &format!("{d}\n");
            }
            let members = i.attr_names(&Value::Class(class));
            let members: Vec<&str> = members.iter().map(|s| i.names.shown(*s)).collect();
            if !members.is_empty() {
                text += &format!("فيه: {}\n", members.join("، "));
            }
            text
        }
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    i.write(&text, a.span)?;
    Ok(Value::Null)
}

// ───── المكررات وغيرها ─────

fn iterator(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    // مكرر الكائن الذي يعرّف «التالي» هو الكائن نفسه.
    let it = i.iterate(&v, span, false)?;
    Ok(match it {
        crate::iter::Iter::User(v) => v,
        crate::iter::Iter::Shared(s) => Value::Iter(s),
        it => Value::Iter(IterObj::new(it)),
    })
}

fn next(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    let mut it = match &v {
        Value::Iter(s) => crate::iter::Iter::Shared(*s),
        Value::Instance(x) if x.class().find(i.syms.next).is_some() => crate::iter::Iter::User(v),
        _ => {
            return Err(bad_argument(
                i,
                "التالي",
                &v,
                span,
                "مكرر. أنشئه أولاً بـ: مكرر(القائمة)",
            ))
        }
    };
    match (i.advance(&mut it, span)?, a.get(1)) {
        (Some(v), _) => Ok(v),
        (None, Some(v)) => Ok(*v),
        (None, None) => Err(error(ErrorCode::STOP_ITERATION, "انتهت عناصر المكرر")
            .label(span, "لا يوجد عنصر تالٍ")
            .help("أعط قيمة بديلة: التالي(المكرر، عدم)")
            .into()),
    }
}

fn hash(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    Ok(Value::Int(i.hash(&v, span)?.0 as i64))
}

fn exit(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let code = match a.get(0) {
        None => 0,
        Some(Value::Int(n)) if (0..=255).contains(n) => *n,
        Some(v) => return Err(bad_argument(i, "اخرج", v, a.at(0), "عدد صحيح من ٠ إلى ٢٥٥")),
    };
    let d = error(ErrorCode::USER_ERROR, "طلب البرنامج الخروج").label(a.span, "هنا");
    let mut r: Box<Raise> = d.into();
    if let What::Native { class, extra, .. } = &mut r.what {
        *class = "خروج_النظام";
        extra.push(("الرمز", Value::Int(code)));
    }
    Err(r)
}

fn to_bool(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    match &v {
        Value::Bool(_) => Ok(v),
        Value::Str(s) => match normalize_ident(s.as_str().trim()).as_str() {
            "صح" => Ok(Value::Bool(true)),
            x if x == normalize_ident("خطأ") => Ok(Value::Bool(false)),
            _ => Err(error(
                ErrorCode::BAD_CONVERSION,
                "لا يمكن تحويل هذا النص إلى قيمة منطقية",
            )
            .label(span, "المقبول: \"صح\" أو \"خطأ\"")
            .into()),
        },
        _ => Err(bad_argument(
            i,
            "منطقي",
            &v,
            span,
            "\"صح\" أو \"خطأ\". وللمقارنة اكتب الشرط نفسه، مثل: س != ٠",
        )),
    }
}

fn print(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (mut sep, mut end) = (" ".to_owned(), "\n".to_owned());
    for (name, v, span) in a.named {
        let Some(s) = v.as_str() else {
            return Err(bad_argument(
                i,
                "اطبع",
                v,
                *span,
                "نص، لأنه يُطبع بين القيم أو بعدها",
            ));
        };
        if i.names.resolve(*name) == "فاصل" {
            sep = s.to_owned();
        } else {
            end = s.to_owned();
        }
    }
    let mut shown = vec![];
    for (v, at) in a.each() {
        shown.push(i.show(v, at)?);
    }
    i.write(&(shown.join(&sep) + &end), a.span)?;
    Ok(Value::Null)
}

fn input(i: &mut Runtime, a: &Args) -> Eval<Value> {
    if let Some(v) = a.get(0) {
        let prompt = i.show(v, a.at(0))?;
        i.write(&prompt, a.span)?;
    }
    let _ = i.out.flush();
    let mut line = String::new();
    READING.store(true, Ordering::Relaxed);
    let read = (i.input)(&mut line);
    READING.store(false, Ordering::Relaxed);
    let read = read.map_err(|e| {
        Box::new(
            error(ErrorCode::INPUT_ENDED, "تعذرت قراءة ما كُتب")
                .label(a.span, "هنا ينتظر البرنامج الإدخال")
                .help("تأكد أن الإدخال نص بترميز UTF-8")
                .note(format!("السبب من نظام التشغيل: {e}")),
        )
    })?;
    if read == 0 {
        return Err(raise(
            error(
                ErrorCode::INPUT_ENDED,
                "انتهى الإدخال قبل أن يحصل البرنامج على ما ينتظره",
            )
            .label(a.span, "هنا ينتظر البرنامج سطراً")
            .help("شغّل البرنامج من الطرفية واكتب الجواب، أو أضف سطراً آخر إلى ملف الإدخال"),
        ));
    }
    Ok(Value::text(
        line.strip_suffix('\n')
            .map_or(&*line, |l| l.strip_suffix('\r').unwrap_or(l)),
    ))
}

fn length(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    if let Value::Instance(x) = &v {
        if let Some(f) = x.class().find(i.syms.len) {
            let n = i.call_method(&v, &f, span, [])?;
            return match n {
                Value::Int(k) if k >= 0 => Ok(n),
                n => Err(error(
                    ErrorCode::TYPE_MISMATCH,
                    "الدالة «طول» يجب أن ترجع عدداً صحيحاً غير سالب",
                )
                .label(span, format!("الناتج هنا: {}", n.described()))
                .into()),
            };
        }
    }
    Ok(Value::Int(match v.base() {
        // بالمحارف لا بالبايتات: طول("مرحبا") خمسة.
        Value::Str(s) => s.get().len(),
        Value::List(l) => l.data.borrow().len(),
        Value::Tuple(t) => t.get().len(),
        Value::Dict(d) => d.data.borrow().len(),
        Value::Set(s) => s.data.borrow().len(),
        Value::Range(r) => return Ok(from_big(BigInt::from(r.get().len()))),
        _ => {
            let wants = "نص أو قائمة أو صف أو قاموس أو مجموعة أو مدى";
            return Err(bad_argument(i, "طول", &v, span, wants));
        }
    } as i64))
}

fn type_of(i: &mut Runtime, a: &Args) -> Eval<Value> {
    Ok(Value::Class(i.class_of(&first(a).0)))
}

fn to_text(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    if let Value::Str(_) = v {
        return Ok(v);
    }
    Ok(Value::text(i.show(&v, span)?))
}

fn bad_conversion(s: &str, span: Span, to: &str, example: &str) -> Diagnostic {
    let short: String = s.chars().take(30).collect();
    let dots = if short.len() < s.len() { "..." } else { "" };
    error(
        ErrorCode::BAD_CONVERSION,
        format!("لا يمكن تحويل النص \"{short}{dots}\" إلى {to}"),
    )
    .label(span, "هذا النص ليس عدداً مكتوباً بشكل صحيح")
    .help(format!("النص المقبول مثل: {example}"))
}

fn to_int(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    match &v {
        Value::Int(_) | Value::BigInt(_) => Ok(v),
        Value::Float(f) => Ok(from_big(BigInt::from_f64(f.trunc()).unwrap_or_default())),
        Value::Str(s) => match parse_int(&s.as_str()) {
            Some(n) => Ok(from_big(n)),
            None => {
                let d = bad_conversion(&s.as_str(), span, "عدد صحيح", "\"٤٢\" أو \"42\"");
                Err(raise(match parse_float(&s.as_str()) {
                    Some(_) => d.help("هذا عدد عشري، فاستخدم: عشري(...)"),
                    None => d,
                }))
            }
        },
        _ => Err(bad_argument(i, "عدد", &v, span, "نص أو عدد")),
    }
}

fn to_decimal(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    let result = match &v {
        Value::Str(s) => parse_float(&s.as_str()).ok_or_else(|| {
            Box::new(bad_conversion(
                &s.as_str(),
                span,
                "عدد عشري",
                "\"٣٫١٤\" أو \"3.14\"",
            ))
        })?,
        _ => to_float(&v).ok_or_else(|| bad_argument(i, "عشري", &v, span, "نص أو عدد"))?,
    };
    if result.is_finite() {
        return Ok(Value::Float(result));
    }
    Err(raise(
        error(ErrorCode::NUMBER_RANGE, "هذا العدد أكبر من أن يصبح عشرياً")
            .label(span, "عدد ضخم")
            .help("أكبر عدد عشري ممكن حوالي ١٫٨e٣٠٨"),
    ))
}

fn range(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let mut n = vec![];
    for (v, span) in a.each() {
        match v {
            Value::Int(x) => n.push(*x),
            Value::BigInt(_) => {
                return Err(raise(
                    error(ErrorCode::NUMBER_RANGE, "حدود المدى أكبر من اللازم")
                        .label(span, "عدد ضخم")
                        .help("استخدم عدداً أصغر من ٩ كوينتيليون (١٩ رقماً)"),
                ))
            }
            _ => return Err(bad_argument(i, "مدى", v, span, "عدد صحيح")),
        }
    }
    let (start, end, step) = match n[..] {
        [end] => (0, end, 1),
        [start, end] => (start, end, 1),
        [start, end, step, ..] => (start, end, step),
        [] => (0, 0, 1),
    };
    if step == 0 {
        let at = a.at(2);
        return Err(raise(
            error(ErrorCode::BAD_ARGUMENT, "خطوة المدى لا يمكن أن تكون صفراً")
                .label(at, "بهذه الخطوة لن يصل المدى إلى نهايته أبداً")
                .help("استخدم ١ للعد تصاعدياً، أو -١ للعد تنازلياً"),
        ));
    }
    Ok(Value::range(Range { start, end, step }))
}

fn set_digits(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let (v, span) = first(a);
    i.western = match &v {
        v if v.is_text("غربية") => true,
        v if v.is_text("مشرقية") => false,
        _ => {
            return Err(raise(
                error(ErrorCode::BAD_ARGUMENT, "نظام أرقام غير معروف")
                    .label(span, "المتاح: \"مشرقية\" أو \"غربية\"")
                    .help("مثال: ضبط_الأرقام(\"غربية\")"),
            ))
        }
    };
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// الأسماء تُقارن بعد التطبيع، فاسمان مختلفان في الكتابة قد يتعارضان.
    #[test]
    fn builtin_names_do_not_collide() {
        let mut names = Interner::new();
        let types = Types::new(&mut names);
        let (values, ids) = table(&mut names, &types);
        assert_eq!(values.len(), ids.len());
    }
}
