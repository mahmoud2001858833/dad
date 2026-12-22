use crate::number::{format_float, western_to};
use crate::Interp;
use num_bigint::BigInt;
use std::rc::Rc;

/// قيمة وقت التشغيل.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// خارج نطاق i64 دائماً، فلكل عدد تمثيل واحد.
    BigInt(Rc<BigInt>),
    Float(f64),
    Str(Rc<str>),
    Range(Range),
    Native(&'static NativeFn),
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

    pub fn iter(self) -> impl Iterator<Item = i64> {
        let mut next = Some(self.start);
        (0..self.len()).map_while(move |_| {
            let n = next?;
            next = n.checked_add(self.step);
            Some(n)
        })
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
    pub func: fn(&mut Interp<'_>, crate::builtins::Args) -> crate::Eval<Value>,
}

impl std::fmt::Debug for NativeFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NativeFn({})", self.name)
    }
}

impl Value {
    pub fn text(s: impl Into<Rc<str>>) -> Value {
        Value::Str(s.into())
    }

    /// اسم النوع كما يرجعه نوع().
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "عدم",
            Value::Bool(_) => "منطقي",
            Value::Int(_) | Value::BigInt(_) => "صحيح",
            Value::Float(_) => "عشري",
            Value::Str(_) => "نص",
            Value::Range(_) => "مدى",
            Value::Native(_) => "دالة",
        }
    }

    /// وصف النوع داخل جملة في رسالة خطأ.
    pub fn described(&self) -> &'static str {
        match self {
            Value::Null => "عدم",
            Value::Bool(_) => "قيمة منطقية",
            Value::Int(_) | Value::BigInt(_) => "عدد صحيح",
            Value::Float(_) => "عدد عشري",
            Value::Str(_) => "نص",
            Value::Range(_) => "مدى",
            Value::Native(_) => "دالة",
        }
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::BigInt(_) | Value::Float(_))
    }

    /// القيمة كما تُطبع.
    pub fn display(&self, western: bool) -> String {
        match self {
            Value::Null => "عدم".into(),
            Value::Bool(true) => "صح".into(),
            Value::Bool(false) => "خطأ".into(),
            Value::Int(n) => western_to(n.to_string(), western),
            Value::BigInt(n) => western_to(n.to_string(), western),
            Value::Float(v) => western_to(format_float(*v), western),
            Value::Str(s) => s.to_string(),
            Value::Range(r) => {
                let step = if r.step == 1 {
                    String::new()
                } else {
                    format!("، {}", r.step)
                };
                western_to(format!("مدى({}، {}{step})", r.start, r.end), western)
            }
            Value::Native(f) => format!("<دالة {}>", f.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(start: i64, end: i64, step: i64) -> Range {
        Range { start, end, step }
    }

    #[test]
    fn range_length_matches_iteration() {
        for x in [
            r(0, 5, 1),
            r(1, 10, 3),
            r(10, 0, -3),
            r(5, 5, 1),
            r(5, 0, 1),
            r(0, 1, 100),
        ] {
            assert_eq!(x.len() as usize, x.iter().count(), "{x:?}");
            for n in -2..12 {
                assert_eq!(x.contains(n), x.iter().any(|v| v == n), "{x:?} {n}");
            }
        }
    }

    #[test]
    fn range_at_the_edge_of_i64() {
        let x = r(i64::MAX - 2, i64::MAX, 5);
        assert_eq!(x.iter().collect::<Vec<_>>(), [i64::MAX - 2]);
        assert_eq!(r(i64::MIN, i64::MAX, 1).len(), u64::MAX);
    }
}
