//! الأنواع المدمجة: كل نوع صنف حقيقي، ودواله الملحقة خصائص فيه.

use crate::heap::Marker;
use crate::raise::HIERARCHY;
use crate::value::{Class, ClassInfo, Gc, Layout, NativeFn, Value};
use crate::{builtins, class, collections, generator, strings, Runtime};
use dad_lexer::normalize_ident;
use dad_span::{Interner, Symbol};

/// أسماء لها معنى خاص داخل الأصناف.
pub struct Syms {
    pub init: Symbol,
    pub text: Symbol,
    pub repr: Symbol,
    pub len: Symbol,
    pub contains: Symbol,
    pub iter: Symbol,
    pub next: Symbol,
    pub wait: Symbol,
    pub name: Symbol,
    pub doc: Symbol,
    pub call: Symbol,
    pub hash: Symbol,
    pub enter: Symbol,
    pub exit: Symbol,
    pub message: Symbol,
    pub cause: Symbol,
    pub context: Symbol,
    pub kind: Symbol,
    pub eq: Symbol,
    pub ne: Symbol,
    pub get: Symbol,
    pub set: Symbol,
    pub neg: Symbol,
    /// متغير صنف يسمح بإضافة حقول من خارجه.
    pub free: Symbol,
}

impl Syms {
    pub fn new(names: &mut Interner) -> Self {
        let mut s = |n: &str| names.intern_as(&normalize_ident(n), n);
        Syms {
            init: s("بناء"),
            enter: s("دخول"),
            exit: s("خروج"),
            text: s("نص"),
            repr: s("تمثيل"),
            len: s("طول"),
            contains: s("يحتوي"),
            iter: s("مكرر"),
            next: s("التالي"),
            wait: s("انتظار"),
            name: s("الاسم"),
            doc: s("الشرح"),
            call: s("استدعاء"),
            hash: s("تجزئة"),
            message: s("الرسالة"),
            cause: s("السبب"),
            context: s("السياق"),
            kind: s("النوع"),
            free: s("حقول_حرة"),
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
    pub null: Gc<Class>,
    pub bool: Gc<Class>,
    pub int: Gc<Class>,
    pub float: Gc<Class>,
    pub str: Gc<Class>,
    pub bytes: Gc<Class>,
    pub range: Gc<Class>,
    pub list: Gc<Class>,
    pub tuple: Gc<Class>,
    pub dict: Gc<Class>,
    pub set: Gc<Class>,
    pub function: Gc<Class>,
    pub class: Gc<Class>,
    pub module: Gc<Class>,
    pub iter: Gc<Class>,
    pub generator: Gc<Class>,
    pub coroutine: Gc<Class>,
    pub weak: Gc<Class>,
    pub handle: Gc<Class>,
    pub foreign: Gc<Class>,
    /// بترتيب [`HIERARCHY`].
    pub errors: Vec<Gc<Class>>,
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
            let info = ClassInfo {
                name: name.to_owned(),
                mro: vec![],
                layout,
                builtin: true,
                make,
                doc: None,
            };
            Class::new(info, attrs)
        };
        use Layout::*;
        let m = builtins::constructor;
        let mut t = Types {
            null: make("عدم", Closed, None, &[]),
            bool: make("منطقي", Closed, m("منطقي"), &[]),
            int: make("صحيح", Closed, m("صحيح"), &[]),
            float: make("عشري", Closed, m("عشري"), &[]),
            str: make("نص", Closed, m("نص"), strings::METHODS),
            bytes: make("بايتات", Closed, m("بايتات"), crate::bytes::METHODS),
            range: make("مدى", Closed, m("مدى"), &[]),
            list: make("قائمة", List, m("قائمة"), collections::LIST),
            tuple: make("صف", Closed, m("صف"), collections::TUPLE),
            dict: make("قاموس", Dict, m("قاموس"), collections::DICT),
            set: make("مجموعة", Set, m("مجموعة"), collections::SET),
            function: make("دالة", Closed, None, &[]),
            class: make("صنف", Closed, None, &[]),
            module: make("وحدة", Closed, None, &[]),
            iter: make("مكرر", Closed, None, &[]),
            generator: make("مولد", Closed, None, generator::GENERATOR),
            coroutine: make("عملية", Closed, None, &[]),
            weak: make("مرجع_ضعيف", Closed, m("مرجع_ضعيف"), builtins::WEAK),
            handle: make("مقبض", Closed, None, &[]),
            foreign: make(crate::FOREIGN, Closed, None, &[]),
            errors: vec![],
        };
        for (name, parent) in HIERARCHY {
            let mro = t
                .errors
                .iter()
                .find(|c| c.info().name == *parent)
                .map_or(vec![], |p| {
                    let mut all = vec![*p];
                    all.extend(p.info().mro.iter().copied());
                    all
                });
            let init = &class::ERROR_INIT;
            let sym = names.intern_as(&normalize_ident(init.name), init.name);
            let info = ClassInfo {
                name: (*name).to_owned(),
                mro,
                layout: Error,
                builtin: true,
                make: None,
                doc: None,
            };
            let attrs = [(sym, Value::Native(init))].into_iter().collect();
            t.errors.push(Class::new(info, attrs));
        }
        t
    }

    pub fn mark(&self, m: &mut Marker) {
        let Types {
            null,
            bool,
            int,
            float,
            str,
            bytes,
            range,
            list,
            tuple,
            dict,
            set,
            function,
            class,
            module,
            iter,
            generator,
            coroutine,
            weak,
            handle,
            foreign,
            errors,
        } = self;
        for c in [
            null, bool, int, float, str, bytes, range, list, tuple, dict, set, function, class,
            module, iter, generator, coroutine, weak, handle, foreign,
        ]
        .into_iter()
        .chain(errors)
        {
            m.mark(*c);
        }
    }

    /// الأصناف التي لها اسم يستعمله البرنامج.
    pub fn named(&self) -> Vec<&Gc<Class>> {
        let mut all = vec![
            &self.str,
            &self.float,
            &self.bytes,
            &self.range,
            &self.int,
            &self.bool,
            &self.list,
            &self.tuple,
            &self.dict,
            &self.set,
            &self.weak,
        ];
        all.extend(&self.errors);
        all
    }
}

impl Runtime {
    /// في المكان الذي لا يصلح فيه إلا صنف، الكلمة «خطأ» تعني صنف الأخطاء لا القيمة المنطقية.
    pub fn class_value(&self, v: &Value) -> Value {
        match v {
            Value::Bool(false) => Value::Class(self.error_class("خطأ")),
            v => *v,
        }
    }

    #[inline(always)] // لكل استدعاء دالة ملحقة
    pub fn class_of(&self, v: &Value) -> Gc<Class> {
        let t = &self.types;
        *match v {
            Value::Unset | Value::Null => &t.null,
            Value::Bool(_) => &t.bool,
            Value::Int(_) | Value::BigInt(_) => &t.int,
            Value::Float(_) => &t.float,
            Value::Str(_) => &t.str,
            Value::Bytes(_) => &t.bytes,
            Value::Range(_) => &t.range,
            Value::List(_) => &t.list,
            Value::Tuple(_) => &t.tuple,
            Value::Dict(_) => &t.dict,
            Value::Set(_) => &t.set,
            Value::Function(_) | Value::Native(_) | Value::Bound(_) => &t.function,
            Value::Class(_) => &t.class,
            Value::Module(_) => &t.module,
            Value::Iter(_) => match generator::generator(v) {
                Some(g) if g.is_async() => &t.coroutine,
                Some(_) => &t.generator,
                None => &t.iter,
            },
            Value::Weak(_) => &t.weak,
            Value::Handle(_) if crate::is_foreign(v) => &t.foreign,
            Value::Handle(_) => &t.handle,
            Value::Instance(i) => return i.class(),
        }
    }
}
