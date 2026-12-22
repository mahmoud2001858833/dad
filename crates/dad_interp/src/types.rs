//! الأنواع المدمجة: كل نوع صنف حقيقي، ودواله الملحقة خصائص فيه.

use crate::raise::HIERARCHY;
use crate::value::{Class, Layout, NativeFn, Value};
use crate::{builtins, class, collections, strings, Interp};
use dad_lexer::normalize_ident;
use dad_span::{Interner, Symbol};
use std::cell::RefCell;
use std::rc::Rc;

/// أسماء لها معنى خاص داخل الأصناف.
pub struct Syms {
    pub init: Symbol,
    pub text: Symbol,
    pub repr: Symbol,
    pub len: Symbol,
    pub contains: Symbol,
    pub iter: Symbol,
    pub next: Symbol,
    pub call: Symbol,
    pub hash: Symbol,
    pub message: Symbol,
    pub cause: Symbol,
    pub context: Symbol,
    pub kind: Symbol,
    pub eq: Symbol,
    pub ne: Symbol,
    pub get: Symbol,
    pub set: Symbol,
    pub neg: Symbol,
}

impl Syms {
    pub fn new(names: &mut Interner) -> Self {
        let mut s = |n: &str| names.intern_as(&normalize_ident(n), n);
        Syms {
            init: s("بناء"),
            text: s("نص"),
            repr: s("تمثيل"),
            len: s("طول"),
            contains: s("يحتوي"),
            iter: s("مكرر"),
            next: s("التالي"),
            call: s("استدعاء"),
            hash: s("تجزئة"),
            message: s("الرسالة"),
            cause: s("السبب"),
            context: s("السياق"),
            kind: s("النوع"),
            // أسماء العوامل كما يسجلها المحلل النحوي.
            eq: names.intern("عامل =="),
            ne: names.intern("عامل !="),
            get: names.intern("عامل []"),
            set: names.intern("عامل []="),
            neg: names.intern("عامل - (ذات)"),
        }
    }
}

pub struct Types {
    pub null: Rc<Class>,
    pub bool: Rc<Class>,
    pub int: Rc<Class>,
    pub float: Rc<Class>,
    pub str: Rc<Class>,
    pub range: Rc<Class>,
    pub list: Rc<Class>,
    pub tuple: Rc<Class>,
    pub dict: Rc<Class>,
    pub set: Rc<Class>,
    pub function: Rc<Class>,
    pub class: Rc<Class>,
    pub module: Rc<Class>,
    pub iter: Rc<Class>,
    /// بترتيب [`HIERARCHY`].
    pub errors: Vec<Rc<Class>>,
}

impl Types {
    pub fn new(names: &mut Interner) -> Self {
        let mut make = |name: &str,
                        layout: Layout,
                        make: Option<&'static NativeFn>,
                        methods: &'static [NativeFn]| {
            let attrs = methods
                .iter()
                .map(|m| {
                    let sym = names.intern_as(&normalize_ident(m.name), m.name);
                    (sym, Value::Native(m))
                })
                .collect();
            Rc::new(Class {
                name: name.to_owned(),
                mro: vec![],
                attrs: RefCell::new(attrs),
                layout,
                builtin: true,
                make,
                doc: None,
            })
        };
        use Layout::*;
        let m = builtins::constructor;
        let mut t = Types {
            null: make("عدم", Closed, None, &[]),
            bool: make("منطقي", Closed, m("منطقي"), &[]),
            int: make("صحيح", Closed, m("صحيح"), &[]),
            float: make("عشري", Closed, m("عشري"), &[]),
            str: make("نص", Closed, m("نص"), strings::METHODS),
            range: make("مدى", Closed, m("مدى"), &[]),
            list: make("قائمة", List, m("قائمة"), collections::LIST),
            tuple: make("صف", Closed, m("صف"), collections::TUPLE),
            dict: make("قاموس", Dict, m("قاموس"), collections::DICT),
            set: make("مجموعة", Set, m("مجموعة"), collections::SET),
            function: make("دالة", Closed, None, &[]),
            class: make("صنف", Closed, None, &[]),
            module: make("وحدة", Closed, None, &[]),
            iter: make("مكرر", Closed, None, &[]),
            errors: vec![],
        };
        for (name, parent) in HIERARCHY {
            let mro = t
                .errors
                .iter()
                .find(|c| c.name == *parent)
                .map_or(vec![], |p| {
                    let mut all = vec![p.clone()];
                    all.extend(p.mro.iter().cloned());
                    all
                });
            let init = &class::ERROR_INIT;
            let sym = names.intern_as(&normalize_ident(init.name), init.name);
            t.errors.push(Rc::new(Class {
                name: (*name).to_owned(),
                attrs: RefCell::new([(sym, Value::Native(init))].into_iter().collect()),
                mro,
                layout: Error,
                builtin: true,
                make: None,
                doc: None,
            }));
        }
        t
    }

    /// الأصناف التي لها اسم يستعمله البرنامج.
    pub fn named(&self) -> Vec<&Rc<Class>> {
        let mut all = vec![
            &self.str,
            &self.float,
            &self.range,
            &self.int,
            &self.bool,
            &self.list,
            &self.tuple,
            &self.dict,
            &self.set,
        ];
        all.extend(&self.errors);
        all
    }
}

impl Interp {
    /// في المكان الذي لا يصلح فيه إلا صنف، الكلمة «خطأ» تعني صنف الأخطاء لا القيمة المنطقية.
    pub fn class_value(&self, v: &Value) -> Value {
        match v {
            Value::Bool(false) => Value::Class(self.error_class("خطأ")),
            v => v.clone(),
        }
    }

    pub fn class_of(&self, v: &Value) -> Rc<Class> {
        let t = &self.types;
        match v {
            Value::Unset | Value::Null => &t.null,
            Value::Bool(_) => &t.bool,
            Value::Int(_) | Value::BigInt(_) => &t.int,
            Value::Float(_) => &t.float,
            Value::Str(_) => &t.str,
            Value::Range(_) => &t.range,
            Value::List(_) => &t.list,
            Value::Tuple(_) => &t.tuple,
            Value::Dict(_) => &t.dict,
            Value::Set(_) => &t.set,
            Value::Function(_) | Value::Native(_) | Value::Bound(_) => &t.function,
            Value::Class(_) => &t.class,
            Value::Module(_) => &t.module,
            Value::Iter(_) => &t.iter,
            Value::Instance(i) => &i.class,
        }
        .clone()
    }
}
