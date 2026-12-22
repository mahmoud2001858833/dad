//! العمليات على القيم. لا تحويل صامت بين الأنواع: ما ليس له معنى واضح خطأ.

use crate::{Eval, Interp, Value};
use dad_ast::{BinOp, CmpOp, Expr, ExprKind};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::Span;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;
use std::rc::Rc;

/// أكبر عدد من البتات لنتيجة أس، وأكبر طول لنص مكرر. يمنعان استهلاك الذاكرة كلها بسطر واحد.
const MAX_BITS: u64 = 1 << 26;
const MAX_TEXT: usize = 1 << 28;

pub fn error(code: ErrorCode, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message).at_runtime()
}

pub fn from_big(n: BigInt) -> Value {
    n.to_i64()
        .map_or_else(|| Value::BigInt(Rc::new(n)), Value::Int)
}

fn to_big(v: &Value) -> Option<BigInt> {
    match v {
        Value::Int(n) => Some(BigInt::from(*n)),
        Value::BigInt(n) => Some((**n).clone()),
        _ => None,
    }
}

pub fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::BigInt(n) => n.to_f64(),
        Value::Float(v) => Some(*v),
        _ => None,
    }
}

/// مقارنة دقيقة حتى بين صحيح كبير وعشري. None مع NaN وغير الأعداد.
fn compare_numbers(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Float(f), _) => compare_big_float(&to_big(b)?, *f).map(Ordering::reverse),
        (_, Value::Float(f)) => compare_big_float(&to_big(a)?, *f),
        _ => Some(to_big(a)?.cmp(&to_big(b)?)),
    }
}

fn compare_big_float(n: &BigInt, f: f64) -> Option<Ordering> {
    let floor = BigInt::from_f64(f.floor())?;
    Some(n.cmp(&floor).then(if f.fract() == 0.0 {
        Ordering::Equal
    } else {
        Ordering::Less
    }))
}

pub fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Range(a), Value::Range(b)) => a == b,
        (Value::Native(a), Value::Native(b)) => std::ptr::eq(*a, *b),
        _ => compare_numbers(a, b) == Some(Ordering::Equal),
    }
}

/// اسم المتغير كما كتبه المستخدم، إن كان التعبير اسماً.
fn name_of(e: &Expr, i: &Interp<'_>) -> Option<String> {
    matches!(e.kind, ExprKind::Name(_)).then(|| i.sm.text(e.span).to_owned())
}

impl Interp<'_> {
    pub(crate) fn binary(
        &self,
        op: BinOp,
        a: &Value,
        b: &Value,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Eval<Value> {
        let span = lhs.span.to(rhs.span);
        match (op, a, b) {
            (BinOp::Add, Value::Str(x), Value::Str(y)) => {
                return Ok(Value::text(format!("{x}{y}")))
            }
            (BinOp::Mul, Value::Str(s), n @ (Value::Int(_) | Value::BigInt(_)))
            | (BinOp::Mul, n @ (Value::Int(_) | Value::BigInt(_)), Value::Str(s)) => {
                return repeat(s, n, span)
            }
            _ if a.is_number() && b.is_number() => {}
            _ => return Err(self.type_mismatch(op, a, b, lhs, rhs)),
        }
        if matches!(op, BinOp::Div | BinOp::FloorDiv | BinOp::Rem) && to_float(b) == Some(0.0) {
            return Err(self.division_by_zero(op, span, rhs));
        }
        if let (Value::Int(x), Value::Int(y)) = (a, b) {
            if let Some(v) = small(op, *x, *y) {
                return Ok(v);
            }
        }
        match (to_big(a), to_big(b)) {
            (Some(x), Some(y)) => self.big(op, x, y, span, lhs),
            _ => self.float(
                op,
                to_float(a).unwrap_or(f64::NAN),
                to_float(b).unwrap_or(f64::NAN),
                span,
                lhs,
            ),
        }
    }

    fn big(&self, op: BinOp, x: BigInt, y: BigInt, span: Span, lhs: &Expr) -> Eval<Value> {
        Ok(from_big(match op {
            BinOp::Add => x + y,
            BinOp::Sub => x - y,
            BinOp::Mul if x.bits() + y.bits() > MAX_BITS => return Err(too_large(span)),
            BinOp::Mul => x * y,
            BinOp::FloorDiv => x.div_floor(&y),
            BinOp::Rem => x.mod_floor(&y),
            BinOp::Div => return finite(divide_big(x, y), span),
            BinOp::Pow if y.is_negative() => {
                let (x, y) = (
                    x.to_f64().unwrap_or(f64::INFINITY),
                    y.to_f64().unwrap_or(f64::NEG_INFINITY),
                );
                return self.float(BinOp::Pow, x, y, span, lhs);
            }
            BinOp::Pow => {
                // ٠ و ١ و ‎-١ لا تكبر مهما كان الأس.
                if x.bits() <= 1 {
                    let odd = y.is_odd();
                    return Ok(Value::Int(match x.to_i64() {
                        Some(0) => i64::from(y.is_zero()),
                        Some(-1) if odd => -1,
                        _ => 1,
                    }));
                }
                match y.to_u32() {
                    Some(e) if (x.bits() - 1).saturating_mul(u64::from(e)) <= MAX_BITS => x.pow(e),
                    _ => return Err(too_large(span)),
                }
            }
        }))
    }

    fn float(&self, op: BinOp, x: f64, y: f64, span: Span, lhs: &Expr) -> Eval<Value> {
        let v = match op {
            BinOp::Add => x + y,
            BinOp::Sub => x - y,
            BinOp::Mul => x * y,
            BinOp::Div => x / y,
            BinOp::FloorDiv => ((x - floor_mod(x, y)) / y).round(),
            BinOp::Rem => floor_mod(x, y),
            BinOp::Pow if x == 0.0 && y < 0.0 => return Err(self.division_by_zero(op, span, lhs)),
            BinOp::Pow => {
                let v = x.powf(y);
                if v.is_nan() {
                    return Err(Box::new(
                        error(ErrorCode::NUMBER_RANGE, "لا يوجد ناتج حقيقي لهذه العملية")
                            .label(span, "عدد سالب مرفوع إلى أس كسري")
                            .help("جذر العدد السالب ليس عدداً حقيقياً. تأكد أن الأساس موجب"),
                    ));
                }
                v
            }
        };
        finite(v, span)
    }

    fn division_by_zero(&self, op: BinOp, span: Span, zero: &Expr) -> Box<Diagnostic> {
        let name = name_of(zero, self);
        let label = match &name {
            Some(n) => format!("قيمة «{n}» هنا صفر"),
            None if matches!(zero.kind, ExprKind::Int(_) | ExprKind::Float(_)) => {
                "لا يمكن القسمة على صفر".to_owned()
            }
            None => "المقسوم عليه هنا يساوي صفراً".to_owned(),
        };
        let label = if op == BinOp::Pow {
            "رفع الصفر إلى أس سالب يعني القسمة على صفر".to_owned()
        } else {
            label
        };
        let mut d = error(ErrorCode::DIV_ZERO, "قسمة على صفر").label(span, label);
        if let (Some(n), true) = (name, op != BinOp::Pow) {
            d = d.help(format!("تحقق قبل القسمة: إذا {n} != ٠"));
        } else {
            d = d.help("غيّر المقسوم عليه إلى عدد آخر، أو تحقق من قيمته قبل القسمة");
        }
        Box::new(d)
    }

    fn type_mismatch(
        &self,
        op: BinOp,
        a: &Value,
        b: &Value,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Box<Diagnostic> {
        let (verb, and) = match op {
            BinOp::Add => ("جمع", "و"),
            BinOp::Sub => ("الطرح بين", "و"),
            BinOp::Mul => ("ضرب", "في "),
            BinOp::Div | BinOp::FloorDiv => ("قسمة", "على "),
            BinOp::Rem => ("حساب باقي قسمة", "على "),
            BinOp::Pow => ("رفع", "إلى أس "),
        };
        let (ta, tb) = (a.described(), b.described());
        let mut d = error(
            ErrorCode::TYPE_MISMATCH,
            format!("لا يمكن {verb} {ta} {and}{tb}"),
        )
        .label(
            lhs.span.to(rhs.span),
            format!("النوعان: «{}» و«{}»", a.type_name(), b.type_name()),
        );
        let text = |v: &Value| matches!(v, Value::Str(_));
        if op == BinOp::Add && (text(a) != text(b)) {
            // نعرض الاستيفاء بالجزء الذي كتبه المستخدم إن كان قصيراً.
            let other = if text(a) { rhs } else { lhs };
            let shown = self.sm.text(other.span);
            let shown = if shown.chars().count() <= 20 && !shown.contains(['"', '\n', '«']) {
                shown
            } else {
                "القيمة"
            };
            d = d.help(format!(
                "لوضع قيمة داخل نص استخدم الاستيفاء: \"... {{{shown}}} ...\""
            ));
            let looks_numeric =
                |v: &Value| matches!(v, Value::Str(s) if crate::number::parse_float(s).is_some());
            if looks_numeric(a) || looks_numeric(b) {
                d = d.help("إن كان النص يحتوي عدداً وتريد الحساب به، فحوّله أولاً: عدد(...)");
            }
        }
        if op != BinOp::Add && (text(a) || text(b)) {
            d = d.help("للحساب حوّل النص إلى عدد أولاً: عدد(...) أو عشري(...)");
        }
        for (v, e) in [(a, lhs), (b, rhs)] {
            if let (Value::Null, Some(n)) = (v, name_of(e, self)) {
                d = d.note(format!("قيمة «{n}» هنا عدم"));
            }
        }
        Box::new(d)
    }

    pub(crate) fn compare(
        &self,
        op: CmpOp,
        a: &Value,
        b: &Value,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Eval<bool> {
        let ordered = |test: fn(Ordering) -> bool| {
            let ord = match (a, b) {
                (Value::Str(x), Value::Str(y)) => Some(x.cmp(y)),
                _ => compare_numbers(a, b),
            };
            ord.map(test).ok_or_else(|| {
                let msg = format!("لا يمكن المقارنة بين {} و{} بـ {}", a.described(), b.described(), op.text());
                Box::new(
                    error(ErrorCode::TYPE_MISMATCH, msg)
                        .label(lhs.span.to(rhs.span), "نوعان لا ترتيب بينهما")
                        .help("المقارنة بالترتيب تكون بين عددين أو بين نصين. لتحويل نص إلى عدد استخدم: عدد(...)"),
                )
            })
        };
        match op {
            CmpOp::Eq => Ok(equal(a, b)),
            CmpOp::NotEq => Ok(!equal(a, b)),
            CmpOp::Lt => ordered(Ordering::is_lt),
            CmpOp::Gt => ordered(Ordering::is_gt),
            CmpOp::LtEq => ordered(Ordering::is_le),
            CmpOp::GtEq => ordered(Ordering::is_ge),
            CmpOp::Is => Ok(a.type_name() == b.type_name() && equal(a, b)),
            CmpOp::IsNot => Ok(a.type_name() != b.type_name() || !equal(a, b)),
            CmpOp::In => self.contains(b, a, rhs, lhs),
            CmpOp::NotIn => self.contains(b, a, rhs, lhs).map(|x| !x),
        }
    }

    fn contains(&self, inside: &Value, item: &Value, inside_e: &Expr, item_e: &Expr) -> Eval<bool> {
        match (inside, item) {
            (Value::Str(s), Value::Str(part)) => Ok(s.contains(&**part)),
            (Value::Str(_), _) => Err(Box::new(
                error(
                    ErrorCode::TYPE_MISMATCH,
                    format!("لا يمكن البحث عن {} داخل نص", item.described()),
                )
                .label(item_e.span, "المطلوب هنا: نص")
                .help("حوّل القيمة إلى نص أولاً: نص(...)"),
            )),
            (Value::Range(r), Value::Int(n)) => Ok(r.contains(*n)),
            (Value::Range(r), Value::Float(v)) => Ok(v.fract() == 0.0
                && BigInt::from_f64(*v)
                    .and_then(|n| n.to_i64())
                    .is_some_and(|n| r.contains(n))),
            (Value::Range(_), _) => Ok(false),
            _ => Err(Box::new(
                error(
                    ErrorCode::TYPE_MISMATCH,
                    format!("«في» لا تعمل مع {}", inside.described()),
                )
                .label(inside_e.span, "لا يمكن البحث داخل هذه القيمة")
                .help("تعمل «في» مع النصوص والمدى"),
            )),
        }
    }

    pub(crate) fn negate(&self, v: &Value, negative: bool, e: &Expr, span: Span) -> Eval<Value> {
        match v {
            _ if v.is_number() && !negative => Ok(v.clone()),
            Value::Int(n) => Ok(n
                .checked_neg()
                .map_or_else(|| from_big(-BigInt::from(*n)), Value::Int)),
            Value::BigInt(n) => Ok(from_big(-(**n).clone())),
            Value::Float(x) => Ok(Value::Float(-x)),
            _ => Err(Box::new(
                error(
                    ErrorCode::TYPE_MISMATCH,
                    format!("الإشارة لا تأتي قبل {}", v.described()),
                )
                .label(span, format!("نوع القيمة «{}»", v.type_name()))
                .help(match name_of(e, self) {
                    Some(n) => format!("تأكد أن «{n}» عدد"),
                    None => "الإشارة السالبة والموجبة للأعداد فقط".into(),
                }),
            )),
        }
    }

    /// يتأكد أن القيمة صح أو خطأ فعلاً، ويقترح الشرط الصحيح حسب نوعها.
    pub(crate) fn boolean(&self, v: &Value, e: &Expr) -> Eval<bool> {
        if let Value::Bool(b) = v {
            return Ok(*b);
        }
        let d = error(ErrorCode::CONDITION_NOT_BOOL, "الشرط يجب أن يكون صح أو خطأ")
            .label(e.span, format!("هذه القيمة {}", v.described()));
        let Some(shown) = name_of(e, self) else {
            return Err(Box::new(d.help("اكتب مقارنة، مثل: العمر > ١٨")));
        };
        let suggestion = match v {
            Value::Str(_) => format!("طول({shown}) > ٠"),
            Value::Null => format!("{shown} هو عدم"),
            Value::Range(_) => format!("طول({shown}) > ٠"),
            Value::Native(_) => format!("{shown}(...)"),
            _ => format!("{shown} != ٠"),
        };
        Err(Box::new(d.help(format!("هل تقصد: {suggestion}"))))
    }
}

/// المسار السريع. None عند الفيضان، فننتقل إلى الأعداد الكبيرة.
fn small(op: BinOp, x: i64, y: i64) -> Option<Value> {
    // تحويل العددين إلى عشري دقيق فقط ضمن ٥٣ بتاً.
    const EXACT: u64 = 1 << 53;
    match op {
        BinOp::Add => x.checked_add(y).map(Value::Int),
        BinOp::Sub => x.checked_sub(y).map(Value::Int),
        BinOp::Mul => x.checked_mul(y).map(Value::Int),
        BinOp::Div if x.unsigned_abs() <= EXACT && y.unsigned_abs() <= EXACT => {
            Some(Value::Float(x as f64 / y as f64))
        }
        BinOp::Div => None,
        BinOp::FloorDiv => (y != -1).then(|| Value::Int(Integer::div_floor(&x, &y))),
        BinOp::Rem => Some(Value::Int(if y == -1 {
            0
        } else {
            Integer::mod_floor(&x, &y)
        })),
        BinOp::Pow => u32::try_from(y)
            .ok()
            .and_then(|e| x.checked_pow(e))
            .map(Value::Int),
    }
}

/// قسمة صحيحين كبيرين إلى أقرب عشري، حتى لو كان كل منهما أكبر من أن يصبح عشرياً.
fn divide_big(x: BigInt, y: BigInt) -> f64 {
    // نزيح حتى يكون للناتج ٦٤ بتاً أو أكثر، ثم نجعل آخر بت شاهداً على الباقي ليصح التقريب.
    let shift = 66 - (x.bits() as i64 - y.bits() as i64);
    let (n, d) = if shift >= 0 {
        (x << shift as u64, y)
    } else {
        (x, y << (-shift) as u64)
    };
    let (q, r) = n.div_mod_floor(&d);
    let q: BigInt = (q << 1u32) + if r.is_zero() { 0 } else { 1 };
    let v = q.to_f64().unwrap_or(f64::NAN);
    // نقسم على دفعتين حتى لا يصبح المعامل نفسه صفراً أو لا نهاية.
    let e = -(shift + 1);
    let half = (e / 2) as i32;
    v * 2f64.powi(half) * 2f64.powi(e as i32 - half)
}

/// باقٍ إشارته من إشارة المقسوم عليه، كما في Python.
fn floor_mod(x: f64, y: f64) -> f64 {
    let r = x % y;
    if r != 0.0 && (r < 0.0) != (y < 0.0) {
        r + y
    } else {
        r
    }
}

fn finite(v: f64, span: Span) -> Eval<Value> {
    if v.is_finite() {
        Ok(Value::Float(v))
    } else {
        Err(too_large(span))
    }
}

fn too_large(span: Span) -> Box<Diagnostic> {
    Box::new(
        error(ErrorCode::NUMBER_RANGE, "الناتج أكبر مما يمكن حسابه")
            .label(span, "ناتج هذه العملية ضخم جداً")
            .help("العدد العشري لا يتجاوز ١٫٨e٣٠٨، والصحيح محدود بذاكرة الجهاز"),
    )
}

fn repeat(s: &str, n: &Value, span: Span) -> Eval<Value> {
    let times = match n {
        Value::Int(n) => usize::try_from(*n).unwrap_or(if *n < 0 { 0 } else { usize::MAX }),
        Value::BigInt(n) if n.is_negative() => 0,
        _ => usize::MAX,
    };
    if s.is_empty() {
        return Ok(Value::text(""));
    }
    match s.len().checked_mul(times) {
        Some(len) if len <= MAX_TEXT => Ok(Value::text(s.repeat(times))),
        _ => Err(Box::new(
            error(ErrorCode::NUMBER_RANGE, "النص الناتج أطول من اللازم")
                .label(span, "عدد مرات التكرار كبير جداً")
                .help("قلل عدد مرات التكرار"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(s: &str) -> BigInt {
        s.parse().unwrap()
    }

    #[test]
    fn big_division_is_correctly_rounded() {
        assert_eq!(
            divide_big(big("9007199254740993"), big("1")),
            9007199254740992.0
        );
        assert_eq!(divide_big(big("10").pow(400), big("10").pow(399)), 10.0);
        assert_eq!(divide_big(big("1"), big("3")), 1.0 / 3.0);
        assert_eq!(divide_big(big("-7"), big("2")), -3.5);
        assert_eq!(
            divide_big(big("9223372036854775807"), big("3")),
            3074457345618258602.333
        );
        assert_eq!(divide_big(big("0"), big("5")), 0.0);
        assert!(divide_big(big("10").pow(400), big("1")).is_infinite());
    }

    #[test]
    fn big_against_float() {
        let n = Value::Int(9007199254740993);
        let f = Value::Float(9007199254740992.0);
        assert_eq!(compare_numbers(&n, &f), Some(Ordering::Greater));
        assert_eq!(compare_numbers(&f, &n), Some(Ordering::Less));
        assert_eq!(
            compare_numbers(&Value::Int(1), &Value::Float(1.5)),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_numbers(&Value::Int(-1), &Value::Float(-1.5)),
            Some(Ordering::Greater)
        );
        assert!(equal(&Value::Int(1), &Value::Float(1.0)));
    }

    #[test]
    fn integer_edges_do_not_overflow() {
        assert!(small(BinOp::Add, i64::MAX, 1).is_none());
        assert!(small(BinOp::FloorDiv, i64::MIN, -1).is_none());
        assert!(matches!(
            small(BinOp::Rem, i64::MIN, -1),
            Some(Value::Int(0))
        ));
        assert!(matches!(
            small(BinOp::FloorDiv, -7, 2),
            Some(Value::Int(-4))
        ));
        assert!(matches!(small(BinOp::Rem, -7, 2), Some(Value::Int(1))));
    }
}
