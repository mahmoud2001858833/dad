//! الدوال المدمجة.

use crate::number::{parse_float, parse_int};
use crate::ops::{error, from_big, to_float};
use crate::value::{NativeFn, Range};
use crate::{Eval, Interp, RuntimeError, Value};
use dad_ast::Ident;
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span};
use num_bigint::BigInt;
use num_traits::FromPrimitive;

/// قيم الاستدعاء بعد حسابها، ومكان كل منها.
pub struct Args {
    pub span: Span,
    pub name: Span,
    pub positional: Vec<(Value, Span)>,
    pub named: Vec<(Ident, Value, Span)>,
}

pub static BUILTINS: &[NativeFn] = &[
    NativeFn {
        name: "اطبع",
        min: 0,
        max: None,
        named: &["فاصل", "نهاية"],
        func: print,
    },
    NativeFn {
        name: "اقرأ",
        min: 0,
        max: Some(1),
        named: &[],
        func: input,
    },
    NativeFn {
        name: "طول",
        min: 1,
        max: Some(1),
        named: &[],
        func: length,
    },
    NativeFn {
        name: "نوع",
        min: 1,
        max: Some(1),
        named: &[],
        func: type_of,
    },
    NativeFn {
        name: "نص",
        min: 1,
        max: Some(1),
        named: &[],
        func: to_text,
    },
    NativeFn {
        name: "عدد",
        min: 1,
        max: Some(1),
        named: &[],
        func: to_int,
    },
    NativeFn {
        name: "عشري",
        min: 1,
        max: Some(1),
        named: &[],
        func: to_decimal,
    },
    NativeFn {
        name: "مدى",
        min: 1,
        max: Some(3),
        named: &[],
        func: range,
    },
    NativeFn {
        name: "ضبط_الأرقام",
        min: 1,
        max: Some(1),
        named: &[],
        func: set_digits,
    },
];

pub const BUILTIN_NAMES: &[&str] = &[
    "اطبع",
    "اقرأ",
    "طول",
    "نوع",
    "نص",
    "عدد",
    "عشري",
    "مدى",
    "ضبط_الأرقام",
];

fn values(n: usize) -> String {
    match n {
        0 => "بلا قيم".into(),
        1 => "قيمة واحدة".into(),
        2 => "قيمتين".into(),
        3..=10 => format!("{} قيم", eastern(n)),
        _ => format!("{} قيمة", eastern(n)),
    }
}

impl Interp<'_> {
    pub(crate) fn check_args(&self, f: &NativeFn, a: &Args) -> Eval<()> {
        for (i, (name, _, _)) in a.named.iter().enumerate() {
            let shown = self.sm.text(name.span);
            let key = self.names.resolve(name.sym);
            if !f.named.contains(&key) {
                let mut d = error(
                    ErrorCode::BAD_ARITY,
                    format!("الدالة «{}» ليس فيها معامل اسمه «{shown}»", f.name),
                )
                .label(name.span, "اسم غير معروف لهذه الدالة");
                d = if f.named.is_empty() {
                    d.help("أعطها القيم بلا أسماء")
                } else {
                    d.help(format!("المتاح: {}", f.named.join("، ")))
                };
                return Err(Box::new(d));
            }
            if let Some((first, _, _)) = a.named[..i].iter().find(|(n, _, _)| n.sym == name.sym) {
                return Err(Box::new(
                    error(
                        ErrorCode::BAD_ARITY,
                        format!("المعامل «{shown}» أُعطي مرتين"),
                    )
                    .label(name.span, "المرة الثانية")
                    .secondary(first.span, "المرة الأولى")
                    .help("احذف واحدة منهما"),
                ));
            }
        }
        let n = a.positional.len();
        if n >= f.min && f.max.is_none_or(|m| n <= m) {
            return Ok(());
        }
        let wants = match f.max {
            Some(m) if m == f.min => values(m),
            Some(m) if f.min == 0 => format!("{} على الأكثر", values(m)),
            Some(m) => format!("من {} إلى {} قيم", eastern(f.min), eastern(m)),
            None => format!("{} على الأقل", values(f.min)),
        };
        let got = if n == 0 {
            "لم تأخذ أي قيمة".into()
        } else {
            format!("أخذت {}", values(n))
        };
        let at = a
            .positional
            .get(f.max.unwrap_or(usize::MAX))
            .map_or(a.span, |(_, s)| *s);
        let label = if n > f.min {
            "هذه القيمة زائدة"
        } else {
            "تنقص قيمة هنا"
        };
        Err(Box::new(
            error(
                ErrorCode::BAD_ARITY,
                format!("الدالة «{}» تحتاج {wants}، لكنها {got}", f.name),
            )
            .label(at, label)
            .help(usage(f.name)),
        ))
    }

    fn write(&mut self, text: &str, span: Span) -> Eval<()> {
        self.out.write_all(text.as_bytes()).map_err(|e| {
            Box::new(
                error(ErrorCode::INPUT_ENDED, "تعذرت الكتابة على الشاشة")
                    .label(span, "توقفت الطباعة هنا")
                    .note(format!("السبب من نظام التشغيل: {e}")),
            )
        })
    }
}

fn usage(name: &str) -> String {
    let example = match name {
        "اقرأ" => "اقرأ(\"ما اسمك؟ \")",
        "طول" => "طول(\"مرحبا\")",
        "نوع" => "نوع(٥)",
        "نص" => "نص(٥)",
        "عدد" => "عدد(\"٥\")",
        "عشري" => "عشري(\"٢٫٥\")",
        "مدى" => "مدى(٥) أو مدى(١، ١٠) أو مدى(١٠، ٠، -١)",
        "ضبط_الأرقام" => "ضبط_الأرقام(\"غربية\")",
        _ => "اطبع(\"مرحبا\")",
    };
    format!("مثال: {example}")
}

fn first(a: Args) -> (Value, Span) {
    let span = a.span;
    a.positional
        .into_iter()
        .next()
        .unwrap_or((Value::Null, span))
}

fn bad_argument(name: &str, v: &Value, span: Span, wants: &str) -> RuntimeError {
    Box::new(
        error(
            ErrorCode::BAD_ARGUMENT,
            format!("الدالة «{name}» لا تقبل قيمة من نوع «{}»", v.type_name()),
        )
        .label(span, format!("المطلوب هنا: {wants}"))
        .help(usage(name)),
    )
}

fn print(i: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let (mut sep, mut end) = (" ".to_owned(), "\n".to_owned());
    for (name, v, span) in &a.named {
        let Value::Str(s) = v else {
            return Err(bad_argument(
                "اطبع",
                v,
                *span,
                "نص، لأنه يُطبع بين القيم أو بعدها",
            ));
        };
        if i.names.resolve(name.sym) == "فاصل" {
            sep = s.to_string();
        } else {
            end = s.to_string();
        }
    }
    let shown: Vec<String> = a
        .positional
        .iter()
        .map(|(v, _)| v.display(i.western))
        .collect();
    i.write(&(shown.join(&sep) + &end), a.span)?;
    Ok(Value::Null)
}

fn input(i: &mut Interp<'_>, a: Args) -> Eval<Value> {
    if let Some((v, _)) = a.positional.first() {
        i.write(&v.display(i.western), a.span)?;
    }
    let _ = i.out.flush();
    let mut line = String::new();
    let read = i.input.read_line(&mut line).map_err(|e| {
        Box::new(
            error(ErrorCode::INPUT_ENDED, "تعذرت قراءة ما كُتب")
                .label(a.span, "هنا ينتظر البرنامج الإدخال")
                .help("تأكد أن الإدخال نص بترميز UTF-8")
                .note(format!("السبب من نظام التشغيل: {e}")),
        )
    })?;
    if read == 0 {
        return Err(Box::new(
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

fn length(_: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let (v, span) = first(a);
    match &v {
        // بالمحارف لا بالبايتات: طول("مرحبا") خمسة.
        Value::Str(s) => Ok(Value::Int(s.chars().count() as i64)),
        Value::Range(r) => Ok(from_big(BigInt::from(r.len()))),
        _ => Err(bad_argument("طول", &v, span, "نص أو مدى")),
    }
}

fn type_of(_: &mut Interp<'_>, a: Args) -> Eval<Value> {
    Ok(Value::text(first(a).0.type_name()))
}

fn to_text(i: &mut Interp<'_>, a: Args) -> Eval<Value> {
    Ok(Value::text(first(a).0.display(i.western)))
}

fn bad_conversion(s: &str, span: Span, to: &str, example: &str) -> dad_diagnostics::Diagnostic {
    let short: String = s.chars().take(30).collect();
    let dots = if short.len() < s.len() { "..." } else { "" };
    error(
        ErrorCode::BAD_CONVERSION,
        format!("لا يمكن تحويل النص \"{short}{dots}\" إلى {to}"),
    )
    .label(span, "هذا النص ليس عدداً مكتوباً بشكل صحيح")
    .help(format!("النص المقبول مثل: {example}"))
}

fn to_int(_: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let (v, span) = first(a);
    match &v {
        Value::Int(_) | Value::BigInt(_) => Ok(v),
        Value::Float(f) => Ok(from_big(BigInt::from_f64(f.trunc()).unwrap_or_default())),
        Value::Str(s) => match parse_int(s) {
            Some(n) => Ok(from_big(n)),
            None => {
                let d = bad_conversion(s, span, "عدد صحيح", "\"٤٢\" أو \"42\"");
                Err(Box::new(match parse_float(s) {
                    Some(_) => d.help("هذا عدد عشري، فاستخدم: عشري(...)"),
                    None => d,
                }))
            }
        },
        _ => Err(bad_argument("عدد", &v, span, "نص أو عدد")),
    }
}

fn to_decimal(_: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let (v, span) = first(a);
    let result = match &v {
        Value::Str(s) => parse_float(s)
            .ok_or_else(|| Box::new(bad_conversion(s, span, "عدد عشري", "\"٣٫١٤\" أو \"3.14\"")))?,
        _ => to_float(&v).ok_or_else(|| bad_argument("عشري", &v, span, "نص أو عدد"))?,
    };
    if result.is_finite() {
        return Ok(Value::Float(result));
    }
    Err(Box::new(
        error(ErrorCode::NUMBER_RANGE, "هذا العدد أكبر من أن يصبح عشرياً")
            .label(span, "عدد ضخم")
            .help("أكبر عدد عشري ممكن حوالي ١٫٨e٣٠٨"),
    ))
}

fn range(_: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let mut n = vec![];
    for (v, span) in &a.positional {
        match v {
            Value::Int(x) => n.push(*x),
            Value::BigInt(_) => {
                return Err(Box::new(
                    error(ErrorCode::NUMBER_RANGE, "حدود المدى أكبر من اللازم")
                        .label(*span, "عدد ضخم")
                        .help("استخدم عدداً أصغر من ٩ كوينتيليون (١٩ رقماً)"),
                ))
            }
            _ => return Err(bad_argument("مدى", v, *span, "عدد صحيح")),
        }
    }
    let (start, end, step) = match n[..] {
        [end] => (0, end, 1),
        [start, end] => (start, end, 1),
        [start, end, step, ..] => (start, end, step),
        [] => (0, 0, 1),
    };
    if step == 0 {
        let at = a.positional.get(2).map_or(a.span, |(_, s)| *s);
        return Err(Box::new(
            error(ErrorCode::BAD_ARGUMENT, "خطوة المدى لا يمكن أن تكون صفراً")
                .label(at, "بهذه الخطوة لن يصل المدى إلى نهايته أبداً")
                .help("استخدم ١ للعد تصاعدياً، أو -١ للعد تنازلياً"),
        ));
    }
    Ok(Value::Range(Range { start, end, step }))
}

fn set_digits(i: &mut Interp<'_>, a: Args) -> Eval<Value> {
    let (v, span) = first(a);
    i.western = match &v {
        Value::Str(s) if &**s == "غربية" => true,
        Value::Str(s) if &**s == "مشرقية" => false,
        _ => {
            return Err(Box::new(
                error(ErrorCode::BAD_ARGUMENT, "نظام أرقام غير معروف")
                    .label(span, "المتاح: \"مشرقية\" أو \"غربية\"")
                    .help(usage("ضبط_الأرقام")),
            ))
        }
    };
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_list_matches_table() {
        assert_eq!(
            BUILTINS.iter().map(|f| f.name).collect::<Vec<_>>(),
            BUILTIN_NAMES
        );
    }
}
