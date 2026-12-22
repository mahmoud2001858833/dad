//! تعريف الأصناف وإنشاء كائناتها.

use crate::call::example;
use crate::ops::error;
use crate::value::{Args, Class, Instance, Layout, Map, NativeFn, Shared, Value};
use crate::{Eval, Interp};
use dad_ast::{ClassDecl, StmtKind};
use dad_diagnostics::ErrorCode;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

/// بناء الاستثناءات: خطأ_قيمة("الرسالة").
pub static ERROR_INIT: NativeFn = NativeFn {
    name: "بناء",
    min: 0,
    max: Some(1),
    named: &[],
    func: |i, a| {
        if let (Value::Instance(this), Some(m)) = (&a.this, a.get(0)) {
            let name = i.syms.message;
            this.fields.borrow_mut().insert(name, m.clone());
        }
        Ok(Value::Null)
    },
    example: "خطأ_قيمة(\"العمر لا يكون سالباً\")",
    method: true,
};

impl Interp {
    pub fn class_decl(&mut self, c: &ClassDecl) -> Eval<Value> {
        let name = self.names.shown(c.name.sym).to_owned();
        let mut mro = vec![];
        let mut layout = Layout::Object;
        if let Some(p) = &c.parent {
            let v = self.eval(p)?;
            let Value::Class(parent) = v else {
                return Err(error(
                    ErrorCode::BAD_PARENT,
                    format!("«{}» ليس صنفاً، فلا يُورَث", self.sm.text(p.span)),
                )
                .label(p.span, format!("هذه القيمة {}", v.described()))
                .help("بعد «يرث» يأتي اسم صنف، بلا أقواس")
                .into());
            };
            if parent.layout == Layout::Closed {
                return Err(error(
                    ErrorCode::BAD_PARENT,
                    format!("النوع «{}» لا يُورَث", parent.name),
                )
                .label(p.span, "نوع مدمج قيمه ثابتة")
                .help("احفظ القيمة في حقل داخل صنفك بدل وراثتها")
                .note("من الأنواع المدمجة يمكن وراثة: قائمة، وقاموس، ومجموعة، وأنواع الأخطاء")
                .into());
            }
            layout = parent.layout;
            mro.push(parent.clone());
            mro.extend(parent.mro.iter().cloned());
        }
        let class = Rc::new(Class {
            name,
            mro,
            attrs: RefCell::new(IndexMap::new()),
            layout,
            builtin: false,
            make: None,
            doc: c.doc.clone(),
        });
        for s in &c.body.stmts {
            let (sym, v) = match &s.kind {
                StmtKind::VarDecl { name, value, .. } => (name.sym, self.eval(value)?),
                StmtKind::FuncDecl(f) => match &f.name {
                    Some(n) => (n.sym, self.function(f, Some(class.clone()))),
                    None => continue,
                },
                _ => continue,
            };
            class.attrs.borrow_mut().insert(sym, v);
        }
        Ok(Value::Class(class))
    }

    /// استدعاء الصنف: ينشئ كائناً ويشغّل «بناء».
    pub fn construct(&mut self, class: &Rc<Class>, a: Args) -> Eval<Value> {
        if class.builtin && class.layout != Layout::Error {
            let Some(make) = class.make else {
                return Err(error(
                    ErrorCode::NOT_CALLABLE,
                    format!("لا يمكن إنشاء قيمة من النوع «{}»", class.name),
                )
                .label(a.name, "هذا النوع لا يُستدعى")
                .into());
            };
            return self.call_with(&Value::Native(make), None, a);
        }
        let made = match class.layout {
            Layout::Error => self.new_error(class.clone(), Value::text("")),
            layout => Instance {
                class: class.clone(),
                fields: RefCell::new(IndexMap::new()),
                inner: match layout {
                    Layout::List => Some(Value::list(vec![])),
                    Layout::Dict => Some(Value::Dict(Shared::new(Map::default()))),
                    Layout::Set => Some(Value::Set(Shared::new(Default::default()))),
                    _ => None,
                },
                error: None,
            },
        };
        let made = Value::Instance(Rc::new(made));
        match class.find(self.syms.init) {
            Some(init) => {
                self.call_with(&init, Some(made.clone()), a)?;
            }
            None if !a.positional.is_empty() || !a.named.is_empty() => {
                let at = a.positional.first().map(|(_, s)| *s);
                let at = at.or(a.named.first().map(|(_, _, s)| *s)).unwrap_or(a.span);
                return Err(error(
                    ErrorCode::BAD_ARITY,
                    format!("الصنف «{}» لا يأخذ أي قيمة", class.name),
                )
                .label(at, "لا توجد دالة تستقبل هذه القيمة")
                .help("عرّف في الصنف: دالة بناء(ذات، ...)")
                .into());
            }
            None => {}
        }
        Ok(made)
    }

    pub fn wrong_argument(
        &self,
        f: &NativeFn,
        v: &Value,
        at: dad_span::Span,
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
