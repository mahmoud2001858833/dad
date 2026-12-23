//! الخصائص بعد النقطة: القراءة، والكتابة، والدوال المربوطة، و«الأصل».

use crate::foreign::is_foreign;
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Class, Gc, Layout, NativeFn, Value};
use crate::{Eval, Runtime};
use dad_bytecode::FuncKind;
use dad_diagnostics::{closest, method_synonym, ErrorCode, TAKES_VALUE};
use dad_lexer::normalize_ident;
use dad_span::{Span, Symbol};

/// دالة، والكائن الذي ستعمل عليه إن وُجد.
pub type Method = (Value, Option<Value>);

static NOTHING: NativeFn = NativeFn {
    name: "بناء",
    min: 0,
    max: Some(0),
    named: &[],
    func: |_, _| Ok(Value::Null),
    example: "الأصل().بناء()",
    method: true,
    doc: "",
    head: "",
};

pub fn bind((func, this): Method) -> Value {
    match this {
        Some(this) => Value::bound(this, func),
        None => func,
    }
}

impl Runtime {
    /// `name` الاسم ومكانه، و`at` مكان الكائن.
    pub fn get_attr(&mut self, o: &Value, name: (Symbol, Span), at: Span) -> Eval<Value> {
        self.method(o, name, at).map(bind)
    }

    /// القيمة بعد النقطة. الدالة الملحقة ترجع مع كائنها دون ربطهما، لأن أغلبها يُستدعى فوراً.
    pub fn method(&mut self, o: &Value, name: (Symbol, Span), at: Span) -> Eval<Method> {
        match self.find_attr(o, name.0, name.1)? {
            Some(found) => Ok(found),
            None if is_foreign(o) => Err(self.no_foreign_attr(o, name.0, name.1)),
            None => Err(self.no_attr(o, name.0, name.1, at)),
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
                    Value::Function(f) if f.get().info.kind == FuncKind::ClassMethod => {
                        (v, Some(*o))
                    }
                    _ => (v, None),
                }))
            }
            Value::Function(_) | Value::Native(_) | Value::Bound(_) => {
                if let Some(v) = self.about(o, name) {
                    return Ok(Some((v, None)));
                }
            }
            Value::Handle(_) if is_foreign(o) => {
                return Ok(self.foreign_attr(o, name, at)?.map(|v| (v, None)));
            }
            Value::Instance(i) if !i.class().has_computed() => {
                if let Some(v) = i.fields.borrow().get(name) {
                    return Ok(Some((*v, None)));
                }
            }
            _ => {}
        }
        let class = self.class_of(o);
        let found = class.find(name);
        if let Some(v @ Value::Function(f)) = &found {
            if f.get().info.kind == FuncKind::Property {
                let v = self.call_with(v, Some(*o), Args::inner(at, &[]))?;
                return Ok(Some((v, None)));
            }
        }
        if let Value::Instance(i) = o {
            if let Some(v) = i.fields.borrow().get(name) {
                return Ok(Some((*v, None)));
            }
        }
        let found = found.or_else(|| match o {
            // صنف يرث قائمة: دوال القائمة موجودة في أصله، فلا حاجة لبحث آخر.
            Value::Instance(i) if i.is_error() && name == self.syms.kind => {
                Some(Value::text(i.class().info().name.as_str()))
            }
            _ => None,
        });
        Ok(found.map(|v| match &v {
            Value::Function(f) => match f.get().info.kind {
                FuncKind::Static => (v, None),
                FuncKind::ClassMethod => (v, Some(Value::Class(class))),
                _ => (v, Some(*o)),
            },
            Value::Native(n) if n.method => (v, Some(*o)),
            _ => (v, None),
        }))
    }

    /// «الاسم» و«الشرح» في الدوال.
    fn about(&self, f: &Value, name: Symbol) -> Option<Value> {
        let (full, doc) = match f {
            Value::Function(f) => (f.get().name.to_string(), f.get().info.doc.clone()),
            Value::Native(f) => (f.name.to_owned(), Some(f.doc.to_owned())),
            Value::Bound(b) => return self.about(&b.get().func, name),
            _ => return None,
        };
        if name == self.syms.name {
            return Some(Value::text(full.rsplit('.').next().unwrap_or(&full)));
        }
        (name == self.syms.doc).then(|| Value::text(doc.unwrap_or_default()))
    }

    /// قيمة موجودة فعلاً بعد النقطة، دون تشغيل أي شيفرة.
    pub fn stored(&self, o: &Value, name: Symbol) -> Option<Value> {
        match o {
            Value::Module(id) => {
                let v = self.exported(*id, name);
                (!matches!(v, Value::Unset)).then_some(v)
            }
            Value::Class(c) => c.find(name),
            Value::Instance(i) => i.fields.borrow().get(name).copied(),
            _ => None,
        }
    }

    /// كل ما يصلح بعد النقطة، بلا تكرار.
    pub fn attr_names(&self, o: &Value) -> Vec<Symbol> {
        let mut all: Vec<Symbol> = vec![];
        let class = |c: Gc<Class>, all: &mut Vec<Symbol>| {
            all.extend(c.attrs.borrow().keys());
            for p in &c.info().mro {
                all.extend(p.attrs.borrow().keys());
            }
        };
        match o {
            Value::Module(id) => {
                let m = &self.modules[id.0 as usize];
                all.extend(&m.exports);
                all.extend(m.children.keys());
            }
            Value::Class(c) => class(*c, &mut all),
            Value::Instance(i) => {
                all.extend(i.fields.borrow().keys());
                class(i.class(), &mut all);
            }
            _ => {
                class(self.class_of(o), &mut all);
                if let Value::Function(_) | Value::Native(_) | Value::Bound(_) = o {
                    all.extend([self.syms.name, self.syms.doc]);
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|s| seen.insert(*s));
        all
    }

    /// ما يقصده المبتدئ غالباً: دالة مدمجة، أو مفتاح قاموس، أو اسم آخر للدالة.
    /// المساعدة، ومعها الاسم البديل إن كان يصلح مكان المكتوب.
    fn meant_attr(
        &self,
        o: &Value,
        name: Symbol,
        obj: Span,
        all: &[Symbol],
    ) -> Option<(String, Option<&'static str>)> {
        if let Value::Instance(_) | Value::Module(_) | Value::Class(_) = o {
            return None;
        }
        let shown = self.names.shown(name);
        let normalized = self.names.resolve(name);
        let owner = Some(self.sm.text(obj)).filter(|t| !t.contains('\n') && t.chars().count() < 30);
        if let (Value::Dict(d), Some(owner)) = (o, owner) {
            let is_key = |k: &Value| matches!(k, Value::Str(s) if &*s.as_str() == shown);
            if d.data.borrow().keys().any(|k| is_key(&k.value)) {
                return Some((format!("للوصول إلى مفتاح اكتب: {owner}[\"{shown}\"]"), None));
            }
        }
        if TAKES_VALUE.contains(&normalized) {
            let owner = owner.unwrap_or("القيمة");
            return Some((
                format!("«{shown}» دالة تأخذ القيمة: {shown}({owner})"),
                None,
            ));
        }
        if let (Value::List(_) | Value::Tuple(_), "اربط") = (o, normalized) {
            let owner = owner.unwrap_or("القائمة");
            return Some((
                format!("«اربط» تُكتب بعد الفاصل: \"، \".اربط({owner})"),
                None,
            ));
        }
        let meant = method_synonym(normalized)?;
        let found = self.names.find(&normalize_ident(meant))?;
        all.contains(&found)
            .then(|| (format!("هل تقصد «{meant}»؟"), Some(meant)))
    }

    pub fn no_attr(&self, o: &Value, name: Symbol, at: Span, obj: Span) -> Box<Raise> {
        let shown = self.names.shown(name).to_owned();
        let owner = match o {
            Value::Module(id) => format!("الوحدة «{}»", self.modules[id.0 as usize].name),
            Value::Class(c) => format!("الصنف «{}»", c.info().name),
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
        if let Some((help, to)) = self.meant_attr(o, name, obj, &all) {
            d = d.help(help);
            if let Some(to) = to {
                d = d.fix(format!("استبدل بـ «{to}»"), at, to);
            }
            return Box::<Raise>::from(d).with("الخاصية", Value::text(shown));
        }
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
        } else {
            let mut all: Vec<&str> = all
                .iter()
                .map(|s| self.names.shown(*s))
                .filter(|n| !n.starts_with('_') && !n.starts_with("عامل ") && *n != "بناء")
                .collect();
            let more = all.len() > 12;
            all.truncate(12);
            if !all.is_empty() {
                let end = if more { "، وغيرها" } else { "" };
                d = d.help(format!("الموجود: {}{end}", all.join("، ")));
            }
        }
        Box::<Raise>::from(d).with("الخاصية", Value::text(shown))
    }

    pub fn set_attr(&mut self, o: &Value, name: Symbol, v: Value, at: Span) -> Eval<()> {
        match o {
            Value::Instance(i) => {
                let found = i.class().has_computed().then(|| i.class().find(name));
                if let Some(Some(Value::Function(f))) = found {
                    if f.get().info.kind == FuncKind::Property {
                        let shown = self.names.shown(name);
                        return Err(error(
                            ErrorCode::NO_ATTRIBUTE,
                            format!("«{shown}» خاصية محسوبة، فلا يُسند إليها"),
                        )
                        .label(at, "تُحسب كل مرة من دالتها")
                        .secondary(f.get().info.head, "معرّفة هنا بـ @خاصية")
                        .help("غيّر الحقول التي تُحسب منها")
                        .into());
                    }
                }
                i.put(name, v);
                Ok(())
            }
            Value::Class(c) if !c.info().builtin => {
                c.put(name, v);
                Ok(())
            }
            Value::Handle(_) if is_foreign(o) => {
                let name = Value::text(self.names.shown(name));
                self.ask("setattr", &[*o, name, v], at).map(|_| ())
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

    pub fn del_attr(&mut self, o: &Value, name: (Symbol, Span), obj: Span) -> Eval<()> {
        if is_foreign(o) {
            let name = (Value::text(self.names.shown(name.0)), name.1);
            return self.ask("delattr", &[*o, name.0], name.1).map(|_| ());
        }
        let removed = match o {
            Value::Instance(i) => i.fields.borrow_mut().remove(name.0),
            _ => None,
        };
        if removed.is_some() {
            return Ok(());
        }
        Err(self.no_attr(o, name.0, name.1, obj))
    }

    // ───── الأصل ─────

    pub fn bare_super(&self, at: Span) -> Box<Raise> {
        error(ErrorCode::SUPER_OUTSIDE, "«الأصل» تحتاج نقطة ودالة بعدها")
            .label(at, "ماذا نستدعي من الصنف الأب؟")
            .help("مثال: الأصل().بناء(الاسم)")
            .into()
    }

    pub fn super_args(&self, at: Span) -> Box<Raise> {
        error(ErrorCode::BAD_ARITY, "«الأصل» لا تأخذ أي قيمة")
            .label(at, "اتركها بأقواس فارغة")
            .help("القيم تُعطى للدالة بعدها: الأصل().بناء(الاسم)")
            .into()
    }

    /// `الأصل().س`: نبحث في أصول الصنف الذي كُتبت فيه الدالة، لا في صنف الكائن.
    ///
    /// `this` الكائن والصنف، و`at` مكان «الأصل()».
    pub fn super_attr(
        &mut self,
        this: Option<(Value, Gc<Class>)>,
        name: (Symbol, Span),
        at: Span,
    ) -> Eval<Method> {
        let Some((this, owner)) = this else {
            return Err(self.bare_super(at));
        };
        let Some(parent) = owner.info().mro.first().copied() else {
            return Err(error(
                ErrorCode::SUPER_OUTSIDE,
                format!("الصنف «{}» لا يرث صنفاً آخر", owner.info().name),
            )
            .label(at, "لا يوجد صنف أب")
            .help(format!("ليرث صنفاً: صنف {} يرث ...", owner.info().name))
            .into());
        };
        match parent.find(name.0) {
            Some(v) => Ok(match &v {
                Value::Function(f) if f.get().info.kind == FuncKind::Property => {
                    let v = self.call_with(&v, Some(this), Args::inner(name.1, &[]))?;
                    (v, None)
                }
                Value::Function(f) if f.get().info.kind == FuncKind::Static => (v, None),
                Value::Function(_) => (v, Some(this)),
                Value::Native(n) if n.method => (v, Some(this)),
                _ => (v, None),
            }),
            // أب بلا «بناء» مقبول، حتى لا يتعطل الابن إن أُضيفت لاحقاً.
            None if name.0 == self.syms.init && parent.info().layout == Layout::Object => {
                Ok((Value::Native(&NOTHING), Some(this)))
            }
            None => Err(self.no_attr(&Value::Class(parent), name.0, name.1, at)),
        }
    }
}
