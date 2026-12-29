//! الأنواع المكتوبة وقت التشغيل: ما يُعطى للدالة وما ترجعه يُقارن بما كُتب في رأسها.
//!
//! الفحص من الخارج وحده: `قائمة[صحيح]` نتأكد أنها قائمة ولا نمر على عناصرها، فلا يكلّف
//! الاستدعاء شيئاً يُذكر مهما كبرت القائمة. و[`Runtime::accepts`] تقبل طلب الفحص إلى العمق.

use crate::call::hidden;
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Class, Function, Gc, Instance, Value};
use crate::{is_foreign, Eval, Runtime};
use dad_ast::{Basic, ModuleId};
use dad_bytecode::{FuncInfo, TypeKind, TypeSpec};
use dad_diagnostics::ErrorCode;
use dad_span::{Span, Symbol};

/// أعمق من هذا لا نتابع الفحص، فالقائمة قد تحتوي نفسها.
const DEEPEST: usize = 64;

/// الشيفرة التي تُسند إلى حقل: أين كُتبت؟
#[derive(Clone, Copy, Default)]
pub struct Writer {
    /// الصنف الذي كُتبت الدالة فيه مباشرة.
    pub owner: Option<Gc<Class>>,
    /// داخل صنف، ولو في دالة داخل دالته.
    pub in_class: bool,
}

impl Writer {
    pub fn of(f: &Function) -> Writer {
        Writer {
            owner: f.owner,
            in_class: f.info.in_class,
        }
    }

    /// هل لها أن تضيف حقلاً جديداً إلى الكائن؟
    fn may_add(self, i: Gc<Instance>) -> bool {
        match self.owner {
            Some(c) => i.class().is_a(c) || c.is_a(i.class()),
            None => self.in_class,
        }
    }
}

impl Runtime {
    /// هل تصلح القيمة لهذا النوع؟ `depth` كم مستوى من العناصر نفحص. عند الشك: نعم.
    pub fn accepts(&self, v: &Value, t: &TypeSpec, module: ModuleId, depth: usize) -> bool {
        if matches!(v, Value::Unset) || is_foreign(v) {
            return true;
        }
        let class = |c: Value| match self.class_value(&c) {
            Value::Class(c) => self.class_of(v).is_a(c),
            _ => true,
        };
        let basic = match t.kind {
            TypeKind::Open => return true,
            TypeKind::Null => return matches!(v, Value::Null),
            TypeKind::Union => return t.args.iter().any(|t| self.accepts(v, t, module, depth)),
            TypeKind::Global(_) | TypeKind::Builtin(_) => {
                return self.written_class(t, module).is_none_or(class)
            }
            TypeKind::Basic(b) => b,
        };
        // كائن من صنف يرث قائمة: قائمة.
        let v = v.base();
        let below = depth.checked_sub(1);
        let each = |all: &[Value], t: Option<&TypeSpec>| match (below, t) {
            (Some(d), Some(t)) => all.iter().all(|v| self.accepts(v, t, module, d)),
            _ => true,
        };
        match (basic, &v) {
            (Basic::Any, _) => true,
            (Basic::Int, _) => matches!(v, Value::Int(_) | Value::BigInt(_)),
            (Basic::Float | Basic::Number, _) => v.is_number(),
            (Basic::Str, _) => matches!(v, Value::Str(_)),
            (Basic::Bytes, _) => matches!(v, Value::Bytes(_)),
            (Basic::Bool, _) => matches!(v, Value::Bool(_)),
            (Basic::Range, _) => matches!(v, Value::Range(_)),
            (Basic::List, Value::List(l)) => each(&l.data.borrow(), t.args.first()),
            (Basic::Set, Value::Set(s)) => match (below, t.args.first()) {
                (Some(d), Some(t)) => {
                    let all = s.data.borrow();
                    all.iter().all(|k| self.accepts(&k.value, t, module, d))
                }
                _ => true,
            },
            (Basic::Dict, Value::Dict(m)) => match (below, &t.args[..]) {
                (Some(d), [key, value]) => m.data.borrow().iter().all(|(k, v)| {
                    self.accepts(&k.value, key, module, d) && self.accepts(v, value, module, d)
                }),
                _ => true,
            },
            (Basic::Tuple, Value::Tuple(all)) => {
                let all = all.get();
                // صف[نص]: كل ما فيه نصوص، مهما كان طوله.
                t.args.len() < 2 && each(&all, t.args.first())
                    || t.args.len() >= 2
                        && t.args.len() == all.len()
                        && all.iter().zip(&t.args).all(|(v, t)| match below {
                            Some(d) => self.accepts(v, t, module, d),
                            None => true,
                        })
            }
            (Basic::List | Basic::Set | Basic::Dict | Basic::Tuple, _) => false,
            (Basic::Iter, _) => !matches!(
                v,
                Value::Null
                    | Value::Bool(_)
                    | Value::Int(_)
                    | Value::BigInt(_)
                    | Value::Float(_)
                    | Value::Function(_)
                    | Value::Native(_)
                    | Value::Bound(_)
            ),
            (Basic::Optional, Value::Null) => true,
            (Basic::Optional, _) => {
                let t = t.args.first();
                t.is_none_or(|t| self.accepts(&v, t, module, depth))
            }
        }
    }

    /// ما في اسم النوع الآن، إن كان اسم صنف. فراغ إن لم يُعرَّف بعد.
    pub fn written_class(&self, t: &TypeSpec, module: ModuleId) -> Option<Value> {
        let (all, i) = match t.kind {
            TypeKind::Global(slot) => (&self.modules[module.0 as usize].globals, slot),
            TypeKind::Builtin(i) => (&self.builtins, i),
            _ => return None,
        };
        Some(all.get(i as usize).copied().unwrap_or(Value::Unset))
    }

    /// النوع كما كُتب: «قائمة[نص] | عدم».
    pub fn shown_type(&self, t: &TypeSpec) -> String {
        let all = |sep: &str| {
            let all: Vec<_> = t.args.iter().map(|t| self.shown_type(t)).collect();
            all.join(sep)
        };
        match (t.kind, t.name) {
            (TypeKind::Union, _) => all(" | "),
            (_, None) => "عدم".into(),
            (_, Some(n)) if t.args.is_empty() => self.names.shown(n).to_owned(),
            (_, Some(n)) => format!("{}[{}]", self.names.shown(n), all("، ")),
        }
    }

    /// القيم التي أُعطيت للدالة، بترتيب معاملاتها. ما لم يُعطَ فراغ.
    pub fn check_given(
        &self,
        f: &Function,
        values: &[Value],
        at: impl Fn(usize, Symbol) -> Span,
    ) -> Eval<()> {
        for (i, (p, v)) in f.info.params.iter().zip(values).enumerate() {
            let Some(t) = &p.ty else { continue };
            if !self.accepts(v, t, f.module, 0) {
                return Err(self.wrong_given(f, i, v, at(i, p.name)));
            }
        }
        Ok(())
    }

    /// مثلها حين تكون القيم في `a`.
    pub fn check_types(&self, f: &Function, values: &[Value], a: &Args) -> Eval<()> {
        self.check_given(f, values, |i, name| a.place(i, name))
    }

    #[cold]
    fn wrong_given(&self, f: &Function, i: usize, v: &Value, at: Span) -> Box<Raise> {
        let p = &f.info.params[i];
        let Some(t) = &p.ty else {
            unreachable!("لا نفحص معاملاً بلا نوع")
        };
        let (name, want) = (self.names.shown(p.name), self.shown_type(t));
        let mut d = error(
            ErrorCode::WRITTEN_TYPE,
            format!(
                "«{}» تنتظر في «{name}» قيمة من نوع {want}، لا {}",
                f.name,
                v.type_name()
            ),
        )
        .label(at, format!("هذه القيمة {}", v.described()));
        if i >= hidden(f) {
            d = d.secondary(t.span, "النوع مكتوب هنا");
        }
        if let Some(help) = self.fix_type(v, t) {
            d = d.help(help);
        }
        d.into()
    }

    /// ناتج الدالة، والنوع مكتوب بعد `->`.
    pub fn check_result(
        &self,
        name: &str,
        info: &FuncInfo,
        module: ModuleId,
        v: &Value,
        at: Span,
    ) -> Eval<()> {
        match &info.ret {
            Some(t) if !self.accepts(v, t, module, 0) => Err(self.wrong_result(name, t, v, at)),
            _ => Ok(()),
        }
    }

    #[cold]
    fn wrong_result(&self, name: &str, t: &TypeSpec, v: &Value, at: Span) -> Box<Raise> {
        let want = self.shown_type(t);
        let mut d = error(
            ErrorCode::WRITTEN_TYPE,
            format!("كُتب أن «{name}» ترجع {want}، ورجع منها {}", v.type_name()),
        )
        .label(at, format!("هذه القيمة {}", v.described()))
        .secondary(t.span, "النوع مكتوب هنا");
        d = match v {
            Value::Null => d.help(format!("إن كان «عدم» ناتجاً مقبولاً فاكتب: اختياري[{want}]")),
            _ => match self.fix_type(v, t) {
                Some(help) => d.help(help),
                None => d.help("غيّر القيمة، أو النوع المكتوب إن كان هو الخطأ"),
            },
        };
        d.into()
    }

    /// وصلت الدالة إلى آخرها بلا «أرجع».
    pub fn no_return(&self, name: &str, at: Span) -> Box<Raise> {
        error(ErrorCode::WRITTEN_TYPE, format!("«{name}» انتهت بلا «أرجع»"))
            .label(at, "كُتب هنا أنها ترجع قيمة")
            .help("أضف «أرجع» في كل طريق تنتهي به الدالة، حتى حين لا يتحقق الشرط")
            .help("وإن كانت لا ترجع شيئاً فاكتب: -> عدم")
            .into()
    }

    fn fix_type(&self, v: &Value, t: &TypeSpec) -> Option<String> {
        let text = matches!(v, Value::Str(_));
        Some(match t.kind {
            TypeKind::Basic(b @ (Basic::Int | Basic::Float | Basic::Number)) if text => {
                let maker = if b == Basic::Int {
                    "صحيح"
                } else {
                    "عشري"
                };
                format!("لتحويل النص إلى عدد: {maker}(...)")
            }
            TypeKind::Basic(Basic::Int) if matches!(v, Value::Float(_)) => {
                "لحذف الكسر: صحيح(...)، ولتقريبه: قرّب(...)".into()
            }
            TypeKind::Basic(Basic::Str) if v.is_number() => {
                "لتحويلها إلى نص: نص(...)، أو ضعها داخله: \"{القيمة}\"".into()
            }
            TypeKind::Basic(Basic::List) if matches!(v, Value::Tuple(_) | Value::Iter(_)) => {
                "لتحويلها إلى قائمة: قائمة(...)".into()
            }
            _ => return None,
        })
    }

    /// `ك.حقل = قيمة` والحقل غير موجود في الكائن ولا صنفه، والإسناد من خارج الصنف: غالباً
    /// خطأ إملائي، فلا نضيف حقلاً بصمت.
    pub fn may_set(&self, o: &Value, name: Symbol, writer: Writer, at: Span) -> Eval<()> {
        let Value::Instance(i) = o else { return Ok(()) };
        if writer.may_add(*i)
            || i.fields.borrow().get(name).is_some()
            || i.class().find(name).is_some()
            || matches!(i.class().find(self.syms.free), Some(Value::Bool(true)))
        {
            return Ok(());
        }
        let shown = self.names.shown(name);
        let class = i.class().info().name.clone();
        let fields: Vec<Symbol> = i.fields.borrow().keys().collect();
        let plain = fields.iter().map(|s| self.names.resolve(*s));
        let near = dad_diagnostics::closest(self.names.resolve(name), plain);
        let near = near.and_then(|n| self.names.find(n));
        let mut d = error(
            ErrorCode::NEW_FIELD,
            format!("«{class}» ليس فيه حقل اسمه «{shown}»"),
        )
        .label(at, "هذا الإسناد كان سيضيف حقلاً جديداً");
        d = match near {
            Some(n) => d.help(format!("هل تقصد «{}»؟", self.names.shown(n))),
            None => d,
        };
        Err(d
            .help(format!(
                "الحقول تُعرَّف داخل الصنف، في «بناء»: ذات.{shown} = ..."
            ))
            .into())
    }

    /// «طابق» انتهت بلا حالة تصلح للقيمة.
    pub fn no_case(&mut self, v: &Value, at: Span) -> Box<Raise> {
        let shown = match self.repr(v, at) {
            Ok(s) if s.chars().count() <= 60 => format!("القيمة {s}"),
            _ => format!("القيمة {}", v.described()),
        };
        Box::<Raise>::from(
            error(ErrorCode::NO_CASE, "لم تطابق القيمة أي حالة")
                .label(at, shown)
                .help("أضف حالة تصلح لها، أو اختم «طابق» بحالة تأخذ كل ما بقي: حالة _")
                .help("وإن كان المقصود ألا يحدث شيء فاكتب تحتها: تجاوز"),
        )
        .with("القيمة", *v)
    }
}

/// هل يصلح للفحص العميق؟ لدوال المكتبة.
pub const WHOLE: usize = DEEPEST;
