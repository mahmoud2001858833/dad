//! إنشاء الأصناف وكائناتها.

use crate::call::example;
use crate::ops::error;
use crate::value::{
    Args, Attrs, Class, ClassInfo, Gc, Instance, Layout, Map, NativeFn, Shared, Value,
};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::Span;

/// بناء الاستثناءات: خطأ_قيمة("الرسالة").
pub static ERROR_INIT: NativeFn = NativeFn {
    name: "بناء",
    min: 0,
    max: Some(1),
    named: &[],
    func: |i, a| {
        if let (Value::Instance(this), Some(m)) = (&a.this, a.get(0)) {
            let name = i.syms.message;
            this.put(name, *m);
        }
        Ok(Value::Null)
    },
    example: "خطأ_قيمة(\"العمر لا يكون سالباً\")",
    method: true,
    doc: "",
    head: "",
};

impl Runtime {
    /// صنف جديد بلا خصائص. `parent` قيمة ما بعد «يرث» ومكانها.
    pub fn new_class(
        &mut self,
        name: String,
        parent: Option<(Value, Span)>,
        doc: Option<String>,
    ) -> Eval<Gc<Class>> {
        let mut mro = vec![];
        let mut layout = Layout::Object;
        if let Some((v, at)) = parent {
            let Value::Class(parent) = v else {
                return Err(error(
                    ErrorCode::BAD_PARENT,
                    format!("«{}» ليس صنفاً، فلا يُورَث", self.sm.text(at)),
                )
                .label(at, format!("هذه القيمة {}", v.described()))
                .help("بعد «يرث» يأتي اسم صنف، بلا أقواس")
                .into());
            };
            if parent.info().layout == Layout::Closed {
                return Err(error(
                    ErrorCode::BAD_PARENT,
                    format!("النوع «{}» لا يُورَث", parent.info().name),
                )
                .label(at, "نوع مدمج قيمه ثابتة")
                .help("احفظ القيمة في حقل داخل صنفك بدل وراثتها")
                .note("من الأنواع المدمجة يمكن وراثة: قائمة، وقاموس، ومجموعة، وأنواع الأخطاء")
                .into());
            }
            layout = parent.info().layout;
            mro.push(parent);
            mro.extend(parent.info().mro.iter().copied());
        }
        Ok(Class::new(
            ClassInfo {
                name,
                mro,
                layout,
                builtin: false,
                make: None,
                doc,
            },
            Attrs::default(),
        ))
    }

    /// استدعاء الصنف: ينشئ كائناً ويشغّل «بناء».
    pub fn construct(&mut self, class: &Gc<Class>, a: Args<'_>) -> Eval<Value> {
        if let Some(make) = self.maker(*class, a.name)? {
            return self.call_native(make, &a);
        }
        // الكائن الجديد نحمله هنا أثناء «بناء».
        self.heap.trust(false);
        let made = self.instance_of(class);
        match class.find(self.syms.init) {
            Some(init) => {
                self.call_with(&init, Some(made), a)?;
            }
            None => self.no_init(*class, &a)?,
        }
        Ok(made)
    }

    /// الأنواع المدمجة لها دالة تنشئ قيمها، والباقي None.
    pub fn maker(&self, class: Gc<Class>, at: Span) -> Eval<Option<&'static NativeFn>> {
        if !class.info().builtin || class.info().layout == Layout::Error {
            return Ok(None);
        }
        match class.info().make {
            Some(f) => Ok(Some(f)),
            None => Err(error(
                ErrorCode::NOT_CALLABLE,
                format!("لا يمكن إنشاء قيمة من النوع «{}»", class.info().name),
            )
            .label(at, "هذا النوع لا يُستدعى")
            .into()),
        }
    }

    /// كائن جديد لم يعمل «بناء» عليه بعد.
    pub fn instance_of(&self, class: &Gc<Class>) -> Value {
        let inner = match class.info().layout {
            Layout::Error => return Value::Instance(self.new_error(*class, Value::text(""))),
            Layout::List => Some(Value::list(vec![])),
            Layout::Dict => Some(Value::Dict(Shared::new(Map::default()))),
            Layout::Set => Some(Value::Set(Shared::new(Default::default()))),
            _ => None,
        };
        Value::Instance(Gc::new(Instance::new(*class, inner)))
    }

    /// صنف بلا «بناء» لا يأخذ أي قيمة.
    pub fn no_init(&self, class: Gc<Class>, a: &Args) -> Eval<()> {
        let at = match (a.positional, a.named) {
            ([], []) => return Ok(()),
            ([], [(_, _, at), ..]) => *at,
            _ => a.at(0),
        };
        Err(error(
            ErrorCode::BAD_ARITY,
            format!("الصنف «{}» لا يأخذ أي قيمة", class.info().name),
        )
        .label(at, "لا توجد دالة تستقبل هذه القيمة")
        .help("عرّف في الصنف: دالة بناء(ذات، ...)")
        .into())
    }

    pub fn wrong_argument(
        &self,
        f: &NativeFn,
        v: &Value,
        at: Span,
        wants: &str,
    ) -> Box<crate::raise::Raise> {
        let d = error(
            ErrorCode::BAD_ARGUMENT,
            format!("الدالة «{}» لا تقبل قيمة من نوع «{}»", f.name, v.type_name()),
        )
        .label(at, format!("المطلوب هنا: {wants}"))
        .help(example(f));
        Box::<crate::raise::Raise>::from(d).class("خطأ_نوع")
    }
}
