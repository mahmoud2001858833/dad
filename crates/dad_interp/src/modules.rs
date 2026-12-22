//! الوحدات المكتوبة بـ Rust.

use crate::ops::{error, to_float};
use crate::value::{Args, NativeFn, Value};
use crate::{Eval, Interp};
use dad_diagnostics::ErrorCode;
use dad_lexer::normalize_ident;
use dad_loader::NativeModule;

pub const NATIVE_MODULES: &[NativeModule] = &[
    NativeModule {
        name: "_رياضيات",
        names: &["جذر", "جيب", "جتا", "ظل", "لو"],
    },
    NativeModule {
        name: "نظام",
        names: &["معاملات", "الإصدار"],
    },
];

macro_rules! math {
    ($name:literal, $max:literal, $example:literal, $f:expr) => {
        NativeFn {
            name: $name,
            min: 1,
            max: Some($max),
            named: &[],
            func: $f,
            example: $example,
            method: false,
        }
    };
}

static MATH: &[NativeFn] = &[
    math!("جذر", 1, "جذر(٩)", |i, a| {
        let x = number(i, &a, 0, "جذر")?;
        if x < 0.0 {
            return Err(domain(&a, "لا يوجد جذر حقيقي لعدد سالب"));
        }
        Ok(Value::Float(x.sqrt()))
    }),
    math!("جيب", 1, "جيب(ط / ٢)", |i, a| {
        Ok(Value::Float(number(i, &a, 0, "جيب")?.sin()))
    }),
    math!("جتا", 1, "جتا(٠)", |i, a| {
        Ok(Value::Float(number(i, &a, 0, "جتا")?.cos()))
    }),
    math!("ظل", 1, "ظل(٠)", |i, a| {
        Ok(Value::Float(number(i, &a, 0, "ظل")?.tan()))
    }),
    math!("لو", 2, "لو(١٠٠، ١٠)", |i, a| {
        let x = number(i, &a, 0, "لو")?;
        if x <= 0.0 {
            return Err(domain(&a, "اللوغاريتم للأعداد الموجبة فقط"));
        }
        if a.get(1).is_none() {
            return Ok(Value::Float(x.ln()));
        }
        let base = number(i, &a, 1, "لو")?;
        if base <= 0.0 || base == 1.0 {
            return Err(domain(&a, "أساس اللوغاريتم عدد موجب غير ١"));
        }
        Ok(Value::Float(match base {
            10.0 => x.log10(),
            2.0 => x.log2(),
            _ => x.ln() / base.ln(),
        }))
    }),
];

fn number(i: &Interp, a: &Args, n: usize, name: &str) -> Eval<f64> {
    a.get(n)
        .and_then(to_float)
        .ok_or_else(|| i.bad(a, n, name, "عدد"))
}

fn domain(a: &Args, why: &str) -> Box<crate::raise::Raise> {
    let d = error(ErrorCode::BAD_ARGUMENT, why).label(a.at(0), "قيمة خارج المسموح");
    d.into()
}

impl Interp {
    /// يملأ وحدة مدمجة بقيمها. كل اسم خانته ترتيبه في القائمة.
    pub(crate) fn fill_native(&mut self, i: usize, name: &str) {
        let Some(m) = NATIVE_MODULES.iter().find(|m| m.name == name) else {
            return;
        };
        for (slot, n) in m.names.iter().enumerate() {
            let value = match *n {
                "معاملات" => {
                    Value::list(self.args.iter().map(|a| Value::text(&**a)).collect())
                }
                "الإصدار" => Value::text(env!("CARGO_PKG_VERSION")),
                _ => match MATH.iter().find(|f| f.name == *n) {
                    Some(f) => Value::Native(f),
                    None => continue,
                },
            };
            let sym = self.names.intern_as(&normalize_ident(n), n);
            self.modules[i].slots.insert(sym, slot as u32);
            self.modules[i].globals.push(value);
        }
        self.modules[i].state = crate::State::Done;
    }
}
