//! العمليات على القيم. لا تحويل صامت بين الأنواع: ما ليس له معنى واضح خطأ.

use crate::foreign::is_foreign;
use crate::raise::Raise;
use crate::value::{same, KeySet, Map, Shared, Value};
use crate::{Eval, Runtime};
use dad_ast::{BinOp, CmpOp};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::keyword;
use dad_span::Span;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};
use std::cmp::Ordering;

/// أكبر عدد من البتات لنتيجة أس، وأكبر طول لنص مكرر. يمنعان استهلاك الذاكرة كلها بسطر واحد.
const MAX_BITS: u64 = 1 << 26;
const MAX_TEXT: usize = 1 << 28;
/// أكبر عدد عناصر نبنيه دفعة واحدة.
pub const MAX_ITEMS: usize = 1 << 27;

pub fn error(code: ErrorCode, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message).at_runtime()
}

pub fn from_big(n: BigInt) -> Value {
    n.to_i64().map_or_else(|| Value::big(n), Value::Int)
}

fn to_big(v: &Value) -> Option<BigInt> {
    match v {
        Value::Int(n) => Some(BigInt::from(*n)),
        Value::BigInt(n) => Some(n.get().clone()),
        _ => None,
    }
}

pub fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Int(n) => Some(*n as f64),
        Value::BigInt(n) => n.get().to_f64(),
        Value::Float(v) => Some(*v),
        _ => None,
    }
}

/// مقارنة دقيقة حتى بين صحيح كبير وعشري. None مع NaN وغير الأعداد.
pub fn compare_numbers(a: &Value, b: &Value) -> Option<Ordering> {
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

/// «هو»: القيمة نفسها ومن النوع نفسه. `same` لا تخلط نوعين إلا الصحيح والعشري.
fn identical(a: &Value, b: &Value) -> bool {
    matches!(a, Value::Float(_)) == matches!(b, Value::Float(_)) && same(a, b)
}

/// اسم المتغير كما كتبه المستخدم، إن كان في هذا المكان اسم وحده.
fn name_of(span: Span, i: &Runtime) -> Option<String> {
    let text = i.sm.text(span);
    let name = text
        .chars()
        .all(|c| c == '_' || unicode_name(c))
        .then(|| text.to_owned())?;
    let first = name.chars().next()?;
    (dad_lexer::digit_value(first).is_none()
        && keyword(&dad_lexer::normalize_ident(&name)).is_none())
    .then_some(name)
}

fn unicode_name(c: char) -> bool {
    c.is_alphanumeric() || ('\u{0640}'..='\u{0652}').contains(&c)
}

/// اسم العامل كما يعرّفه الصنف: `عامل +`.
fn operator(op: &str) -> String {
    format!("عامل {op}")
}

impl Runtime {
    /// العامل كما عرّفه صنف الكائن.
    fn defined(&self, v: &Value, op: &str) -> Option<Value> {
        // الاسم نص جديد، فلا نبنيه إلا لكائن.
        let Value::Instance(i) = v else { return None };
        i.class().find(self.names.find(&operator(op))?)
    }

    pub fn equal(&mut self, a: &Value, b: &Value, span: Span) -> Eval<bool> {
        for (x, y) in [(a, b), (b, a)] {
            let Value::Instance(i) = x else { continue };
            if let Some(f) = i.class().find(self.syms.eq) {
                let v = self.call_method(x, &f, span, [*y])?;
                return self.answer(&v, "عامل ==", span);
            }
        }
        if is_foreign(a) || is_foreign(b) {
            return self.foreign_test(CmpOp::Eq, a, b, span);
        }
        if same(a, b) {
            return Ok(!matches!((a, b), (Value::Float(x), _) if x.is_nan()));
        }
        // المقارنة تستدعي شيفرة المستخدم، فلا نستعير القائمة أثناءها.
        match (a.base(), b.base()) {
            (Value::List(x), Value::List(y)) => {
                if x.same(y) {
                    return Ok(true);
                }
                let (x, y) = (x.data.borrow().clone(), y.data.borrow().clone());
                self.all_equal(&x, &y, span)
            }
            (Value::Tuple(x), Value::Tuple(y)) => self.all_equal(&x.get(), &y.get(), span),
            (Value::Dict(x), Value::Dict(y)) => {
                if x.same(y) {
                    return Ok(true);
                }
                if x.data.borrow().len() != y.data.borrow().len() {
                    return Ok(false);
                }
                let pairs: Vec<_> = x
                    .data
                    .borrow()
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();
                for (k, v) in pairs {
                    let k = self.known_key(&y, k, span)?;
                    let other = y.data.borrow().get(&k).copied();
                    let Some(other) = other else { return Ok(false) };
                    if !self.deeper(span, |i| i.equal(&v, &other, span))? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Value::Set(x), Value::Set(y)) => {
                if x.same(y) {
                    return Ok(true);
                }
                if x.data.borrow().len() != y.data.borrow().len() {
                    return Ok(false);
                }
                let items: Vec<_> = x.data.borrow().iter().cloned().collect();
                for k in items {
                    let k = self.set_key(&y, k, span)?;
                    if !y.data.borrow().contains(&k) {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn all_equal(&mut self, a: &[Value], b: &[Value], span: Span) -> Eval<bool> {
        if a.len() != b.len() {
            return Ok(false);
        }
        for (x, y) in a.iter().zip(b) {
            if !self.deeper(span, |i| i.equal(x, y, span))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// نتيجة دالة خاصة يجب أن تكون منطقية.
    pub fn answer(&self, v: &Value, name: &str, span: Span) -> Eval<bool> {
        match v {
            Value::Bool(b) => Ok(*b),
            _ => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("«{name}» يجب أن ترجع صح أو خطأ"),
            )
            .label(span, format!("الناتج هنا: {}", v.described()))
            .into()),
        }
    }

    pub fn binary(&mut self, op: BinOp, a: &Value, b: &Value, lhs: Span, rhs: Span) -> Eval<Value> {
        let span = lhs.to(rhs);
        if let (Value::Int(x), Value::Int(y)) = (a, b) {
            if *y != 0 || !matches!(op, BinOp::Div | BinOp::FloorDiv | BinOp::Rem) {
                if let Some(v) = small(op, *x, *y) {
                    return Ok(v);
                }
            }
        }
        if let Some(f) = self.defined(a, op.text()) {
            return self.call_method(a, &f, span, [*b]);
        }
        if is_foreign(a) || is_foreign(b) {
            return self.foreign_binary(op, a, b, span);
        }
        match (op, a.base(), b.base()) {
            (BinOp::Add, Value::Str(x), Value::Str(y)) => {
                return Ok(Value::joined(&x.get(), &y.as_str()))
            }
            (BinOp::Mul, Value::Str(s), n @ (Value::Int(_) | Value::BigInt(_)))
            | (BinOp::Mul, n @ (Value::Int(_) | Value::BigInt(_)), Value::Str(s)) => {
                return repeat(&s.as_str(), &n, span)
            }
            (BinOp::Add, Value::Bytes(x), Value::Bytes(y)) => {
                return Ok(Value::bytes([&x.get()[..], &y.get()[..]].concat()))
            }
            (BinOp::Add, Value::List(x), Value::List(y)) => {
                let mut all = x.data.borrow().clone();
                all.extend(y.data.borrow().iter().cloned());
                return Ok(Value::list(all));
            }
            (BinOp::Add, Value::Tuple(x), Value::Tuple(y)) => {
                return Ok(Value::tuple([&x.get()[..], &y.get()[..]].concat()))
            }
            (BinOp::Mul, Value::List(x), Value::Int(n)) => {
                let x = x.data.borrow();
                return times(&x, n, span).map(Value::list);
            }
            (BinOp::Mul, Value::Tuple(x), Value::Int(n)) => {
                return times(&x.get(), n, span).map(Value::tuple)
            }
            (BinOp::Union | BinOp::Intersect | BinOp::Sub, Value::Set(x), Value::Set(y)) => {
                let mut out: KeySet = x.data.borrow().clone();
                let other: Vec<_> = y.data.borrow().iter().cloned().collect();
                let mut common = KeySet::default();
                for k in other {
                    let k = self.set_key(&x, k, span)?;
                    match op {
                        BinOp::Union => {
                            out.insert(k);
                        }
                        BinOp::Sub => {
                            out.shift_remove(&k);
                        }
                        _ if x.data.borrow().contains(&k) => {
                            common.insert(k);
                        }
                        _ => {}
                    }
                }
                if op == BinOp::Intersect {
                    out.retain(|k| common.contains(k));
                }
                return Ok(Value::Set(Shared::new(out)));
            }
            (BinOp::Union | BinOp::Intersect, ..) => {}
            _ if a.is_number() && b.is_number() => {
                if matches!(op, BinOp::Div | BinOp::FloorDiv | BinOp::Rem)
                    && to_float(b) == Some(0.0)
                {
                    return Err(self.division_by_zero(op, span, rhs));
                }
                return match (to_big(a), to_big(b)) {
                    (Some(x), Some(y)) => self.big(op, x, y, span, lhs),
                    _ => self.float(
                        op,
                        to_float(a).unwrap_or(f64::NAN),
                        to_float(b).unwrap_or(f64::NAN),
                        span,
                        lhs,
                    ),
                };
            }
            _ => {}
        }
        Err(self.type_mismatch(op, a, b, lhs, rhs))
    }

    fn big(&self, op: BinOp, x: BigInt, y: BigInt, span: Span, lhs: Span) -> Eval<Value> {
        Ok(from_big(match op {
            // المجموعات عولجت قبل الوصول إلى هنا.
            BinOp::Union | BinOp::Intersect => x,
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

    fn float(&self, op: BinOp, x: f64, y: f64, span: Span, lhs: Span) -> Eval<Value> {
        let v = match op {
            BinOp::Union | BinOp::Intersect => x,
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
                    return Err(
                        error(ErrorCode::NUMBER_RANGE, "لا يوجد ناتج حقيقي لهذه العملية")
                            .label(span, "عدد سالب مرفوع إلى أس كسري")
                            .help("جذر العدد السالب ليس عدداً حقيقياً. تأكد أن الأساس موجب")
                            .into(),
                    );
                }
                v
            }
        };
        finite(v, span)
    }

    fn division_by_zero(&self, op: BinOp, span: Span, zero: Span) -> Box<Raise> {
        let name = name_of(zero, self);
        let label = match &name {
            Some(n) => format!("قيمة «{n}» هنا صفر"),
            None if crate::number::parse_float(self.sm.text(zero)).is_some() => {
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
        d.into()
    }

    fn type_mismatch(&self, op: BinOp, a: &Value, b: &Value, lhs: Span, rhs: Span) -> Box<Raise> {
        let (verb, and) = match op {
            BinOp::Add => ("جمع", "و"),
            BinOp::Sub => ("الطرح بين", "و"),
            BinOp::Mul => ("ضرب", "في "),
            BinOp::Div | BinOp::FloorDiv => ("قسمة", "على "),
            BinOp::Rem => ("حساب باقي قسمة", "على "),
            BinOp::Pow => ("رفع", "إلى أس "),
            BinOp::Union => ("حساب اتحاد", "و"),
            BinOp::Intersect => ("حساب تقاطع", "و"),
        };
        let (ta, tb) = (a.described(), b.described());
        let mut d = error(
            ErrorCode::TYPE_MISMATCH,
            format!("لا يمكن {verb} {ta} {and}{tb}"),
        )
        .label(
            lhs.to(rhs),
            format!("النوعان: «{}» و«{}»", a.type_name(), b.type_name()),
        );
        let text = |v: &Value| matches!(v, Value::Str(_));
        if op == BinOp::Add && (text(a) != text(b)) {
            // نعرض الاستيفاء بالجزء الذي كتبه المستخدم إن كان قصيراً.
            let other = if text(a) { rhs } else { lhs };
            let shown = self.sm.text(other);
            let shown = if shown.chars().count() <= 20 && !shown.contains(['"', '\n', '«']) {
                shown
            } else {
                "القيمة"
            };
            let looks_numeric = |v: &Value| matches!(v, Value::Str(s) if crate::number::parse_float(&s.as_str()).is_some());
            if looks_numeric(a) || looks_numeric(b) {
                d = d.help("إن كان النص يحتوي عدداً وتريد الحساب به، فحوّله أولاً: عدد(...)");
            }
            d = d.help(format!(
                "لوضع قيمة داخل نص استخدم الاستيفاء: \"... {{{shown}}} ...\""
            ));
        }
        if op != BinOp::Add && (text(a) || text(b)) {
            d = d.help("للحساب حوّل النص إلى عدد أولاً: عدد(...) أو عشري(...)");
        }
        if matches!(op, BinOp::Union | BinOp::Intersect) {
            d = d.help(format!(
                "«{}» بين المجموعات فقط، مثل: مجموعة([١، ٢]) {0} مجموعة([٢، ٣])",
                op.text()
            ));
        }
        if let Value::Instance(i) = a {
            d = d.help(format!(
                "ليعمل مع كائنات «{}»، عرّف في الصنف: عامل {} (ذات، آخر)",
                i.class().info().name,
                op.text()
            ));
        } else if self.defined(b, op.text()).is_some() {
            d = d.help("العامل معرّف في صنف الطرف الثاني، فاجعل كائنه أولاً");
        }
        for (v, e) in [(a, lhs), (b, rhs)] {
            if let (Value::Null, Some(n)) = (v, name_of(e, self)) {
                d = d.note(format!("قيمة «{n}» هنا عدم"));
            }
        }
        d.into()
    }

    pub fn compare(&mut self, op: CmpOp, a: &Value, b: &Value, lhs: Span, rhs: Span) -> Eval<bool> {
        let span = lhs.to(rhs);
        match op {
            CmpOp::Eq => self.equal(a, b, span),
            CmpOp::NotEq => {
                if let Value::Instance(i) = a {
                    if let Some(f) = i.class().find(self.syms.ne) {
                        let v = self.call_method(a, &f, span, [*b])?;
                        return self.answer(&v, "عامل !=", span);
                    }
                }
                self.equal(a, b, span).map(|x| !x)
            }
            CmpOp::Lt | CmpOp::Gt | CmpOp::LtEq | CmpOp::GtEq => self.ordered(op, a, b, lhs, rhs),
            CmpOp::Is => Ok(identical(a, b)),
            CmpOp::IsNot => Ok(!identical(a, b)),
            CmpOp::In => self.contains(b, a, rhs, lhs),
            CmpOp::NotIn => self.contains(b, a, rhs, lhs).map(|x| !x),
        }
    }

    fn ordered(&mut self, op: CmpOp, a: &Value, b: &Value, lhs: Span, rhs: Span) -> Eval<bool> {
        let span = lhs.to(rhs);
        let test = |o: Ordering| match op {
            CmpOp::Lt => o.is_lt(),
            CmpOp::Gt => o.is_gt(),
            CmpOp::LtEq => o.is_le(),
            _ => o.is_ge(),
        };
        // أ > ب تعمل أيضاً إن كان الصنف يعرّف < وحده.
        let flipped = match op {
            CmpOp::Lt => ">",
            CmpOp::Gt => "<",
            CmpOp::LtEq => ">=",
            _ => "<=",
        };
        // التعهد يخص استدعاء عامل المقارنة نفسه، فهنا لا نحمل إلا ما أعطانا إياه المستدعي.
        let trusted = self.heap.trusted();
        for (x, y, name) in [(a, b, op.text()), (b, a, flipped)] {
            if let Some(f) = self.defined(x, name) {
                self.heap.trust(trusted);
                let v = self.call_method(x, &f, span, [*y])?;
                return self.answer(&v, &operator(name), span);
            }
        }
        if is_foreign(a) || is_foreign(b) {
            return self.foreign_test(op, a, b, span);
        }
        let pair = match (a.base(), b.base()) {
            (Value::Str(x), Value::Str(y)) => return Ok(test(x.as_str().cmp(&*y.as_str()))),
            (Value::Bytes(x), Value::Bytes(y)) => return Ok(test(x.get().cmp(&*y.get()))),
            (Value::List(x), Value::List(y)) => {
                Some((x.data.borrow().clone(), y.data.borrow().clone()))
            }
            (Value::Tuple(x), Value::Tuple(y)) => Some((x.get().clone(), y.get().clone())),
            _ => None,
        };
        // بين المجموعات: أ <= ب تعني أن كل عناصر أ في ب.
        if let (Value::Set(x), Value::Set(y)) = (a.base(), b.base()) {
            let (small, big) = match op {
                CmpOp::Lt | CmpOp::LtEq => (x, y),
                _ => (y, x),
            };
            let strict = matches!(op, CmpOp::Lt | CmpOp::Gt);
            let (n, m) = (small.data.borrow().len(), big.data.borrow().len());
            if n > m || strict && n == m {
                return Ok(false);
            }
            let keys = small.data.borrow().clone();
            for k in keys {
                let k = self.set_key(&big, k, span)?;
                if !big.data.borrow().contains(&k) {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        // القوائم والصفوف كترتيب المعجم: أول عنصر مختلف يحسم.
        if let Some((x, y)) = pair {
            for (x, y) in x.iter().zip(&y) {
                if !self.deeper(span, |i| i.equal(x, y, span))? {
                    return self.deeper(span, |i| i.ordered(op, x, y, lhs, rhs));
                }
            }
            return Ok(test(x.len().cmp(&y.len())));
        }
        if let Some(o) = compare_numbers(a, b) {
            return Ok(test(o));
        }
        if a.is_number() && b.is_number() {
            return Ok(false); // ليس عدداً (NaN) لا يُرتَّب
        }
        let msg = format!(
            "لا يمكن المقارنة بين {} و{} بـ {}",
            a.described(),
            b.described(),
            op.text()
        );
        let mut d = error(ErrorCode::TYPE_MISMATCH, msg).label(span, "نوعان لا ترتيب بينهما");
        d = match a {
            Value::Instance(i) => d.help(format!(
                "ليصبح الترتيب ممكناً، عرّف في الصنف «{}»: عامل < (ذات، آخر)",
                i.class().info().name
            )),
            _ => d.help(
                "المقارنة بالترتيب تكون بين عددين أو بين نصين. لتحويل نص إلى عدد استخدم: عدد(...)",
            ),
        };
        Err(d.into())
    }

    pub fn contains(
        &mut self,
        inside: &Value,
        item: &Value,
        inside_at: Span,
        item_at: Span,
    ) -> Eval<bool> {
        if let Value::Instance(i) = inside {
            let user = i.class().find_owner(self.syms.contains);
            if let Some((f, true)) = user {
                let v = self.call_method(inside, &f, inside_at, [*item])?;
                return self.answer(&v, "يحتوي", inside_at);
            }
        }
        if is_foreign(inside) {
            return self.foreign_contains(inside, item, inside_at);
        }
        match (inside.base(), item) {
            (Value::Str(s), Value::Str(part)) => Ok(s.as_str().contains(&*part.as_str())),
            (Value::Str(_), _) => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("لا يمكن البحث عن {} داخل نص", item.described()),
            )
            .label(item_at, "المطلوب هنا: نص")
            .help("حوّل القيمة إلى نص أولاً: نص(...)")
            .into()),
            (Value::Bytes(b), Value::Bytes(part)) => {
                Ok(crate::bytes::find(&b.get(), &part.get()).is_some())
            }
            (Value::Bytes(b), Value::Int(n)) => {
                Ok(u8::try_from(*n).is_ok_and(|n| b.get().contains(&n)))
            }
            (Value::Bytes(_), _) => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("لا يمكن البحث عن {} داخل بايتات", item.described()),
            )
            .label(item_at, "المطلوب هنا: بايتات أو عدد")
            .help("حوّل النص أولاً: بايتات(\"...\")")
            .into()),
            (Value::Range(r), Value::Int(n)) => Ok(r.get().contains(*n)),
            (Value::Range(r), Value::Float(v)) => Ok(v.fract() == 0.0
                && BigInt::from_f64(*v)
                    .and_then(|n| n.to_i64())
                    .is_some_and(|n| r.get().contains(n))),
            (Value::Range(_), _) => Ok(false),
            (Value::Dict(d), _) => {
                let k = self.key(item, item_at)?;
                let k = self.known_key(&d, k, item_at)?;
                Ok(d.data.borrow().contains_key(&k))
            }
            (Value::Set(s), _) => {
                let k = self.key(item, item_at)?;
                let k = self.set_key(&s, k, item_at)?;
                Ok(s.data.borrow().contains(&k))
            }
            (Value::List(_) | Value::Tuple(_) | Value::Iter(_) | Value::Instance(_), _) => {
                let iterable = match inside {
                    Value::Instance(i) if i.inner().is_none() => {
                        i.class().find(self.syms.iter).is_some()
                    }
                    _ => true,
                };
                if !iterable {
                    return Err(self.not_container(inside, inside_at));
                }
                let mut it = self.iterate(inside, inside_at, false)?;
                while let Some(v) = self.advance(&mut it, inside_at)? {
                    if self.equal(&v, item, inside_at)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            _ => Err(self.not_container(inside, inside_at)),
        }
    }

    fn not_container(&self, v: &Value, at: Span) -> Box<Raise> {
        let d = error(
            ErrorCode::TYPE_MISMATCH,
            format!("«في» لا تعمل مع {}", v.described()),
        )
        .label(at, "لا يمكن البحث داخل هذه القيمة");
        match v {
            Value::Instance(_) => d.help("عرّف في الصنف: دالة يحتوي(ذات، العنصر)").into(),
            _ => d
                .help("تعمل «في» مع القوائم والصفوف والقواميس والمجموعات والنصوص والمدى")
                .into(),
        }
    }

    pub fn negate(&mut self, v: &Value, negative: bool, at: Span, span: Span) -> Eval<Value> {
        if let (Value::Instance(i), true) = (v, negative) {
            if let Some(f) = i.class().find(self.syms.neg) {
                return self.call_method(v, &f, span, []);
            }
        }
        if is_foreign(v) {
            return self.ask(if negative { "neg" } else { "pos" }, &[*v], span);
        }
        match v {
            _ if v.is_number() && !negative => Ok(*v),
            Value::Int(n) => Ok(n
                .checked_neg()
                .map_or_else(|| from_big(-BigInt::from(*n)), Value::Int)),
            Value::BigInt(n) => Ok(from_big(-n.get().clone())),
            Value::Float(x) => Ok(Value::Float(-x)),
            _ => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("الإشارة لا تأتي قبل {}", v.described()),
            )
            .label(span, format!("نوع القيمة «{}»", v.type_name()))
            .help(match name_of(at, self) {
                Some(n) => format!("تأكد أن «{n}» عدد"),
                None => "الإشارة السالبة والموجبة للأعداد فقط".into(),
            })
            .into()),
        }
    }

    /// يتأكد أن القيمة صح أو خطأ فعلاً، ويقترح الشرط الصحيح حسب نوعها.
    pub fn boolean(&self, v: &Value, at: Span) -> Eval<bool> {
        if let Value::Bool(b) = v {
            return Ok(*b);
        }
        let d = error(ErrorCode::CONDITION_NOT_BOOL, "الشرط يجب أن يكون صح أو خطأ")
            .label(at, format!("هذه القيمة {}", v.described()));
        if is_foreign(v) {
            return Err(d
                .help("مقارنة مصفوفة تعطي جواباً لكل عنصر. لجواب واحد ضعها بين قوسين وبعدها .any() أو .all()")
                .help("ولغير المصفوفات: منطقي(القيمة)")
                .into());
        }
        let Some(shown) = name_of(at, self) else {
            return Err(d.help("اكتب مقارنة، مثل: العمر > ١٨").into());
        };
        let suggestion = match v {
            Value::Str(_)
            | Value::Bytes(_)
            | Value::Range(_)
            | Value::List(_)
            | Value::Tuple(_)
            | Value::Dict(_)
            | Value::Set(_) => format!("طول({shown}) > ٠"),
            Value::Null => format!("{shown} هو عدم"),
            // «طالما صحيح»: اسم النوع بدل القيمة.
            Value::Class(_) if shown == "صحيح" => "صح".into(),
            Value::Instance(_) => format!("{shown} ليس هو عدم"),
            Value::Native(_) | Value::Function(_) | Value::Bound(_) => format!("{shown}(...)"),
            _ => format!("{shown} != ٠"),
        };
        Err(d.help(format!("هل تقصد: {suggestion}")).into())
    }
}

/// نسخ متتالية من العناصر. العدد السالب يعطي فارغاً.
/// قائمة أو قاموس أو مجموعة، أو صف فيه شيء منها.
fn holds_mutable(v: &Value) -> bool {
    match v {
        Value::List(_) | Value::Dict(_) | Value::Set(_) => true,
        Value::Tuple(t) => t.get().iter().any(holds_mutable),
        _ => false,
    }
}

/// نسخة لا تشارك الأصل قوائمه وقواميسه. كائنات الأصناف تبقى هي نفسها.
fn fresh(v: &Value, depth: usize) -> Value {
    if depth > 100 || !holds_mutable(v) {
        return *v;
    }
    let one = |v: &Value| fresh(v, depth + 1);
    match v {
        Value::List(l) => {
            let all = l.data.borrow().iter().map(one).collect();
            Value::list(all)
        }
        Value::Tuple(t) => {
            let all = t.get().iter().map(one).collect();
            Value::tuple(all)
        }
        Value::Dict(d) => {
            let from = d.data.borrow();
            let all: Map = from.iter().map(|(k, v)| (k.clone(), one(v))).collect();
            Value::Dict(Shared::new(all))
        }
        Value::Set(s) => Value::Set(Shared::new(s.data.borrow().clone())),
        _ => *v,
    }
}

fn times(items: &[Value], n: i64, span: Span) -> Eval<Vec<Value>> {
    let n = usize::try_from(n.max(0)).unwrap_or(usize::MAX);
    match items.len().checked_mul(n) {
        Some(len) if len <= MAX_ITEMS => {
            let mut out = Vec::with_capacity(len);
            let nested = items.iter().any(holds_mutable);
            for i in 0..n {
                match nested && i > 0 {
                    // [[٠] * ٣] * ٣: كل صف مستقل، فتغيير واحد لا يغيّر البقية.
                    true => out.extend(items.iter().map(|v| fresh(v, 0))),
                    false => out.extend_from_slice(items),
                }
                if items.is_empty() {
                    break;
                }
            }
            Ok(out)
        }
        _ => Err(too_many(span)),
    }
}

/// أقرب مفتاح نصي لما كتبه المستخدم.
pub fn nearest(wanted: &str, all: &[String]) -> Option<String> {
    let near = dad_diagnostics::closest(wanted, all.iter().map(String::as_str))?;
    Some(near.to_owned())
}

pub fn too_many(span: Span) -> Box<Raise> {
    error(ErrorCode::NUMBER_RANGE, "عدد العناصر أكبر من اللازم")
        .label(span, "لا تتسع الذاكرة لكل هذه العناصر معاً")
        .help("مرّ عليها بحلقة «لكل» دون جمعها في قائمة")
        .into()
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
        BinOp::Union | BinOp::Intersect => None,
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

fn too_large(span: Span) -> Box<Raise> {
    error(ErrorCode::NUMBER_RANGE, "الناتج أكبر مما يمكن حسابه")
        .label(span, "ناتج هذه العملية ضخم جداً")
        .help("العدد العشري لا يتجاوز ١٫٨e٣٠٨، والصحيح محدود بذاكرة الجهاز")
        .into()
}

fn repeat(s: &str, n: &Value, span: Span) -> Eval<Value> {
    let times = match n {
        Value::Int(n) => usize::try_from(*n).unwrap_or(if *n < 0 { 0 } else { usize::MAX }),
        Value::BigInt(n) if n.get().is_negative() => 0,
        _ => usize::MAX,
    };
    if s.is_empty() {
        return Ok(Value::text(""));
    }
    match s.len().checked_mul(times) {
        Some(len) if len <= MAX_TEXT => Ok(Value::text(s.repeat(times))),
        _ => Err(error(ErrorCode::NUMBER_RANGE, "النص الناتج أطول من اللازم")
            .label(span, "عدد مرات التكرار كبير جداً")
            .help("قلل عدد مرات التكرار")
            .into()),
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
        assert!(same(&Value::Int(1), &Value::Float(1.0)));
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
