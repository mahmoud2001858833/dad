//! النوع «بايتات»: محتوى خام لا نعرف معناه، مثل صورة أو ملف مضغوط. ثابت كالنص.

use crate::collections::method;
use crate::encoding::{Encoding, NAMES};
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Blob, Gc, NativeFn, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span};

/// أطول ما يُعرض كاملاً. ملف كامل في رسالة خطأ لا ينفع أحداً.
const SHOWN: usize = 32;

pub fn shown(b: &[u8], western: bool) -> String {
    let numbers = b.iter().take(SHOWN).map(u8::to_string);
    let numbers = numbers.collect::<Vec<_>>().join("، ");
    crate::number::western_to(
        match b.len() {
            0 => "بايتات()".into(),
            n if n <= SHOWN => format!("بايتات([{numbers}])"),
            n => format!("<بايتات طولها {n}: {numbers}، …>"),
        },
        western,
    )
}

/// أول مكان لـ `part` في `all`.
pub fn find(all: &[u8], part: &[u8]) -> Option<usize> {
    let Some((first, _)) = part.split_first() else {
        return Some(0);
    };
    let mut from = 0;
    while let Some(at) = all.get(from..)?.iter().position(|b| b == first) {
        let at = from + at;
        if all[at..].starts_with(part) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

impl Runtime {
    fn encoding(&self, a: &Args, i: usize) -> Eval<Encoding> {
        let mut given = a.get(i).map(|v| (*v, a.at(i)));
        if let Some((name, v, at)) = a.named.first() {
            if self.names.resolve(*name) != "الترميز" || given.is_some() {
                return Err(error(
                    ErrorCode::BAD_ARITY,
                    format!("لا معامل هنا باسم «{}»", self.names.shown(*name)),
                )
                .label(*at, "المتاح: الترميز، مرة واحدة")
                .into());
            }
            given = Some((*v, *at));
        }
        let Some((v, at)) = given else {
            return Ok(Encoding::Utf8);
        };
        let Some(name) = v.as_str() else {
            return Err(self.not_accepted("الترميز", &v, at, "نص").into());
        };
        Encoding::named(&name).ok_or_else(|| {
            error(
                ErrorCode::BAD_ARGUMENT,
                format!("الترميز «{}» غير معروف", &*name),
            )
            .label(at, "هنا")
            .help(format!("المتاح: {NAMES}"))
            .into()
        })
    }

    fn this_bytes(&self, a: &Args) -> Eval<Gc<Blob>> {
        match a.this {
            Value::Bytes(b) => Ok(b),
            v => Err(self.wrong_this(&v, a, "بايتات")),
        }
    }

    fn bytes_arg(&self, a: &Args, name: &str) -> Eval<Gc<Blob>> {
        match a.get(0) {
            Some(Value::Bytes(b)) => Ok(*b),
            _ => Err(self.bad(a, 0, name, "بايتات")),
        }
    }

    /// بايت واحد من عدد.
    fn byte(&self, v: &Value, at: Span) -> Eval<u8> {
        if let Value::Int(n) = v {
            if let Ok(b) = u8::try_from(*n) {
                return Ok(b);
            }
        }
        let shown = v.simple(self.western);
        Err(Box::<Raise>::from(
            error(
                ErrorCode::BAD_ARGUMENT,
                format!(
                    "البايت عدد صحيح من ٠ إلى ٢٥٥، لا {}",
                    shown.unwrap_or_else(|| v.described().into_owned())
                ),
            )
            .label(at, "تعذر تحويل هذا إلى بايتات"),
        ))
    }
}

pub fn make(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let Some(v) = a.get(0).copied() else {
        return Ok(Value::bytes(vec![]));
    };
    let at = a.at(0);
    match v {
        Value::Bytes(_) => Ok(v),
        Value::Str(s) => {
            let e = i.encoding(a, 1)?;
            match e.encode(&s.as_str(), false) {
                Ok(b) => Ok(Value::bytes(b.into_owned())),
                Err(c) => Err(error(
                    ErrorCode::FILE_ENCODING,
                    format!("المحرف «{c}» لا يوجد في هذا الترميز"),
                )
                .label(at, "تعذر تحويل النص")
                .help("الترميز الافتراضي utf-8 فيه كل المحارف")
                .into()),
            }
        }
        v if v.is_number() => Err(error(ErrorCode::BAD_ARGUMENT, "«بايتات» لا تقبل عدداً وحده")
            .label(at, "المطلوب: نص أو قائمة أعداد من ٠ إلى ٢٥٥")
            .help("لبايت واحد: بايتات([٦٥])")
            .into()),
        v => {
            let items = i.collect(&v, at)?;
            let made: Eval<Vec<u8>> = items.iter().map(|x| i.byte(x, at)).collect();
            made.map(Value::bytes)
        }
    }
}

pub static METHODS: &[NativeFn] = &[
    NativeFn {
        name: "نص",
        min: 0,
        max: Some(1),
        named: &["الترميز"],
        func: |i, a| {
            let b = i.this_bytes(a)?;
            let e = i.encoding(a, 0)?;
            let made = e.decode(&b.get());
            made.map(Value::text).map_err(|at| {
                error(
                    ErrorCode::FILE_ENCODING,
                    "هذه البايتات ليست نصاً بالترميز المطلوب",
                )
                .label(a.span, format!("أول بايت لا يصلح رقمه {}", eastern(at)))
                .help("إن كانت صورة أو ملفاً مضغوطاً فلا نص فيها، فاستعملها كما هي")
                .into()
            })
        },
        example: "البايتات.نص() أو البايتات.نص(الترميز = \"windows-1256\")",
        method: true,
        doc: "",
        head: "",
    },
    method!(
        "ست_عشري",
        0,
        Some(0),
        "البايتات.ست_عشري()",
        |i, a| {
            let b = i.this_bytes(a)?;
            let b = b.get();
            Ok(Value::text(
                b.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            ))
        }
    ),
    method!(
        "يبدأ_بـ",
        1,
        Some(1),
        "البايتات.يبدأ_بـ(بايتات([١٣٧، ٨٠]))",
        |i, a| {
            let (b, x) = (i.this_bytes(a)?, i.bytes_arg(a, "يبدأ_بـ")?);
            let yes = b.get().starts_with(&x.get());
            Ok(Value::Bool(yes))
        }
    ),
    method!(
        "ينتهي_بـ",
        1,
        Some(1),
        "البايتات.ينتهي_بـ(بايتات(\"\\n\"))",
        |i, a| {
            let (b, x) = (i.this_bytes(a)?, i.bytes_arg(a, "ينتهي_بـ")?);
            let yes = b.get().ends_with(&x.get());
            Ok(Value::Bool(yes))
        }
    ),
    method!(
        "ابحث",
        1,
        Some(1),
        "البايتات.ابحث(بايتات(\":\"))",
        |i, a| {
            let (b, x) = (i.this_bytes(a)?, i.bytes_arg(a, "ابحث")?);
            let at = find(&b.get(), &x.get());
            Ok(at.map_or(Value::Null, |n| Value::Int(n as i64)))
        }
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding() {
        for (all, part, at) in [
            ("aab", "ab", Some(1)),
            ("aab", "", Some(0)),
            ("", "a", None),
            ("aaa", "b", None),
            ("ab", "abc", None),
            ("xaab", "aab", Some(1)),
        ] {
            assert_eq!(find(all.as_bytes(), part.as_bytes()), at, "{all} {part}");
        }
    }
}
