//! الوحدات المكتوبة بـ Rust.

use crate::ops::{error, to_float};
use crate::value::{Args, Map, NativeFn, Shared, Value};
use crate::{Eval, Runtime};
use dad_ast::ModuleId;
use dad_diagnostics::ErrorCode;
use dad_lexer::normalize_ident;
use dad_loader::NativeModule;
use dad_span::{Span, Symbol};

pub const NATIVE_MODULES: &[NativeModule] = &[
    NativeModule {
        name: "_رياضيات",
        names: &["جذر", "جيب", "جتا", "ظل", "لو"],
    },
    NativeModule {
        name: "نظام",
        names: &["معاملات", "الإصدار", "ذاكرة", "اجمع"],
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
        let x = number(i, a, 0, "جذر")?;
        if x < 0.0 {
            return Err(domain(a, "لا يوجد جذر حقيقي لعدد سالب"));
        }
        Ok(Value::Float(x.sqrt()))
    }),
    math!("جيب", 1, "جيب(ط / ٢)", |i, a| {
        Ok(Value::Float(number(i, a, 0, "جيب")?.sin()))
    }),
    math!("جتا", 1, "جتا(٠)", |i, a| {
        Ok(Value::Float(number(i, a, 0, "جتا")?.cos()))
    }),
    math!("ظل", 1, "ظل(٠)", |i, a| {
        Ok(Value::Float(number(i, a, 0, "ظل")?.tan()))
    }),
    math!("لو", 2, "لو(١٠٠، ١٠)", |i, a| {
        let x = number(i, a, 0, "لو")?;
        if x <= 0.0 {
            return Err(domain(a, "اللوغاريتم للأعداد الموجبة فقط"));
        }
        if a.get(1).is_none() {
            return Ok(Value::Float(x.ln()));
        }
        let base = number(i, a, 1, "لو")?;
        if base <= 0.0 || base == 1.0 {
            return Err(domain(a, "أساس اللوغاريتم عدد موجب غير ١"));
        }
        Ok(Value::Float(match base {
            10.0 => x.log10(),
            2.0 => x.log2(),
            _ => x.ln() / base.ln(),
        }))
    }),
];

static SYSTEM: &[NativeFn] = &[
    NativeFn {
        name: "ذاكرة",
        min: 0,
        max: Some(0),
        named: &[],
        func: memory,
        example: "نظام.ذاكرة()",
        method: false,
    },
    NativeFn {
        name: "اجمع",
        min: 0,
        max: Some(0),
        named: &[],
        func: |i, _| {
            i.heap.request();
            Ok(Value::Null)
        },
        example: "نظام.اجمع()",
        method: false,
    },
];

/// حال الكومة: حجمها بالبايت، وعدد كائناتها، وكم مرة جُمعت.
fn memory(i: &mut Runtime, a: &Args) -> Eval<Value> {
    let s = i.heap.stats();
    let mut all = Map::default();
    for (name, n) in [
        ("الحجم", s.bytes as i64),
        ("الكائنات", s.objects as i64),
        ("مرات_الجمع", i64::from(s.collections)),
    ] {
        let key = i.key(&Value::text(name), a.span)?;
        all.insert(key, Value::Int(n));
    }
    Ok(Value::Dict(Shared::new(all)))
}

fn number(i: &Runtime, a: &Args, n: usize, name: &str) -> Eval<f64> {
    a.get(n)
        .and_then(to_float)
        .ok_or_else(|| i.bad(a, n, name, "عدد"))
}

fn domain(a: &Args, why: &str) -> Box<crate::raise::Raise> {
    let d = error(ErrorCode::BAD_ARGUMENT, why).label(a.at(0), "قيمة خارج المسموح");
    d.into()
}

impl Runtime {
    /// ينفذ وحدة مستوردة، ويضيف سطر الاستيراد إلى سلسلة الخطأ إن وقع فيها.
    fn import_module(&mut self, id: ModuleId, span: Span) -> Eval<()> {
        self.run_module(id).map_err(|mut r| {
            let name = &self.modules[id.0 as usize].name;
            r.leave(format!("الوحدة «{name}»"), span);
            r
        })
    }

    /// `استورد أ.ب`: تعمل أ ثم ب، وتصبح ب خاصية في أ.
    pub fn import_path(
        &mut self,
        path: impl IntoIterator<Item = (ModuleId, Symbol)>,
        span: Span,
    ) -> Eval<()> {
        let mut parent: Option<ModuleId> = None;
        for (id, name) in path {
            self.import_module(id, span)?;
            if let Some(p) = parent.replace(id) {
                self.modules[p.0 as usize].children.insert(name, id);
            }
        }
        Ok(())
    }

    /// قيمة اسم مستورد. `module` إن كان الاسم وحدة فرعية.
    pub fn imported(
        &mut self,
        from: Option<ModuleId>,
        name: (Symbol, Span),
        module: Option<ModuleId>,
        span: Span,
    ) -> Eval<Value> {
        let value = match (module, from) {
            (Some(id), _) => {
                self.import_module(id, span)?;
                Value::Module(id)
            }
            (None, Some(id)) => self.exported(id, name.0),
            (None, None) => Value::Unset,
        };
        if !matches!(value, Value::Unset) {
            return Ok(value);
        }
        let shown = self.sm.text(name.1);
        Err(error(
            ErrorCode::UNDEFINED,
            format!("«{shown}» ليست له قيمة بعد في الوحدة التي نستورد منها"),
        )
        .label(name.1, "لم تكتمل الوحدة بعد")
        .help("انقل سطر الاستيراد إلى داخل الدالة التي تحتاجه")
        .into())
    }

    pub fn exported(&self, id: ModuleId, name: Symbol) -> Value {
        let m = &self.modules[id.0 as usize];
        if !m.exports.contains(&name) {
            return Value::Unset;
        }
        m.slots
            .get(&name)
            .and_then(|s| m.globals.get(*s as usize).cloned())
            .unwrap_or(Value::Unset)
    }

    /// اسم خانته فارغة.
    pub fn no_value(&self, at: Span) -> Box<crate::raise::Raise> {
        let shown = self.sm.text(at);
        error(ErrorCode::UNDEFINED, format!("«{shown}» ليست له قيمة بعد"))
            .label(at, "السطر الذي يعرّفه لم يُنفَّذ، أو حُذف الاسم")
            .help("انقل التعريف إلى ما قبل هذا الاستعمال")
            .into()
    }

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
                _ => match MATH.iter().chain(SYSTEM).find(|f| f.name == *n) {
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
