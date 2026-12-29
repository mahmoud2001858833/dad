//! استدعاء الدوال: توزيع القيم على المعاملات، والنطاق الجديد، وحدود التكرار.

use crate::foreign::is_foreign;
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Function, Key, Map, Named, NativeFn, Shared, Value};
use crate::{Eval, Runtime};
use dad_ast::ParamKind;
use dad_bytecode::{FuncKind, ParamInfo};
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_span::{eastern, Span};

/// «قيمة واحدة»، «٣ قيم»...
pub fn values(n: usize) -> String {
    match n {
        0 => "بلا قيم".into(),
        1 => "قيمة واحدة".into(),
        2 => "قيمتين".into(),
        3..=10 => format!("{} قيم", eastern(n)),
        _ => format!("{} قيمة", eastern(n)),
    }
}

impl Runtime {
    /// يستدعي أي قيمة قابلة للاستدعاء. `this` هو الكائن الذي قبل النقطة.
    pub fn call_with(&mut self, f: &Value, this: Option<Value>, mut a: Args<'_>) -> Eval<Value> {
        match f {
            Value::Native(n) => {
                match this {
                    Some(v) => a.this = v,
                    None if n.method => a.shift(),
                    None => {}
                }
                self.call_native(n, &a)
            }
            Value::Function(f) => {
                a.this = this.unwrap_or(Value::Unset);
                self.engine.call(self, *f, a)
            }
            Value::Bound(b) => {
                let b = b.get();
                self.call_with(&b.func, Some(b.this), a)
            }
            Value::Class(c) => self.construct(c, a),
            Value::Handle(_) if is_foreign(f) => self.foreign_call(f, &a),
            _ => match self.callable(f) {
                Some(m) => self.call_with(&m, Some(*f), a),
                None => Err(self.not_callable(f, a.name)),
            },
        }
    }

    pub fn call_native(&mut self, n: &'static NativeFn, a: &Args) -> Eval<Value> {
        // القيم التي أُعطيت للدالة، وما يحمله من استدعاها.
        let _hold = self.heap.hold_native();
        self.check_args(n, a)?;
        self.step(a.span)?;
        let made = (n.func)(self, a);
        self.native_done(n.name, a.span);
        made
    }

    /// دالة «استدعاء» في صنف الكائن.
    pub fn callable(&self, v: &Value) -> Option<Value> {
        match v {
            Value::Instance(i) => i.class().find(self.syms.call),
            _ => None,
        }
    }

    pub fn not_callable(&self, f: &Value, at: Span) -> Box<Raise> {
        let shown = self.sm.text(at);
        error(ErrorCode::NOT_CALLABLE, format!("«{shown}» ليس دالة"))
            .label(at, format!("هذه القيمة {}", f.described()))
            .help("الأقواس بعد الاسم تعني استدعاء دالة. إن كنت تقصد الضرب فاكتب * بينهما")
            .into()
    }

    /// قيمة كل معامل بترتيبها. `Unset` لما لم يُعطَ وله قيمة افتراضية، والمحرك يحسبها.
    pub fn bind(&mut self, f: &Function, a: &Args) -> Eval<Vec<Value>> {
        let info = f.info.clone();
        let params = &info.params;
        // دالة الصنف تأخذ «ذات» تلقائياً، فلا نعدّها في الرسائل.
        let hidden = hidden(f);
        let mut given = vec![Value::Unset; params.len()];
        let mut rest = vec![];
        let mut options = Map::default();
        let normal: Vec<usize> = (0..params.len())
            .filter(|i| params[*i].kind == ParamKind::Normal)
            .collect();
        let star = params.iter().position(|p| p.kind == ParamKind::Star);
        let double = params.iter().position(|p| p.kind == ParamKind::DoubleStar);
        // بعد * لا تُعطى المعاملات إلا بأسمائها.
        let open = normal
            .iter()
            .filter(|i| star.is_none_or(|s| **i < s))
            .count();
        let this = (!matches!(a.this, Value::Unset)).then_some((&a.this, a.name));
        let count = a.positional.len() + usize::from(this.is_some());
        for (i, (v, at)) in this.into_iter().chain(a.each()).enumerate() {
            if i < open {
                given[normal[i]] = *v;
            } else if star.is_some() {
                rest.push(*v);
            } else {
                let d = self
                    .arity(f, hidden)
                    .label(at, "هذه القيمة زائدة")
                    .note(format!("أُعطيت {}", values(count.saturating_sub(hidden))));
                return Err(d.into());
            }
        }
        for (name, v, at) in a.named {
            let (name, at) = (*name, *at);
            let found = normal.iter().find(|i| params[**i].name == name);
            let shown = self.names.shown(name).to_owned();
            match found {
                Some(i) if !matches!(given[*i], Value::Unset) => {
                    return Err(error(
                        ErrorCode::BAD_ARITY,
                        format!("المعامل «{shown}» أُعطي مرتين"),
                    )
                    .label(at, "له قيمة من قبل")
                    .help("احذف واحدة من القيمتين")
                    .into())
                }
                Some(i) => given[*i] = *v,
                None if double.is_some() => {
                    let key = self.key(&Value::text(shown), at)?;
                    options.insert(key, *v);
                }
                None => {
                    let mut d = error(
                        ErrorCode::BAD_ARITY,
                        format!("الدالة «{}» ليس فيها معامل اسمه «{shown}»", f.name),
                    )
                    .label(at, "اسم غير معروف لهذه الدالة");
                    let names: Vec<_> = normal
                        .iter()
                        .skip(hidden)
                        .map(|i| params[*i].name)
                        .collect();
                    let wanted = self.names.resolve(name);
                    let best = closest(wanted, names.iter().map(|s| self.names.resolve(*s)));
                    d = match best.and_then(|b| self.names.find(b)) {
                        Some(b) => d.help(format!("هل تقصد «{}»؟", self.names.shown(b))),
                        None if names.is_empty() => d.help("أعطها القيم بلا أسماء"),
                        None => {
                            let all: Vec<&str> =
                                names.iter().map(|s| self.names.shown(*s)).collect();
                            d.help(format!("المتاح: {}", all.join("، ")))
                        }
                    };
                    return Err(d.into());
                }
            }
        }
        let missing: Vec<String> = normal
            .iter()
            .filter(|i| matches!(given[**i], Value::Unset) && params[**i].default.is_none())
            .map(|i| format!("«{}»", self.names.shown(params[*i].name)))
            .collect();
        // استُدعيت على الصنف نفسه بلا كائن: «ذات» ليست من كلام المستخدم، فلا نقول إنها تنقص.
        if hidden == 1 && matches!(given.first(), Some(Value::Unset)) {
            let (class, method) = match f.name.rsplit_once('.') {
                Some((c, m)) => (c, m),
                None => ("الصنف", &*f.name),
            };
            let d = error(
                ErrorCode::BAD_ARITY,
                format!("الدالة «{}» تحتاج كائناً تعمل عليه", f.name),
            )
            .label(a.span, "استُدعيت على الصنف نفسه")
            .help(format!("أنشئ كائناً أولاً: {class}(...).{method}(...)"))
            .help(format!(
                "أو أعطها الكائن أول قيمة: {class}.{method}(الكائن)"
            ));
            return Err(d.into());
        }
        if !missing.is_empty() {
            let d = self
                .arity(f, hidden)
                .label(a.span, format!("ينقص: {}", missing.join("، ")));
            return Err(d.into());
        }
        if let Some(i) = star {
            given[i] = Value::tuple(rest);
        }
        if let Some(i) = double {
            given[i] = Value::Dict(Shared::new(options));
        }
        Ok(given)
    }

    fn arity(&self, f: &Function, hidden: usize) -> Diagnostic {
        let visible = &f.info.params[hidden.min(f.info.params.len())..];
        let normal = |p: &&ParamInfo| p.kind == ParamKind::Normal;
        let most = visible.iter().filter(normal).count();
        let least = visible
            .iter()
            .filter(normal)
            .filter(|p| p.default.is_none())
            .count();
        let open = visible.iter().any(|p| p.kind == ParamKind::Star);
        let wants = match (least, most) {
            _ if open => format!("{} على الأقل", values(least)),
            (0, 0) => "لا تأخذ أي قيمة".into(),
            (l, m) if l == m => format!("تحتاج {}", values(m)),
            (0, m) => format!("تحتاج {} على الأكثر", values(m)),
            (l, m) => format!("تحتاج من {} إلى {} قيم", eastern(l), eastern(m)),
        };
        let wants = if open {
            format!("تحتاج {wants}")
        } else {
            wants
        };
        error(ErrorCode::BAD_ARITY, format!("الدالة «{}» {wants}", f.name))
            .help(format!("تعريفها: {}", self.signature(f)))
    }

    /// رأس الدالة كما كُتب، بلا «ذات».
    pub fn signature(&self, f: &Function) -> String {
        let hidden = hidden(f);
        let params: Vec<String> = f
            .info
            .params
            .iter()
            .skip(hidden)
            .map(|p| {
                let star = match p.kind {
                    ParamKind::Normal => "",
                    ParamKind::Star => "*",
                    ParamKind::DoubleStar => "**",
                };
                let default = p
                    .default
                    .map_or(String::new(), |d| format!(" = {}", self.sm.text(d)));
                format!("{star}{}{default}", self.names.shown(p.name))
            })
            .collect();
        let name = f.name.rsplit('.').next().unwrap_or(&f.name);
        format!("{name}({})", params.join("، "))
    }

    /// يضيف محتوى `**القاموس` إلى القيم المسماة.
    pub fn spread_named(&mut self, v: &Value, at: Span, named: &mut Vec<Named>) -> Eval<()> {
        let Value::Dict(d) = v.base() else {
            return Err(error(
                ErrorCode::BAD_ARGUMENT,
                format!("** تحتاج قاموساً، لا {}", v.described()),
            )
            .label(at, "المطلوب هنا قاموس مفاتيحه أسماء المعاملات")
            .help("للقوائم والصفوف استخدم نجمة واحدة: *القيم")
            .into());
        };
        let pairs: Vec<(Value, Value)> =
            d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
        for (k, v) in pairs {
            let Some(name) = k.as_str() else {
                return Err(error(
                    ErrorCode::BAD_ARGUMENT,
                    format!("مفاتيح ** يجب أن تكون نصوصاً، لا {}", k.described()),
                )
                .label(at, "في هذا القاموس مفتاح ليس نصاً")
                .into());
            };
            let name = self.sym(&name);
            named.push((name, v, at));
        }
        Ok(())
    }

    fn check_args(&self, f: &NativeFn, a: &Args) -> Eval<()> {
        for (i, (name, _, at)) in a.named.iter().enumerate() {
            let shown = self.names.shown(*name);
            let key = self.names.resolve(*name);
            if !f.named.contains(&key) {
                let mut d = error(
                    ErrorCode::BAD_ARITY,
                    format!("الدالة «{}» ليس فيها معامل اسمه «{shown}»", f.name),
                )
                .label(*at, "اسم غير معروف لهذه الدالة");
                d = if f.named.is_empty() {
                    d.help("أعطها القيم بلا أسماء")
                } else {
                    let all = if f.head.is_empty() {
                        format!("المتاح: {}", f.named.join("، "))
                    } else {
                        format!("تُكتب هكذا: {}", f.head)
                    };
                    d.help(all)
                };
                return Err(d.into());
            }
            if let Some((_, _, first)) = a.named[..i].iter().find(|(n, _, _)| n == name) {
                return Err(error(
                    ErrorCode::BAD_ARITY,
                    format!("المعامل «{shown}» أُعطي مرتين"),
                )
                .label(*at, "المرة الثانية")
                .secondary(*first, "المرة الأولى")
                .help("احذف واحدة منهما")
                .into());
            }
        }
        if f.method && matches!(a.this, Value::Unset) {
            return Err(error(
                ErrorCode::BAD_ARITY,
                format!("«{}» تحتاج كائناً تعمل عليه", f.name),
            )
            .label(a.span, "تنقص قيمة هنا")
            .help(example(f))
            .into());
        }
        let n = a.positional.len();
        if n >= f.min && f.max.is_none_or(|m| n <= m) {
            return Ok(());
        }
        let wants = match f.max {
            Some(0) => "لا تأخذ أي قيمة".into(),
            Some(m) if m == f.min => format!("تحتاج {}", values(m)),
            Some(m) if f.min == 0 => format!("تحتاج {} على الأكثر", values(m)),
            Some(m) => format!("تحتاج من {} إلى {} قيم", eastern(f.min), eastern(m)),
            None => format!("تحتاج {} على الأقل", values(f.min)),
        };
        let got = if n == 0 {
            "لم تأخذ أي قيمة".into()
        } else {
            format!("أخذت {}", values(n))
        };
        let at = a.at(f.max.unwrap_or(usize::MAX));
        let label = if n > f.min {
            "هذه القيمة زائدة"
        } else {
            "تنقص قيمة هنا"
        };
        Err(error(
            ErrorCode::BAD_ARITY,
            format!("الدالة «{}» {wants}، لكنها {got}", f.name),
        )
        .label(at, label)
        .help(example(f))
        .into())
    }

    /// يستدعي دالة أعطاها المستخدم لدالة مدمجة، مثل «المفتاح».
    pub fn call_user(&mut self, f: &Value, v: Value, span: Span) -> Eval<Value> {
        self.call_with(f, None, Args::inner(span, &[v]))
    }

    pub fn known_key(
        &mut self,
        d: &crate::value::DictObj,
        key: Key,
        span: Span,
    ) -> Result<Key, Box<Raise>> {
        self.canonical(key, span, |p| {
            let _ = d.data.borrow().get(p);
        })
    }
}

/// كم معاملاً في أول الدالة لا يكتبه المستخدم؟
pub(crate) fn hidden(f: &Function) -> usize {
    usize::from(f.owner.is_some() && f.info.kind != FuncKind::Static)
}

pub fn example(f: &NativeFn) -> String {
    format!("مثال: {}", f.example)
}
