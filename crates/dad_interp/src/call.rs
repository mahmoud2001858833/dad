//! استدعاء الدوال: توزيع القيم على المعاملات، والنطاق الجديد، وحدود التكرار.

use crate::exec::ControlFlow;
use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, FuncKind, Function, Key, Map, NativeFn, Scope, Shared, Value};
use crate::{Eval, Frame, Interp, MAX_CALLS};
use dad_ast::{Param, ParamKind};
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_span::{eastern, Span};
use std::rc::Rc;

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

impl Interp {
    /// يستدعي أي قيمة قابلة للاستدعاء. `this` هو الكائن الذي قبل النقطة.
    pub fn call_with(&mut self, f: &Value, this: Option<Value>, mut a: Args) -> Eval<Value> {
        match f {
            Value::Native(n) => {
                match this {
                    Some(v) => a.this = v,
                    // قائمة.أضف(ق، ١): الكائن أول قيمة.
                    None if n.method && !a.positional.is_empty() => {
                        a.this = a.positional.remove(0).0;
                    }
                    None => {}
                }
                self.check_args(n, &a)?;
                self.tick(a.span)?;
                (n.func)(self, a)
            }
            Value::Function(f) => {
                if let Some(v) = this {
                    a.positional.insert(0, (v, a.name));
                }
                self.call_function(f, a)
            }
            Value::Bound(b) => {
                let b = b.clone();
                self.call_with(&b.func, Some(b.this.clone()), a)
            }
            Value::Class(c) => self.construct(c, a),
            Value::Instance(i) if i.class.find(self.syms.call).is_some() => {
                let Some(m) = i.class.find(self.syms.call) else {
                    return Ok(Value::Null);
                };
                self.call_with(&m, Some(f.clone()), a)
            }
            _ => {
                let shown = self.sm.text(a.name);
                Err(
                    error(ErrorCode::NOT_CALLABLE, format!("«{shown}» ليس دالة"))
                        .label(a.name, format!("هذه القيمة {}", f.described()))
                        .help("الأقواس بعد الاسم تعني استدعاء دالة. إن كنت تقصد الضرب فاكتب * بينهما")
                        .into(),
                )
            }
        }
    }

    fn call_function(&mut self, f: &Rc<Function>, a: Args) -> Eval<Value> {
        self.tick(a.span)?;
        if self.calls >= MAX_CALLS || self.stack_low() {
            return Err(self.too_deep(a.span));
        }
        let slots = f.decl.body.slots as usize;
        let scope = if slots == 0 {
            f.scope.clone()
        } else {
            Some(Scope::new(slots, f.scope.clone()))
        };
        let this = f
            .owner
            .as_ref()
            .and_then(|c| Some((a.get(0)?.clone(), c.clone())))
            .filter(|_| f.kind != FuncKind::Static);
        let called = a.span;
        let frame = Frame {
            scope,
            module: f.module,
            this,
        };
        let outer = std::mem::replace(&mut self.frame, frame);
        let depth = std::mem::take(&mut self.depth);
        self.calls += 1;
        let result = match self.bind(f, a) {
            // الخطأ في عدد القيم يخص مكان الاستدعاء، لا الدالة.
            Err(r) => Err(r),
            Ok(()) => match self.exec_all(&f.decl.body.stmts) {
                Ok(ControlFlow::Return(v)) => Ok(v),
                Ok(_) => Ok(Value::Null),
                Err(mut r) => {
                    r.leave(format!("«{}»", f.name), called);
                    Err(r)
                }
            },
        };
        self.calls -= 1;
        self.depth = depth;
        self.frame = outer;
        result
    }

    /// يضع كل قيمة في معاملها. نطاق الدالة الجديد هو الحالي الآن.
    fn bind(&mut self, f: &Function, a: Args) -> Eval<()> {
        let params = &f.decl.params;
        // دالة الصنف تأخذ «ذات» تلقائياً، فلا نعدّها في الرسائل.
        let hidden = usize::from(f.owner.is_some() && f.kind != FuncKind::Static);
        let mut given: Vec<Option<Value>> = vec![None; params.len()];
        let mut rest = vec![];
        let mut options = Map::default();
        let normal: Vec<usize> = (0..params.len())
            .filter(|i| params[*i].kind == ParamKind::Normal)
            .collect();
        let star = params.iter().position(|p| p.kind == ParamKind::Star);
        let double = params.iter().position(|p| p.kind == ParamKind::DoubleStar);
        let count = a.positional.len();
        // بعد * لا تُعطى المعاملات إلا بأسمائها.
        let before = |i: &&usize| star.is_none_or(|s| **i < s);
        let open: Vec<usize> = normal.iter().filter(before).copied().collect();
        for (i, (v, at)) in a.positional.into_iter().enumerate() {
            match open.get(i) {
                Some(p) => given[*p] = Some(v),
                None if star.is_some() => rest.push(v),
                None => {
                    let d = self
                        .arity(f, hidden)
                        .label(at, "هذه القيمة زائدة")
                        .note(format!("أُعطيت {}", values(count.saturating_sub(hidden))));
                    return Err(d.into());
                }
            }
        }
        for (name, v, at) in a.named {
            let found = normal.iter().find(|i| params[**i].name.sym == name);
            let shown = self.names.shown(name).to_owned();
            match found {
                Some(i) if given[*i].is_some() => {
                    return Err(error(
                        ErrorCode::BAD_ARITY,
                        format!("المعامل «{shown}» أُعطي مرتين"),
                    )
                    .label(at, "له قيمة من قبل")
                    .help("احذف واحدة من القيمتين")
                    .into())
                }
                Some(i) => given[*i] = Some(v),
                None if double.is_some() => {
                    let key = self.key(&Value::text(shown), at)?;
                    options.insert(key, v);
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
                        .map(|i| params[*i].name.sym)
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
            .filter(|i| given[**i].is_none() && params[**i].default.is_none())
            .map(|i| format!("«{}»", self.names.shown(params[*i].name.sym)))
            .collect();
        if !missing.is_empty() {
            let d = self
                .arity(f, hidden)
                .label(a.span, format!("ينقص: {}", missing.join("، ")));
            return Err(d.into());
        }
        for (i, p) in params.iter().enumerate() {
            let v = match p.kind {
                ParamKind::Star => Value::tuple(std::mem::take(&mut rest)),
                ParamKind::DoubleStar => Value::Dict(Shared::new(std::mem::take(&mut options))),
                ParamKind::Normal => match (given[i].take(), &p.default) {
                    (Some(v), _) => v,
                    // تُحسب عند كل استدعاء، فلا تتشارك الاستدعاءات قائمة واحدة.
                    (None, Some(e)) => self.eval(e)?,
                    (None, None) => Value::Null,
                },
            };
            self.store(&p.name, v);
        }
        Ok(())
    }

    fn arity(&self, f: &Function, hidden: usize) -> Diagnostic {
        let visible = &f.decl.params[hidden.min(f.decl.params.len())..];
        let normal = |p: &&Param| p.kind == ParamKind::Normal;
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
        let hidden = usize::from(f.owner.is_some() && f.kind != FuncKind::Static);
        let params: Vec<String> = f
            .decl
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
                    .as_ref()
                    .map_or(String::new(), |d| format!(" = {}", self.sm.text(d.span)));
                format!("{star}{}{default}", self.names.shown(p.name.sym))
            })
            .collect();
        let name = f.name.rsplit('.').next().unwrap_or(&f.name);
        format!("{name}({})", params.join("، "))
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
                    d.help(format!("المتاح: {}", f.named.join("، ")))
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
        let at = a
            .positional
            .get(f.max.unwrap_or(usize::MAX))
            .map_or(a.span, |(_, s)| *s);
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
        self.call_with(f, None, Args::inner(span, [v]))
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

pub fn example(f: &NativeFn) -> String {
    format!("مثال: {}", f.example)
}
