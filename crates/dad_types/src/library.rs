//! ما ترجعه الدوال المدمجة ودوال الأنواع المدمجة. ما ليس هنا يرجع «أي».

use crate::ty::Ty;

/// أسماء الأنواع التي تُكتب في التلميح، وكم نوعاً تأخذ بين القوسين.
pub(crate) const TYPES: &[(&str, usize)] = &[
    ("أي", 0),
    ("صحيح", 0),
    ("عشري", 0),
    ("عدد", 0),
    ("نص", 0),
    ("منطقي", 0),
    ("مدى", 0),
    ("بايتات", 0),
    ("قائمة", 1),
    ("مجموعة", 1),
    ("مكرر", 1),
    ("قاموس", 2),
    ("اختياري", 1),
    ("صف", usize::MAX),
];

/// دوال كل نوع مدمج، كما يعرفها وقت التشغيل.
pub struct Methods {
    pub ty: &'static str,
    /// بشكلها المطبَّع.
    pub names: Vec<String>,
}

/// ناتج دالة مدمجة من أنواع قيمها. الأسماء هنا بشكلها المطبَّع.
pub(crate) fn builtin(name: &str, args: &[Ty]) -> Ty {
    let first = args.first().cloned().unwrap_or(Ty::Any);
    let item = || first.item().unwrap_or(Ty::Any);
    match name {
        "اطبع" => Ty::Null,
        "اقرا" | "نص" | "تمثيل" => Ty::Str,
        "طول" | "عدد" | "صحيح" | "تجزئة" => Ty::Int,
        "عشري" => Ty::Float,
        "منطقي" | "هو_من" | "لديه_خاصية" | "اي" | "كل" => Ty::Bool,
        "مدى" => Ty::Range,
        "بايتات" => Ty::Bytes,
        "قائمة" if args.is_empty() => Ty::list(Ty::Unknown),
        "قائمة" | "مرتبة" | "رتب" => Ty::list(item()),
        "مجموعة" if args.is_empty() => Ty::Set(Box::new(Ty::Unknown)),
        "مجموعة" => Ty::Set(Box::new(item())),
        "صف" => Ty::Tuple(None),
        "قاموس" => Ty::Dict(Box::new(Ty::Any), Box::new(Ty::Any)),
        // «معكوس» ترجع قائمة لا مكرراً، ونصاً إن كان المعطى نصاً.
        "معكوس" if matches!(first, Ty::Str) => Ty::Str,
        "معكوس" => Ty::list(item()),
        "مكرر" => Ty::iter(item()),
        "مصفاة" => Ty::iter(args.get(1).and_then(Ty::item).unwrap_or(Ty::Any)),
        "خريطة" => Ty::iter(match args.first() {
            Some(Ty::Func(f)) => f.ret.clone(),
            _ => Ty::Any,
        }),
        "مرقمة" => Ty::iter(Ty::Tuple(Some(vec![Ty::Int, item()]))),
        "ادمج" => {
            let items = args.iter().map(|a| a.item().unwrap_or(Ty::Any));
            Ty::iter(Ty::Tuple(Some(items.collect())))
        }
        "مجموع" => match item() {
            t if t.is_number() && args.len() == 1 => t,
            _ => Ty::Any,
        },
        // أكبر(قائمة) أو أكبر(أ، ب)
        "اكبر" | "اصغر" if args.len() == 1 => item(),
        "اكبر" | "اصغر" => args.iter().cloned().reduce(Ty::join).unwrap_or(Ty::Any),
        _ => Ty::Any,
    }
}

/// ناتج دالة من دوال نوع مدمج، مثل: ق.مفاتيح()
pub(crate) fn method(on: &Ty, name: &str) -> Ty {
    match (on, name) {
        (Ty::Str, "قسم" | "اسطر") => Ty::list(Ty::Str),
        (Ty::Str, "ابحث" | "عد") => Ty::Int,
        (Ty::Str, "يبدا_بـ" | "ينتهي_بـ" | "هل_عدد" | "هل_حروف") => {
            Ty::Bool
        }
        (Ty::Str, "اربط" | "استبدل" | "قص" | "كبير" | "صغير" | "بلا_تشكيل" | "طبع" | "املا") => {
            Ty::Str
        }
        (Ty::Bytes, "نص" | "ست_عشري") => Ty::Str,
        (Ty::Bytes, "يبدا_بـ" | "ينتهي_بـ") => Ty::Bool,
        (Ty::List(_) | Ty::Tuple(_), "موقع" | "عد") => Ty::Int,
        (Ty::List(t), "اسحب") => (**t).clone(),
        (Ty::List(_), "اضف" | "ادرج" | "مد" | "احذف" | "رتب" | "اعكس" | "امسح") => {
            Ty::Null
        }
        (Ty::List(_) | Ty::Dict(..) | Ty::Set(_), "انسخ") => on.clone(),
        (Ty::Dict(k, _), "مفاتيح") => Ty::list((**k).clone()),
        (Ty::Dict(_, v), "قيم") => Ty::list((**v).clone()),
        (Ty::Dict(k, v), "عناصر") => {
            Ty::list(Ty::Tuple(Some(vec![(**k).clone(), (**v).clone()])))
        }
        (Ty::Dict(..) | Ty::Set(_), "يحتوي") => Ty::Bool,
        _ => Ty::Any,
    }
}
