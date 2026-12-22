//! الاستثناءات: كيف ينتشر الخطأ، وكيف يصبح كائناً يلتقطه البرنامج، وكيف يُعرض إن لم يلتقطه أحد.

use crate::value::{Class, Instance, Value};
use crate::Interp;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::Span;
use std::cell::RefCell;
use std::rc::Rc;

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
    Object(Rc<Instance>),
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
        | ErrorCode::BAD_KEY
        | ErrorCode::BAD_RAISE
        | ErrorCode::BAD_PARENT => "خطأ_نوع",
        ErrorCode::BAD_CONVERSION | ErrorCode::BAD_ARGUMENT | ErrorCode::UNPACK_COUNT => "خطأ_قيمة",
        ErrorCode::BAD_INDEX => "خطأ_فهرس",
        ErrorCode::MISSING_KEY => "خطأ_مفتاح",
        ErrorCode::UNDEFINED => "خطأ_اسم",
        ErrorCode::NO_ATTRIBUTE | ErrorCode::CONST_ASSIGN => "خطأ_خاصية",
        ErrorCode::INPUT_ENDED => "خطأ_نظام",
        ErrorCode::MODULE_NOT_FOUND => "خطأ_استيراد",
        ErrorCode::TOO_DEEP => "خطأ_تكرار_عميق",
        ErrorCode::ASSERT_FAILED => "خطأ_تأكيد",
        ErrorCode::STOP_ITERATION => "توقف_التكرار",
        ErrorCode::INTERRUPTED => "مقاطعة_المستخدم",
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
    ("توقف_التكرار", "استثناء"),
    ("خروج_النظام", "استثناء"),
    ("مقاطعة_المستخدم", "استثناء"),
];

impl Interp {
    pub fn error_class(&self, name: &str) -> Rc<Class> {
        self.types
            .errors
            .iter()
            .find(|c| c.name == name)
            .unwrap_or(&self.types.errors[1])
            .clone()
    }

    pub fn raised_class(&self, r: &Raise) -> Rc<Class> {
        match &r.what {
            What::Native { class, .. } => self.error_class(class),
            What::Object(i) => i.class.clone(),
        }
    }

    pub fn raise_is(&self, r: &Raise, name: &str) -> bool {
        self.raised_class(r).is_a(&self.error_class(name))
    }

    /// كائن استثناء جديد، بخصائصه الأساسية.
    pub fn new_error(&self, class: Rc<Class>, message: Value) -> Instance {
        let fields = [
            (self.syms.message, message),
            (self.syms.cause, Value::Null),
            (self.syms.context, Value::Null),
        ];
        Instance {
            class,
            fields: RefCell::new(fields.into_iter().collect()),
            inner: None,
            error: Some(RefCell::default()),
        }
    }

    /// يحوّل الخطأ إلى الكائن الذي يراه «باسم خ».
    pub fn to_instance(&mut self, r: Raise) -> Rc<Instance> {
        let instance = match r.what {
            What::Object(i) => i,
            What::Native { diag, class, extra } => {
                let class = self.error_class(class);
                let made = self.new_error(class, Value::text(diag.message.as_str()));
                for (name, v) in extra {
                    let name = self.sym(name);
                    made.fields.borrow_mut().insert(name, v);
                }
                if let Some(e) = &made.error {
                    e.borrow_mut().diag = Some(diag);
                }
                Rc::new(made)
            }
        };
        if let Some(e) = &instance.error {
            let mut e = e.borrow_mut();
            e.trace = r.trace;
            e.at = r.at;
        }
        instance
    }

    /// يعيد رفع كائن كما كان، بمكانه وسلسلته.
    pub fn again(&self, i: &Rc<Instance>) -> Box<Raise> {
        let (trace, at) = match &i.error {
            Some(e) => (e.borrow().trace.clone(), e.borrow().at),
            None => (vec![], None),
        };
        Box::new(Raise {
            what: What::Object(i.clone()),
            trace,
            at,
        })
    }

    /// خطأ جديد حدث أثناء معالجة `old`، فنحفظ القديم سياقاً له.
    pub fn during(&mut self, new: Raise, old: &Rc<Instance>) -> Box<Raise> {
        let new = self.to_instance(new);
        if !Rc::ptr_eq(&new, old) {
            let mut fields = new.fields.borrow_mut();
            let free = matches!(fields.get(&self.syms.context), Some(Value::Null) | None);
            if free {
                fields.insert(self.syms.context, Value::Instance(old.clone()));
            }
        }
        self.again(&new)
    }

    pub fn finish(&mut self, r: Box<Raise>) -> Stop {
        if self.raise_is(&r, "مقاطعة_المستخدم") {
            return Stop::Interrupted;
        }
        let exits = self.raise_is(&r, "خروج_النظام");
        let i = self.to_instance(*r);
        if exits {
            let code = self.sym("الرمز");
            let code = match i.fields.borrow().get(&code) {
                Some(Value::Int(n)) => *n as i32,
                _ => 0,
            };
            return Stop::Exit(code);
        }
        let mut seen = vec![];
        Stop::Error(Box::new(self.describe(&i, &mut seen)))
    }

    /// تشخيص كامل للاستثناء: مكانه، وسلسلة استدعائه، وما أدى إليه.
    fn describe(&mut self, i: &Rc<Instance>, seen: &mut Vec<*const Instance>) -> Diagnostic {
        seen.push(Rc::as_ptr(i));
        let (diag, trace, at) = match &i.error {
            Some(e) => {
                let e = e.borrow();
                (e.diag.clone(), e.trace.clone(), e.at)
            }
            None => (None, vec![], None),
        };
        // أول مكان في السلسلة هو مكان الرفع نفسه. وما رُفع داخل المكتبة القياسية نعرضه عند
        // السطر الذي استدعاها، لأنه السطر الذي يستطيع المستخدم إصلاحه.
        let mine = |s: &Span| !dad_loader::is_std(&self.sm.file(s.file).name);
        let places = trace.iter().map(|(_, s)| *s).chain(at);
        let place = places.clone().find(mine).or_else(|| places.clone().next());
        let mut d = match diag {
            Some(d) => *d,
            None => {
                let shown = self
                    .show(
                        &Value::Instance(i.clone()),
                        place.unwrap_or(Span::new(dad_span::FileId(0), 0, 0)),
                    )
                    .unwrap_or_default();
                let message = if shown.is_empty() {
                    "بلا رسالة".to_owned()
                } else {
                    shown
                };
                let mut d = Diagnostic::error(ErrorCode::USER_ERROR, message).at_runtime();
                d.kind = Some(i.class.name.clone());
                match place {
                    Some(at) => d.label(at, "رُفع الخطأ هنا"),
                    None => d,
                }
            }
        };
        if !trace.is_empty() {
            d.trace = trace;
            if let Some(at) = at {
                d.trace.push(("البرنامج الرئيسي".into(), at));
            }
        }
        let field = |s| i.fields.borrow().get(s).cloned();
        let previous = match field(&self.syms.cause) {
            Some(Value::Instance(c)) => Some(("السبب الأصلي", c)),
            _ => match field(&self.syms.context) {
                Some(Value::Instance(c)) => Some(("حدث ذلك أثناء معالجة هذا الخطأ", c)),
                _ => None,
            },
        };
        if let Some((title, c)) = previous {
            if !seen.contains(&Rc::as_ptr(&c)) && seen.len() < 10 {
                let cause = self.describe(&c, seen);
                d.causes.push((title.to_owned(), cause));
            }
        }
        d
    }
}
