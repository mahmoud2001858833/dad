//! دوال النصوص. النص ثابت، فكل دالة ترجع نصاً جديداً.

use crate::collections::method;
use crate::ops::error;
use crate::value::{Args, NativeFn, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_lexer::{digit_value, normalize_ident, strip_diacritics};

impl Runtime {
    fn this_text(&self, a: &Args) -> Eval<String> {
        match a.this.as_str() {
            Some(s) => Ok(s.to_owned()),
            None => Err(self.wrong_this(&a.this, a, "نص")),
        }
    }

    fn text_arg(&self, a: &Args, i: usize, name: &str) -> Eval<String> {
        match a.get(i).and_then(Value::as_str) {
            Some(s) => Ok(s.to_owned()),
            None => Err(self.bad(a, i, name, "نص")),
        }
    }
}

fn changed(i: &mut Runtime, a: &Args, f: impl FnOnce(&str) -> String) -> Eval<Value> {
    Ok(Value::text(f(&i.this_text(a)?)))
}

fn tested(i: &mut Runtime, a: &Args, f: impl FnOnce(&str) -> bool) -> Eval<Value> {
    Ok(Value::Bool(f(&i.this_text(a)?)))
}

fn list<'a>(parts: impl Iterator<Item = &'a str>) -> Value {
    Value::list(parts.map(Value::text).collect())
}

pub static METHODS: &[NativeFn] = &[
    method!(
        "قسّم",
        0,
        Some(1),
        "\"أ،ب\".قسّم(\"،\")",
        |i, a| {
            let s = i.this_text(a)?;
            if a.positional.is_empty() {
                return Ok(list(s.split_whitespace()));
            }
            let by = i.text_arg(a, 0, "قسّم")?;
            if by.is_empty() {
                return Err(error(ErrorCode::BAD_ARGUMENT, "الفاصل نص فارغ")
                    .label(a.at(0), "لا يمكن التقسيم عند لا شيء")
                    .help("للحصول على المحارف واحداً واحداً: قائمة(النص)")
                    .into());
            }
            Ok(list(s.split(&by)))
        }
    ),
    method!(
        "اربط",
        1,
        Some(1),
        "\"، \".اربط([\"أ\"، \"ب\"])",
        |i, a| {
            let by = i.this_text(a)?;
            let items = i.collect(a.get(0).unwrap_or(&Value::Null), a.at(0))?;
            let mut out = String::new();
            for (n, v) in items.iter().enumerate() {
                let Some(s) = v.as_str() else {
                    return Err(error(
                        ErrorCode::TYPE_MISMATCH,
                        format!("«اربط» تجمع النصوص، وفي القائمة {}", v.described()),
                    )
                    .label(a.at(0), format!("العنصر رقم {}", dad_span::eastern(n)))
                    .help("حوّل العناصر أولاً: [نص(س) لكل س في القائمة]")
                    .into());
                };
                if n > 0 {
                    out.push_str(&by);
                }
                out.push_str(&s);
            }
            Ok(Value::text(out))
        }
    ),
    method!(
        "استبدل",
        2,
        Some(2),
        "النص.استبدل(\"قديم\"، \"جديد\")",
        |i, a| {
            let (old, new) = (i.text_arg(a, 0, "استبدل")?, i.text_arg(a, 1, "استبدل")?);
            if old.is_empty() {
                return Err(error(ErrorCode::BAD_ARGUMENT, "النص المطلوب استبداله فارغ")
                    .label(a.at(0), "ماذا نستبدل؟")
                    .into());
            }
            changed(i, a, |s| s.replace(&old, &new))
        }
    ),
    method!(
        "قصّ",
        0,
        Some(1),
        "\"  مرحبا  \".قصّ()",
        |i, a| {
            if a.positional.is_empty() {
                return changed(i, a, |s| s.trim().to_owned());
            }
            let chars: Vec<char> = i.text_arg(a, 0, "قصّ")?.chars().collect();
            changed(i, a, |s| s.trim_matches(&chars[..]).to_owned())
        }
    ),
    method!(
        "يبدأ_بـ",
        1,
        Some(1),
        "\"مرحبا\".يبدأ_بـ(\"مر\")",
        |i, a| {
            let x = i.text_arg(a, 0, "يبدأ_بـ")?;
            tested(i, a, |s| s.starts_with(&x))
        }
    ),
    method!(
        "ينتهي_بـ",
        1,
        Some(1),
        "\"مرحبا\".ينتهي_بـ(\"با\")",
        |i, a| {
            let x = i.text_arg(a, 0, "ينتهي_بـ")?;
            tested(i, a, |s| s.ends_with(&x))
        }
    ),
    method!(
        "ابحث",
        1,
        Some(1),
        "\"مرحبا\".ابحث(\"ح\")",
        |i, a| {
            let (s, x) = (i.this_text(a)?, i.text_arg(a, 0, "ابحث")?);
            Ok(s.find(&x)
                .map_or(Value::Null, |b| Value::Int(s[..b].chars().count() as i64)))
        }
    ),
    method!(
        "عدّ",
        1,
        Some(1),
        "\"مرحبا\".عدّ(\"ا\")",
        |i, a| {
            let (s, x) = (i.this_text(a)?, i.text_arg(a, 0, "عدّ")?);
            Ok(Value::Int(s.matches(&x).count() as i64))
        }
    ),
    method!("كبير", 0, Some(0), "\"abc\".كبير()", |i, a| {
        changed(i, a, str::to_uppercase)
    }),
    method!("صغير", 0, Some(0), "\"ABC\".صغير()", |i, a| {
        changed(i, a, str::to_lowercase)
    }),
    method!("أسطر", 0, Some(0), "النص.أسطر()", |i, a| {
        Ok(list(i.this_text(a)?.lines()))
    }),
    method!(
        "بلا_تشكيل",
        0,
        Some(0),
        "\"مُحَمَّد\".بلا_تشكيل()",
        |i, a| { changed(i, a, strip_diacritics) }
    ),
    method!(
        "طبّع",
        0,
        Some(0),
        "\"أحمد\".طبّع() == \"احمد\".طبّع()",
        |i, a| { changed(i, a, normalize_ident) }
    ),
    method!(
        "هل_عدد",
        0,
        Some(0),
        "\"١٢٣\".هل_عدد()",
        |i, a| {
            tested(i, a, |s| {
                !s.is_empty() && s.chars().all(|c| digit_value(c).is_some())
            })
        }
    ),
    method!(
        "هل_حروف",
        0,
        Some(0),
        "\"سلام\".هل_حروف()",
        |i, a| {
            tested(i, a, |s| {
                let s = strip_diacritics(s);
                !s.is_empty() && s.chars().all(char::is_alphabetic)
            })
        }
    ),
    NativeFn {
        name: "املأ",
        min: 1,
        max: Some(2),
        named: &["الجهه", "الجهة"],
        func: fill,
        example: "\"٧\".املأ(٣، \"٠\") تعطي \"٠٠٧\"، والجهة: \"بداية\" أو \"نهاية\" أو \"وسط\"",
        method: true,
        doc: "",
        head: "",
    },
];

fn fill(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let s = i.this_text(a)?;
    let width = match a.get(0) {
        Some(Value::Int(n)) if *n <= 1 << 28 => usize::try_from(*n).unwrap_or(0),
        _ => return Err(i.bad(a, 0, "املأ", "عدد صحيح، هو الطول المطلوب")),
    };
    let with = match a.get(1) {
        Some(v) => v.as_str().map(|s| s.to_owned()),
        None => Some(" ".to_owned()),
    };
    let Some(with) = with.filter(|w| w.chars().count() == 1) else {
        return Err(i.bad(a, 1, "املأ", "نص من محرف واحد"));
    };
    let missing = width.saturating_sub(s.chars().count());
    let before = match a.named.first() {
        None => missing,
        Some((_, v, at)) => match v.as_str().as_deref() {
            Some("بداية") => missing,
            Some("نهاية") => 0,
            Some("وسط") => missing / 2,
            _ => {
                return Err(error(ErrorCode::BAD_ARGUMENT, "جهة غير معروفة")
                    .label(*at, "المتاح: \"بداية\" أو \"نهاية\" أو \"وسط\"")
                    .into())
            }
        },
    };
    let left = with.repeat(before);
    let right = with.repeat(missing - before);
    Ok(Value::text(format!("{left}{s}{right}")))
}
