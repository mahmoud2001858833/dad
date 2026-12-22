//! الخصائص بعد النقطة: القراءة، والكتابة، والدوال المربوطة، و«الأصل».

use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Bound, Class, FuncKind, Layout, NativeFn, Value};
use crate::{Eval, Interp};
use dad_ast::{Expr, ExprKind, Ident};
use dad_diagnostics::{closest, ErrorCode};
use dad_span::{Span, Symbol};
use std::rc::Rc;

/// دالة، والكائن الذي ستعمل عليه إن وُجد.
type Method = (Value, Option<Value>);

static NOTHING: NativeFn = NativeFn {
    name: "بناء",
    min: 0,
    max: Some(0),
    named: &[],
    func: |_, _| Ok(Value::Null),
    example: "الأصل().بناء()",
    method: true,
};

pub fn bind((func, this): Method) -> Value {
    match this {
        Some(this) => Value::Bound(Rc::new(Bound { this, func })),
        None => func,
    }
}

impl Interp {
    pub fn get_attr(&mut self, o: &Value, name: &Ident, at: Span) -> Eval<Value> {
        self.method(o, name, at).map(bind)
    }

    /// القيمة بعد النقطة. الدالة الملحقة ترجع مع كائنها دون ربطهما، لأن أغلبها يُستدعى فوراً.
    pub fn method(&mut self, o: &Value, name: &Ident, at: Span) -> Eval<Method> {
        match self.find_attr(o, name.sym, name.span)? {
            Some(found) => Ok(found),
            None => Err(self.no_attr(o, name.sym, name.span, at)),
        }
    }

    pub fn find_attr(&mut self, o: &Value, name: Symbol, at: Span) -> Eval<Option<Method>> {
        match o {
            Value::Module(id) => {
                let v = self.exported(*id, name);
                if !matches!(v, Value::Unset) {
                    return Ok(Some((v, None)));
                }
                let child = self.modules[id.0 as usize].children.get(&name);
                return Ok(child.map(|c| (Value::Module(*c), None)));
            }
            Value::Class(c) => {
                return Ok(c.find(name).map(|v| match &v {
                    Value::Function(f) if f.kind == FuncKind::ClassMethod => (v, Some(o.clone())),
                    _ => (v, None),
                }))
            }
            _ => {}
        }
        let class = self.class_of(o);
        let found = class.find(name);
        if let Some(v @ Value::Function(f)) = &found {
            if f.kind == FuncKind::Property {
                let v = self.call_with(v, Some(o.clone()), Args::inner(at, []))?;
                return Ok(Some((v, None)));
            }
        }
        if let Value::Instance(i) = o {
            if let Some(v) = i.fields.borrow().get(&name) {
                return Ok(Some((v.clone(), None)));
            }
        }
        let found = found.or_else(|| match o {
            // صنف يرث قائمة: دوال القائمة موجودة في أصله، فلا حاجة لبحث آخر.
            Value::Instance(i) if i.error.is_some() && name == self.syms.kind => {
                Some(Value::text(i.class.name.as_str()))
            }
            _ => None,
        });
        Ok(found.map(|v| match &v {
            Value::Function(f) => match f.kind {
                FuncKind::Static => (v, None),
                FuncKind::ClassMethod => (v, Some(Value::Class(class))),
                _ => (v, Some(o.clone())),
            },
            Value::Native(n) if n.method => (v, Some(o.clone())),
            _ => (v, None),
        }))
    }

    /// قيمة موجودة فعلاً بعد النقطة، دون تشغيل أي شيفرة.
    pub fn stored(&self, o: &Value, name: Symbol) -> Option<Value> {
        match o {
            Value::Module(id) => {
                let v = self.exported(*id, name);
                (!matches!(v, Value::Unset)).then_some(v)
            }
            Value::Class(c) => c.find(name),
            Value::Instance(i) => i.fields.borrow().get(&name).cloned(),
            _ => None,
        }
    }

    /// كل ما يصلح بعد النقطة، بلا تكرار.
    pub fn attr_names(&self, o: &Value) -> Vec<Symbol> {
        let mut all: Vec<Symbol> = vec![];
        let class = |c: &Class, all: &mut Vec<Symbol>| {
            all.extend(c.attrs.borrow().keys());
            for p in &c.mro {
                all.extend(p.attrs.borrow().keys());
            }
        };
        match o {
            Value::Module(id) => {
                let m = &self.modules[id.0 as usize];
                all.extend(&m.exports);
                all.extend(m.children.keys());
            }
            Value::Class(c) => class(c, &mut all),
            Value::Instance(i) => {
                all.extend(i.fields.borrow().keys());
                class(&i.class, &mut all);
            }
            _ => class(&self.class_of(o), &mut all),
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|s| seen.insert(*s));
        all
    }

    pub fn no_attr(&self, o: &Value, name: Symbol, at: Span, obj: Span) -> Box<Raise> {
        let shown = self.names.shown(name).to_owned();
        let owner = match o {
            Value::Module(id) => format!("الوحدة «{}»", self.modules[id.0 as usize].name),
            Value::Class(c) => format!("الصنف «{}»", c.name),
            Value::Null => {
                return error(
                    ErrorCode::NO_ATTRIBUTE,
                    format!("لا يمكن قراءة «{shown}» من عدم"),
                )
                .label(obj, "هذه القيمة عدم")
                .secondary(at, "والمطلوب خاصية منها")
                .help("تحقق أولاً: إذا القيمة ليس هو عدم")
                .into()
            }
            _ => o.described().into_owned(),
        };
        let mut d = error(
            ErrorCode::NO_ATTRIBUTE,
            format!("لا يوجد «{shown}» في {owner}"),
        )
        .label(at, "خاصية غير موجودة");
        let all = self.attr_names(o);
        let options = all.iter().map(|s| self.names.resolve(*s));
        let options = options.filter(|n| !n.starts_with("عامل "));
        let best = closest(self.names.resolve(name), options);
        if let Some(best) = best.and_then(|b| self.names.find(b)) {
            let best = self.names.shown(best).to_owned();
            d = d
                .help(format!("هل تقصد «{best}»؟"))
                .fix(format!("استبدل بـ «{best}»"), at, best);
        } else if let Value::Instance(_) = o {
            d = d.help(format!("إن كان حقلاً، فأنشئه في بناء: ذات.{shown} = ..."));
        }
        Box::<Raise>::from(d).with("الخاصية", Value::text(shown))
    }

    pub fn set_attr(&mut self, o: &Value, name: &Ident, v: Value, at: Span) -> Eval<()> {
        self.set_attr_sym(o, name.sym, v, at)
    }

    pub fn set_attr_sym(&mut self, o: &Value, name: Symbol, v: Value, at: Span) -> Eval<()> {
        match o {
            Value::Instance(i) => {
                if let Some(Value::Function(f)) = i.class.find(name) {
                    if f.kind == FuncKind::Property {
                        let shown = self.names.shown(name);
                        return Err(error(
                            ErrorCode::NO_ATTRIBUTE,
                            format!("«{shown}» خاصية محسوبة، فلا يُسند إليها"),
                        )
                        .label(at, "تُحسب كل مرة من دالتها")
                        .secondary(f.decl.head, "معرّفة هنا بـ @خاصية")
                        .help("غيّر الحقول التي تُحسب منها")
                        .into());
                    }
                }
                let _old = i.fields.borrow_mut().insert(name, v);
                Ok(())
            }
            Value::Class(c) if !c.builtin => {
                let _old = c.attrs.borrow_mut().insert(name, v);
                Ok(())
            }
            _ => {
                let what = match o {
                    Value::Module(_) => "وحدة من خارجها".into(),
                    Value::Class(_) => "صنف مدمج".into(),
                    _ => o.described(),
                };
                Err(error(
                    ErrorCode::NO_ATTRIBUTE,
                    format!("لا يمكن تغيير خصائص {what}"),
                )
                .label(at, "الإسناد إلى خاصية يعمل مع كائنات أصنافك فقط")
                .into())
            }
        }
    }

    pub fn del_attr(&mut self, o: &Value, name: &Ident, obj: Span) -> Eval<()> {
        let removed = match o {
            Value::Instance(i) => i.fields.borrow_mut().shift_remove(&name.sym),
            _ => None,
        };
        if removed.is_some() {
            return Ok(());
        }
        Err(self.no_attr(o, name.sym, name.span, obj))
    }

    // ───── الأصل ─────

    pub fn bare_super(&self, at: Span) -> Box<Raise> {
        error(ErrorCode::SUPER_OUTSIDE, "«الأصل» تحتاج نقطة ودالة بعدها")
            .label(at, "ماذا نستدعي من الصنف الأب؟")
            .help("مثال: الأصل().بناء(الاسم)")
            .into()
    }

    /// `الأصل().س`: نبحث في أصول الصنف الذي كُتبت فيه الدالة، لا في صنف الكائن.
    pub fn super_attr(&mut self, obj: &Expr, name: &Ident) -> Eval<Option<Method>> {
        let ExprKind::Call { callee, args } = &obj.kind else {
            return match obj.kind {
                ExprKind::Super => Err(self.bare_super(obj.span)),
                _ => Ok(None),
            };
        };
        if callee.kind != ExprKind::Super {
            return Ok(None);
        }
        if !args.is_empty() {
            return Err(error(ErrorCode::BAD_ARITY, "«الأصل» لا تأخذ أي قيمة")
                .label(obj.span, "اتركها بأقواس فارغة")
                .help("القيم تُعطى للدالة بعدها: الأصل().بناء(الاسم)")
                .into());
        }
        let Some((this, owner)) = self.frame.this.clone() else {
            return Err(self.bare_super(obj.span));
        };
        let Some(parent) = owner.mro.first() else {
            return Err(error(
                ErrorCode::SUPER_OUTSIDE,
                format!("الصنف «{}» لا يرث صنفاً آخر", owner.name),
            )
            .label(obj.span, "لا يوجد صنف أب")
            .help(format!("ليرث صنفاً: صنف {} يرث ...", owner.name))
            .into());
        };
        match parent.find(name.sym) {
            Some(v) => Ok(Some(match &v {
                Value::Function(f) if f.kind == FuncKind::Property => {
                    let v = self.call_with(&v, Some(this), Args::inner(name.span, []))?;
                    (v, None)
                }
                Value::Function(f) if f.kind == FuncKind::Static => (v, None),
                Value::Function(_) => (v, Some(this)),
                Value::Native(n) if n.method => (v, Some(this)),
                _ => (v, None),
            })),
            // أب بلا «بناء» مقبول، حتى لا يتعطل الابن إن أُضيفت لاحقاً.
            None if name.sym == self.syms.init && parent.layout == Layout::Object => {
                Ok(Some((Value::Native(&NOTHING), Some(this))))
            }
            None => Err(self.no_attr(&Value::Class(parent.clone()), name.sym, name.span, obj.span)),
        }
    }
}
