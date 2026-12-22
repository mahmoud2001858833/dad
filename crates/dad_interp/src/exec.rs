//! تنفيذ الجمل وتقييم التعابير.

use crate::builtins::Args;
use crate::env::Binding;
use crate::ops::{error, from_big};
use crate::{Eval, Interp, RuntimeError, Value, MAX_DEPTH};
use dad_ast::*;
use dad_diagnostics::{closest, foreign_word, ErrorCode};
use dad_lexer::{keyword, keyword_text, KEYWORDS};
use dad_span::Span;
use num_bigint::BigInt;

/// كيف انتهت الجملة. `Return` ستضاف مع الدوال في المرحلة ٥.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ControlFlow {
    Normal,
    Break,
    Continue,
}

impl Interp<'_> {
    pub(crate) fn exec_all(&mut self, stmts: &[Stmt]) -> Eval<ControlFlow> {
        for s in stmts {
            let flow = self.exec(s)?;
            if flow != ControlFlow::Normal {
                return Ok(flow);
            }
        }
        Ok(ControlFlow::Normal)
    }

    /// الكتلة تنشئ نطاقاً: ما يُعرَّف داخلها لا يُرى بعدها.
    fn block(&mut self, b: &Block) -> Eval<ControlFlow> {
        self.env.push();
        let r = self.exec_all(&b.stmts);
        self.env.pop();
        r
    }

    fn deeper<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> Eval<T>) -> Eval<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Box::new(
                error(ErrorCode::TOO_DEEP, "العملية أطول من أن تُحسب مرة واحدة")
                    .label(span, "تداخل عميق جداً")
                    .help("قسّمها إلى أجزاء، واحفظ كل جزء في متغير"),
            ));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn exec(&mut self, s: &Stmt) -> Eval<ControlFlow> {
        match &s.kind {
            StmtKind::VarDecl {
                name,
                value,
                is_const,
                ..
            } => {
                let value = self.eval(value)?;
                if let Some(old) = self.env.in_current(name.sym) {
                    let shown = self.sm.text(name.span);
                    let mut d = error(ErrorCode::REDEFINED, format!("«{shown}» معرّف مسبقاً"))
                        .label(name.span, "تعريف ثانٍ للاسم نفسه");
                    if let Some(first) = old.defined {
                        d = d.secondary(first, "عُرّف أول مرة هنا");
                    }
                    if !old.is_const {
                        d = d.help(format!("لتغيير قيمته احذف الكلمة الأولى: {shown} = ..."));
                    }
                    return Err(Box::new(d.help("أو اختر اسماً مختلفاً")));
                }
                self.env.define(
                    name.sym,
                    Binding {
                        value,
                        is_const: *is_const,
                        defined: Some(name.span),
                    },
                );
            }
            StmtKind::Assign { target, op, value } => self.assign(target, *op, value)?,
            StmtKind::Expr(e) => {
                self.eval(e)?;
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (cond, body) in branches {
                    if self.condition(cond)? {
                        return self.block(body);
                    }
                }
                if let Some(b) = else_block {
                    return self.block(b);
                }
            }
            StmtKind::While { cond, body } => {
                while self.condition(cond)? {
                    if self.block(body)? == ControlFlow::Break {
                        break;
                    }
                }
            }
            StmtKind::For {
                pattern,
                iter,
                body,
            } => {
                let over = self.eval(iter)?;
                let items = self.make_iterator(over, iter)?;
                for value in items {
                    // نطاق جديد لكل دورة، فمتغير الحلقة لا يبقى بعدها.
                    self.env.push();
                    if let Some(name) = pattern.names.first() {
                        self.env.define(
                            name.sym,
                            Binding {
                                value,
                                is_const: false,
                                defined: Some(name.span),
                            },
                        );
                    }
                    let flow = self.block(body);
                    self.env.pop();
                    if flow? == ControlFlow::Break {
                        break;
                    }
                }
            }
            StmtKind::Break => return Ok(ControlFlow::Break),
            StmtKind::Continue => return Ok(ControlFlow::Continue),
            StmtKind::Pass => {}
            _ => return Err(not_yet(s.span)),
        }
        Ok(ControlFlow::Normal)
    }

    fn condition(&mut self, e: &Expr) -> Eval<bool> {
        let v = self.eval(e)?;
        self.boolean(&v, e)
    }

    /// مكان واحد لكل ما يمكن المرور عليه. القوائم وغيرها تُضاف هنا.
    fn make_iterator(&self, over: Value, e: &Expr) -> Eval<Box<dyn Iterator<Item = Value>>> {
        match over {
            Value::Range(r) => Ok(Box::new(r.iter().map(Value::Int))),
            Value::Str(s) => {
                let mut at = 0;
                Ok(Box::new(std::iter::from_fn(move || {
                    let c = s[at..].chars().next()?;
                    at += c.len_utf8();
                    Some(Value::text(c.to_string()))
                })))
            }
            v => {
                let mut d = error(
                    ErrorCode::NOT_ITERABLE,
                    format!("لا يمكن المرور على {}", v.described()),
                )
                .label(e.span, "حلقة «لكل» تحتاج شيئاً فيه عناصر");
                if v.is_number() {
                    d = d.help(format!(
                        "لتكرار الحلقة عدداً من المرات: في مدى({})",
                        self.sm.text(e.span)
                    ));
                }
                Err(Box::new(
                    d.help("يمكن المرور على مدى(...) أو على نص حرفاً حرفاً"),
                ))
            }
        }
    }

    // ───── الأسماء ─────

    fn assign(&mut self, target: &Expr, op: Option<BinOp>, value: &Expr) -> Eval<()> {
        let ExprKind::Name(name) = target.kind else {
            return Err(not_yet(target.span));
        };
        let new = match op {
            None => self.eval(value)?,
            Some(op) => {
                let old = self.eval(target)?;
                let add = self.eval(value)?;
                self.binary(op, &old, &add, target, value)?
            }
        };
        let shown = self.sm.text(name.span);
        match self.env.get_mut(name.sym) {
            Some(b) if !b.is_const => {
                b.value = new;
                Ok(())
            }
            Some(b) => {
                let defined = b.defined;
                let mut d = error(
                    ErrorCode::CONST_ASSIGN,
                    format!("«{shown}» ثابت، فلا تتغير قيمته"),
                )
                .label(name.span, "محاولة تغيير قيمة ثابت");
                d = match defined {
                    Some(at) => d
                        .secondary(at, "عُرّف ثابتاً هنا")
                        .help("إن كانت قيمته ستتغير، فعرّفه بكلمة «متغير» بدل «ثابت»"),
                    None => d.help(format!(
                        "«{shown}» دالة مدمجة. لاستخدام الاسم لنفسك: متغير {shown} = ..."
                    )),
                };
                Err(Box::new(d))
            }
            None => {
                let mut d = self.undefined(name, false);
                d = Box::new(d.note(format!("لتعريف متغير جديد استخدم «متغير {shown} = ...»")));
                Err(d)
            }
        }
    }

    /// اسم غير معروف، مع أقرب ما قد يقصده المستخدم.
    fn undefined(&self, name: Ident, called: bool) -> RuntimeError {
        let shown = self.sm.text(name.span);
        let normalized = self.names.resolve(name.sym);
        let kind = if called {
            "الدالة"
        } else {
            "المتغير"
        };
        let verb = if called { "معرّفة" } else { "معرّف" };
        let d = error(ErrorCode::UNDEFINED, format!("{kind} «{shown}» غير {verb}"))
            .label(name.span, "هذا الاسم غير معروف");

        if let Some(arabic) = foreign_word(shown) {
            return Box::new(
                d.help(format!(
                    "لعلك تقصد «{arabic}»؟ في ضاد نستخدم الكلمات العربية"
                ))
                .fix(format!("استبدل بـ «{arabic}»"), name.span, arabic),
            );
        }
        // «ولديه» بدل «و لديه»: الواو التصقت بالاسم.
        if let Some(rest) = normalized.strip_prefix('و') {
            let known = self.names_visible().iter().any(|(n, _)| *n == rest);
            if known || keyword(rest).is_some() {
                let tail: String = shown.chars().skip(1).collect();
                return Box::new(
                    d.help(format!(
                        "إن كنت تقصد الربط، فاترك مسافة بعد الواو: و {tail}"
                    ))
                    .fix("افصل الواو", name.span, format!("و {tail}")),
                );
            }
        }
        let visible = self.names_visible();
        let candidates = visible
            .iter()
            .map(|(n, _)| *n)
            .chain(KEYWORDS.iter().map(|(n, _)| *n));
        let Some(best) = closest(normalized, candidates) else {
            return Box::new(if called {
                d.help("تأكد من كتابة اسم الدالة")
            } else {
                d.help(
                    "تأكد من كتابة الاسم، وأنه معرّف قبل هذا السطر وفي هذه الكتلة أو كتلة تحيط بها",
                )
            });
        };
        let found = visible.iter().find(|(n, _)| *n == best).map(|(_, b)| *b);
        let written = match found {
            Some(b) => match (b.defined, &b.value) {
                (Some(at), _) => self.sm.text(at).to_owned(),
                (None, Value::Native(f)) => f.name.to_owned(),
                _ => best.to_owned(),
            },
            None => keyword(best)
                .as_ref()
                .and_then(keyword_text)
                .unwrap_or(best)
                .to_owned(),
        };
        let mut d = d;
        if let Some(at) = found.and_then(|b| b.defined) {
            d = d.secondary(at, format!("عُرّف «{written}» هنا"));
        }
        Box::new(d.help(format!("هل تقصد «{written}»؟")).fix(
            format!("استبدل بـ «{written}»"),
            name.span,
            written.clone(),
        ))
    }

    fn names_visible(&self) -> Vec<(&str, &Binding)> {
        let all = self.env.visible();
        all.into_iter()
            .filter_map(|s| Some((self.names.resolve(s), self.env.get(s)?)))
            .collect()
    }

    // ───── التعابير ─────

    pub(crate) fn eval(&mut self, e: &Expr) -> Eval<Value> {
        match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => Ok(Value::Int(*n)),
            ExprKind::Int(IntLit::Big(s)) => Ok(from_big(s.parse::<BigInt>().unwrap_or_default())),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Name(name) => match self.env.get(name.sym) {
                Some(b) => Ok(b.value.clone()),
                None => Err(self.undefined(*name, false)),
            },
            ExprKind::Str(parts) => self.deeper(e.span, |i| i.string(parts)),
            _ => self.deeper(e.span, |i| i.compound(e)),
        }
    }

    fn string(&mut self, parts: &[StrPart]) -> Eval<Value> {
        if let [StrPart::Text(t)] = parts {
            return Ok(Value::text(t.as_str()));
        }
        let mut out = String::new();
        for p in parts {
            match p {
                StrPart::Text(t) => out.push_str(t),
                StrPart::Expr(e) => out.push_str(&self.eval(e)?.display(self.western)),
            }
        }
        Ok(Value::text(out))
    }

    fn compound(&mut self, e: &Expr) -> Eval<Value> {
        match &e.kind {
            ExprKind::Binary { op, lhs, rhs } => {
                let a = self.eval(lhs)?;
                let b = self.eval(rhs)?;
                self.binary(*op, &a, &b, lhs, rhs)
            }
            ExprKind::Unary {
                op: UnOp::Not,
                expr,
            } => {
                let v = self.condition(expr)?;
                Ok(Value::Bool(!v))
            }
            ExprKind::Unary { op, expr } => {
                let v = self.eval(expr)?;
                self.negate(&v, *op == UnOp::Neg, expr, e.span)
            }
            // الطرف الثاني لا يُقيَّم إن حسم الأول النتيجة.
            ExprKind::Logical { op, lhs, rhs } => {
                let a = self.condition(lhs)?;
                let done = match op {
                    LogicOp::And => !a,
                    LogicOp::Or => a,
                };
                Ok(Value::Bool(if done { a } else { self.condition(rhs)? }))
            }
            ExprKind::Compare { first, rest } => {
                let mut left_e: &Expr = first;
                let mut left = self.eval(first)?;
                for (op, right_e) in rest {
                    let right = self.eval(right_e)?;
                    if !self.compare(*op, &left, &right, left_e, right_e)? {
                        return Ok(Value::Bool(false));
                    }
                    left = right;
                    left_e = right_e;
                }
                Ok(Value::Bool(true))
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                if self.condition(cond)? {
                    self.eval(then)
                } else {
                    self.eval(else_)
                }
            }
            ExprKind::Call { callee, args } => self.call(callee, args, e.span),
            _ => Err(not_yet(e.span)),
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Eval<Value> {
        let f = match &callee.kind {
            ExprKind::Name(n) if self.env.get(n.sym).is_none() => {
                return Err(self.undefined(*n, true))
            }
            _ => self.eval(callee)?,
        };
        let Value::Native(f) = f else {
            let shown = self.sm.text(callee.span);
            return Err(Box::new(
                error(ErrorCode::NOT_CALLABLE, format!("«{shown}» ليس دالة"))
                    .label(callee.span, format!("هذه القيمة {}", f.described()))
                    .help("الأقواس بعد الاسم تعني استدعاء دالة. إن كنت تقصد الضرب فاكتب * بينهما"),
            ));
        };
        let mut given = Args {
            span,
            name: callee.span,
            positional: vec![],
            named: vec![],
        };
        for a in args {
            let value = self.eval(&a.value)?;
            match a.kind {
                ArgKind::Positional => given.positional.push((value, a.value.span)),
                ArgKind::Named(n) => given.named.push((n, value, a.value.span)),
                ArgKind::Star | ArgKind::DoubleStar => return Err(not_yet(a.value.span)),
            }
        }
        self.check_args(f, &given)?;
        (f.func)(self, given)
    }
}

/// لا يصل إليه برنامج مرّ بفحص الميزات المدعومة، لكنه أسلم من الانهيار.
fn not_yet(span: Span) -> RuntimeError {
    Box::new(error(ErrorCode::NOT_YET, "هذه الميزة غير مدعومة بعد").label(span, "ميزة قادمة"))
}
