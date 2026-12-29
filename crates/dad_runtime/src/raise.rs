//! الاستثناءات: كيف ينتشر الخطأ، وكيف يصبح كائناً يلتقطه البرنامج، وكيف يُعرض إن لم يلتقطه أحد.

use crate::heap::{Gc, Marker};
use crate::ops::error;
use crate::value::{Args, Class, Instance, Value};
use crate::Runtime;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::Span;

pub type Eval<T> = Result<T, Box<Raise>>;

/// خطأ ينتشر. الأخطاء المدمجة تبقى تشخيصاً عادياً، ولا تصبح كائناً إلا إن التُقطت.
pub struct Raise {
    pub what: What,
    /// الدوال التي خرج منها الخطأ، الأعمق أولاً، والسطر الذي كانت تنفذه كل منها.
    pub trace: Vec<(String, Span)>,
    /// السطر الحالي أثناء الصعود.
    pub at: Option<Span>,
}

pub enum What {
    Native {
        diag: Box<Diagnostic>,
        class: &'static str,
        /// خصائص إضافية مثل الفهرس والمفتاح.
        extra: Vec<(&'static str, Value)>,
    },
    Object(Gc<Instance>),
}

/// ما نتذكره عن استثناء بعد أن أصبح كائناً.
#[derive(Default)]
pub struct ErrorInfo {
    pub diag: Option<Box<Diagnostic>>,
    pub trace: Vec<(String, Span)>,
    pub at: Option<Span>,
}

/// كيف انتهى البرنامج إن لم ينته بنجاح.
pub enum Stop {
    /// اخرج(رمز)
    Exit(i32),
    Interrupted,
    Error(Box<Diagnostic>),
}

impl From<Diagnostic> for Box<Raise> {
    fn from(d: Diagnostic) -> Self {
        Box::new(Raise {
            at: d.primary_span(),
            what: What::Native {
                class: class_for(d.code),
                diag: Box::new(d),
                extra: vec![],
            },
            trace: vec![],
        })
    }
}

impl From<Box<Diagnostic>> for Box<Raise> {
    fn from(d: Box<Diagnostic>) -> Self {
        (*d).into()
    }
}

impl Raise {
    pub fn with(mut self: Box<Self>, name: &'static str, value: Value) -> Box<Self> {
        if let What::Native { extra, .. } = &mut self.what {
            extra.push((name, value));
        }
        self
    }

    pub fn class(mut self: Box<Self>, name: &'static str) -> Box<Self> {
        if let What::Native { class, .. } = &mut self.what {
            *class = name;
        }
        self
    }

    pub(crate) fn mark(&self, m: &mut Marker) {
        let Raise {
            what,
            trace: _,
            at: _,
        } = self;
        match what {
            What::Native {
                diag: _,
                class: _,
                extra,
            } => m.values(extra.iter().map(|(_, v)| v)),
            What::Object(i) => m.mark(*i),
        }
    }

    /// الخطأ يخرج من الدالة `name`، التي استُدعيت في `called`.
    pub fn leave(&mut self, name: String, called: Span) {
        let at = self.at.unwrap_or(called);
        self.trace.push((name, at));
        self.at = Some(called);
    }
}

/// صنف الاستثناء المقابل لكل خطأ تشغيل.
fn class_for(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::DIV_ZERO => "خطأ_قسمة_على_صفر",
        ErrorCode::NUMBER_RANGE => "خطأ_فيضان",
        ErrorCode::TYPE_MISMATCH
        | ErrorCode::CONDITION_NOT_BOOL
        | ErrorCode::BAD_ARITY
        | ErrorCode::NOT_CALLABLE
        | ErrorCode::NOT_ITERABLE
        | ErrorCode::NOT_MANAGED
        | ErrorCode::BAD_KEY
        | ErrorCode::BAD_RAISE
        | ErrorCode::BAD_PARENT
        | ErrorCode::WRITTEN_TYPE => "خطأ_نوع",
        ErrorCode::BAD_CONVERSION
        | ErrorCode::BAD_ARGUMENT
        | ErrorCode::BAD_FORMAT
        | ErrorCode::DATABASE
        | ErrorCode::TEMPLATE
        | ErrorCode::FILE_ENCODING
        | ErrorCode::NO_CASE
        | ErrorCode::UNPACK_COUNT => "خطأ_قيمة",
        ErrorCode::BAD_INDEX => "خطأ_فهرس",
        ErrorCode::MISSING_KEY => "خطأ_مفتاح",
        ErrorCode::UNDEFINED => "خطأ_اسم",
        ErrorCode::NO_ATTRIBUTE | ErrorCode::NEW_FIELD | ErrorCode::CONST_ASSIGN => "خطأ_خاصية",
        ErrorCode::INPUT_ENDED | ErrorCode::FILE_ACTION | ErrorCode::FILE_READ => "خطأ_نظام",
        ErrorCode::NETWORK => "خطأ_اتصال",
        ErrorCode::MODULE_NOT_FOUND | ErrorCode::NO_PYTHON => "خطأ_استيراد",
        ErrorCode::PYTHON => "خطأ_بايثون",
        ErrorCode::TOO_DEEP => "خطأ_تكرار_عميق",
        ErrorCode::ASSERT_FAILED => "خطأ_تأكيد",
        ErrorCode::STOP_ITERATION => "توقف_التكرار",
        ErrorCode::GENERATOR_STATE => "خطأ_قيمة",
        ErrorCode::INTERRUPTED | ErrorCode::STEP_LIMIT => "مقاطعة_المستخدم",
        _ => "خطأ",
    }
}

/// كل صنف استثناء وأبوه، الآباء أولاً.
pub const HIERARCHY: &[(&str, &str)] = &[
    ("استثناء", ""),
    ("خطأ", "استثناء"),
    ("خطأ_حسابي", "خطأ"),
    ("خطأ_قسمة_على_صفر", "خطأ_حسابي"),
    ("خطأ_فيضان", "خطأ_حسابي"),
    ("خطأ_نوع", "خطأ"),
    ("خطأ_قيمة", "خطأ"),
    ("خطأ_بحث", "خطأ"),
    ("خطأ_فهرس", "خطأ_بحث"),
    ("خطأ_مفتاح", "خطأ_بحث"),
    ("خطأ_اسم", "خطأ"),
    ("خطأ_خاصية", "خطأ"),
    ("خطأ_نظام", "خطأ"),
    ("خطأ_ملف_غير_موجود", "خطأ_نظام"),
    ("خطأ_صلاحيات", "خطأ_نظام"),
    ("خطأ_اتصال", "خطأ_نظام"),
    ("خطأ_استيراد", "خطأ"),
    ("خطأ_تكرار_عميق", "خطأ"),
    ("خطأ_تأكيد", "خطأ"),
    ("خطأ_غير_منفذ", "خطأ"),
    ("خطأ_بايثون", "خطأ"),
    ("توقف_التكرار", "استثناء"),
    ("خروج_النظام", "استثناء"),
    ("مقاطعة_المستخدم", "استثناء"),
    ("إغلاق_المولد", "استثناء"),
    ("خطأ_ملغى", "استثناء"),
];

impl Runtime {
    pub fn error_class(&self, name: &str) -> Gc<Class> {
        *self
            .types
            .errors
            .iter()
            .find(|c| c.info().name == name)
            .unwrap_or(&self.types.errors[1])
    }

    pub fn raised_class(&self, r: &Raise) -> Gc<Class> {
        match &r.what {
            What::Native { class, .. } => self.error_class(class),
            What::Object(i) => i.class(),
        }
    }

    pub fn raise_is(&self, r: &Raise, name: &str) -> bool {
        self.raised_class(r).is_a(self.error_class(name))
    }

    /// كائن استثناء جديد، بخصائصه الأساسية.
    pub fn new_error(&self, class: Gc<Class>, message: Value) -> Gc<Instance> {
        let made = Instance::new(class, None);
        made.error.replace(Some(Box::default()));
        for (name, v) in [
            (self.syms.message, message),
            (self.syms.cause, Value::Null),
            (self.syms.context, Value::Null),
        ] {
            made.fields.borrow_mut().insert(name, v);
        }
        Gc::new(made)
    }

    /// يحوّل الخطأ إلى الكائن الذي يراه «باسم خ».
    pub fn to_instance(&mut self, r: Raise) -> Gc<Instance> {
        let instance = match r.what {
            What::Object(i) => i,
            What::Native { diag, class, extra } => {
                let class = self.error_class(class);
                let made = self.new_error(class, Value::text(diag.message.as_str()));
                for (name, v) in extra {
                    let name = self.sym(name);
                    made.put(name, v);
                }
                if let Some(e) = &mut *made.error.borrow_mut() {
                    e.diag = Some(diag);
                }
                made
            }
        };
        if let Some(e) = &mut *instance.error.borrow_mut() {
            e.trace = r.trace;
            e.at = r.at;
        }
        instance
    }

    /// يعيد رفع كائن كما كان، بمكانه وسلسلته.
    pub fn again(&self, i: &Gc<Instance>) -> Box<Raise> {
        let (trace, at) = match &*i.error.borrow() {
            Some(e) => (e.trace.clone(), e.at),
            None => (vec![], None),
        };
        Box::new(Raise {
            what: What::Object(*i),
            trace,
            at,
        })
    }

    /// خطأ جديد حدث أثناء معالجة `old`، فنحفظ القديم سياقاً له.
    pub fn during(&mut self, new: Raise, old: &Gc<Instance>) -> Box<Raise> {
        let new = self.to_instance(new);
        if !new.same(*old) {
            let mut fields = new.fields.borrow_mut();
            let free = matches!(fields.get(self.syms.context), Some(Value::Null) | None);
            if free {
                fields.insert(self.syms.context, Value::Instance(*old));
            }
        }
        self.again(&new)
    }

    /// هل نوع الخطأ `raised` من الأنواع المكتوبة بعد «التقط»؟
    ///
    /// `parts` أماكن الأنواع إن كُتبت في صف، و`at` مكان الكل.
    pub fn catches(
        &mut self,
        wanted: &Value,
        raised: Gc<Class>,
        parts: &[Span],
        at: Span,
    ) -> Eval<bool> {
        let all = match wanted {
            Value::Tuple(t) => t.get().clone(),
            _ => vec![*wanted],
        };
        let root = self.error_class("استثناء");
        for (i, v) in all.iter().enumerate() {
            let v = &self.class_value(v);
            match v {
                Value::Class(c) if c.is_a(root) => {
                    if raised.is_a(*c) {
                        return Ok(true);
                    }
                }
                _ => {
                    return Err(error(
                        ErrorCode::BAD_RAISE,
                        format!("«التقط» تحتاج نوع خطأ، لا {}", v.described()),
                    )
                    .label(parts.get(i).copied().unwrap_or(at), "ليس من أنواع الأخطاء")
                    .help("مثل: التقط خطأ_قيمة، أو: التقط (خطأ_قيمة، خطأ_نوع)")
                    .into());
                }
            }
        }
        Ok(false)
    }

    /// كائن الخطأ الذي بعد «ارفع». و«ارفع خطأ_قيمة» بلا أقواس تنشئ خطأ بلا رسالة.
    pub fn as_error(&mut self, v: Value, span: Span) -> Eval<Gc<Instance>> {
        let root = self.error_class("استثناء");
        let v = match &v {
            Value::Class(c) if c.is_a(root) => self.call_with(&v, None, Args::inner(span, &[]))?,
            _ => v,
        };
        match v {
            Value::Instance(i) if i.class().is_a(root) => Ok(i),
            v => {
                let mut d = error(
                    ErrorCode::BAD_RAISE,
                    format!("لا يمكن رفع {}", v.described()),
                )
                .label(span, "المطلوب هنا كائن خطأ");
                d = match v {
                    Value::Str(_) => d.help(format!(
                        "ضع النص داخل خطأ: ارفع خطأ({})",
                        self.sm.text(span)
                    )),
                    _ => d.help("مثال: ارفع خطأ_قيمة(\"العمر لا يكون سالباً\")"),
                };
                Err(d.note("الأصناف التي ترث «خطأ» وحدها يمكن رفعها").into())
            }
        }
    }

    /// ما بعد «بسبب»: كائن خطأ، أو عدم.
    pub fn as_cause(&mut self, v: Value, span: Span) -> Eval<Value> {
        Ok(match v {
            Value::Null => Value::Null,
            v => Value::Instance(self.as_error(v, span)?),
        })
    }

    pub fn raise(&self, i: Gc<Instance>, cause: Option<Value>, at: Span) -> Box<Raise> {
        if let Some(c) = cause {
            i.put(self.syms.cause, c);
        }
        Box::new(Raise {
            what: What::Object(i),
            trace: vec![],
            at: Some(at),
        })
    }

    /// «ارفع» وحدها.
    pub fn raise_again(&self, at: Span) -> Box<Raise> {
        match &self.handling {
            Some(i) => self.again(i),
            None => error(ErrorCode::RAISE_ALONE, "لا يوجد خطأ نعيد رفعه")
                .label(at, "«ارفع» وحدها تعمل داخل «التقط» فقط")
                .into(),
        }
    }

    /// `text` ما كتبه المستخدم بعد الشرط.
    pub fn assert_failed(&self, text: Option<String>, cond: Span) -> Box<Raise> {
        let text = text.unwrap_or_else(|| format!("لم يتحقق الشرط: {}", self.sm.text(cond)));
        error(ErrorCode::ASSERT_FAILED, text)
            .label(cond, "هذا الشرط ليس صحيحاً هنا")
            .into()
    }

    pub fn finish(&mut self, r: Box<Raise>) -> Stop {
        if let Some(d) = self.exhausted() {
            return Stop::Error(Box::new(d.clone()));
        }
        if self.raise_is(&r, "مقاطعة_المستخدم") {
            return Stop::Interrupted;
        }
        let exits = self.raise_is(&r, "خروج_النظام");
        let i = self.to_instance(*r);
        if exits {
            let code = self.sym("الرمز");
            let code = match i.fields.borrow().get(code) {
                Some(Value::Int(n)) => *n as i32,
                _ => 0,
            };
            return Stop::Exit(code);
        }
        let mut seen = vec![];
        Stop::Error(Box::new(self.describe(&i, &mut seen)))
    }

    /// يعرض خطأ لن يوقف البرنامج.
    pub fn report(&mut self, i: &Gc<Instance>, note: String) {
        self.flush();
        let d = self.describe(i, &mut vec![]).note(note);
        (self.show_error)(&self.sm, &d);
    }

    /// تشخيص كامل للاستثناء: مكانه، وسلسلة استدعائه، وما أدى إليه.
    fn describe(&mut self, i: &Gc<Instance>, seen: &mut Vec<usize>) -> Diagnostic {
        seen.push(i.address());
        let (diag, trace, at) = match &*i.error.borrow() {
            Some(e) => (e.diag.clone(), e.trace.clone(), e.at),
            None => (None, vec![], None),
        };
        // أول مكان في السلسلة هو مكان الرفع نفسه. وما رُفع داخل المكتبة القياسية نعرضه عند
        // السطر الذي استدعاها، لأنه السطر الذي يستطيع المستخدم إصلاحه.
        let std: Vec<_> = (trace.iter().map(|(_, s)| *s).chain(at))
            .chain(diag.iter().flat_map(|d| d.labels.iter().map(|l| l.span)))
            .map(|s| s.file)
            .filter(|f| dad_loader::is_std(&self.sm.file(*f).name))
            .collect();
        let mine = |s: &Span| !std.contains(&s.file);
        let places = trace.iter().map(|(_, s)| *s).chain(at);
        let place = places.clone().find(mine).or_else(|| places.clone().next());
        let user = places.clone().find(mine);
        let mut d = match diag {
            Some(d) => {
                let mut d = *d;
                if let (Some(at), Some(l)) = (user, d.labels.first().cloned()) {
                    if !mine(&l.span) {
                        d.labels.clear();
                        d.fixes.clear();
                        d = d.label(at, l.text);
                    }
                }
                d
            }
            None => {
                let shown = self
                    .show(
                        &Value::Instance(*i),
                        place.unwrap_or(Span::new(dad_span::FileId(0), 0, 0)),
                    )
                    .unwrap_or_default();
                let message = if shown.is_empty() {
                    "بلا رسالة".to_owned()
                } else {
                    shown
                };
                let mut d = Diagnostic::error(ErrorCode::USER_ERROR, message).at_runtime();
                d.kind = Some(i.class().info().name.clone());
                match place {
                    Some(at) => d.label(at, "رُفع الخطأ هنا"),
                    None => d,
                }
            }
        };
        let trace: Vec<_> = match user {
            Some(_) => trace.into_iter().filter(|(_, s)| mine(s)).collect(),
            None => trace,
        };
        if !trace.is_empty() {
            d.trace = trace;
            if let Some(at) = at {
                d.trace.push(("البرنامج الرئيسي".into(), at));
            }
        }
        let field = |s| i.fields.borrow().get(s).cloned();
        let previous = match field(self.syms.cause) {
            Some(Value::Instance(c)) => Some(("السبب الأصلي", c)),
            _ => match field(self.syms.context) {
                Some(Value::Instance(c)) => Some(("حدث ذلك أثناء معالجة هذا الخطأ", c)),
                _ => None,
            },
        };
        if let Some((title, c)) = previous {
            if !seen.contains(&c.address()) && seen.len() < 10 {
                let cause = self.describe(&c, seen);
                d.causes.push((title.to_owned(), cause));
            }
        }
        d
    }
}
