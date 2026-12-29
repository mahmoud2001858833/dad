//! تقييم التعابير.

use crate::Tree;
use dad_ast::*;
use dad_runtime::{
    bind, from_big, too_many, Args, Bounds, DictObj, Eval, Gc, Iter, Key, ListObj, Map, Method,
    Named, Scope, Shared, Spans, Value, MAX_ITEMS,
};
use dad_span::Span;
use num_bigint::BigInt;

impl Tree<'_> {
    pub fn eval(&mut self, e: &Expr) -> Eval<Value> {
        match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => Ok(Value::Int(*n)),
            ExprKind::Int(IntLit::Big(s)) => Ok(from_big(s.parse::<BigInt>().unwrap_or_default())),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Name(name) => self.read(name),
            ExprKind::Lambda(f) => Ok(self.function(f, None)),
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
                StrPart::Expr(e) => {
                    let v = self.eval(e)?;
                    out.push_str(&self.show(&v, e.span)?);
                }
            }
        }
        Ok(Value::text(out))
    }

    fn compound(&mut self, e: &Expr) -> Eval<Value> {
        match &e.kind {
            ExprKind::Str(parts) => self.string(parts),
            ExprKind::Coalesce { lhs, rhs } => match self.eval(lhs)? {
                Value::Null => self.eval(rhs),
                v => Ok(v),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let a = self.eval(lhs)?;
                let b = self.eval(rhs)?;
                self.binary(*op, &a, &b, lhs.span, rhs.span)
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
                self.negate(&v, *op == UnOp::Neg, expr.span, e.span)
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
                for (i, (op, right_e)) in rest.iter().enumerate() {
                    let right = self.eval(right_e)?;
                    let v = self.compared(*op, &left, &right, left_e.span, right_e.span)?;
                    if i + 1 == rest.len() {
                        return Ok(v);
                    }
                    if !self.boolean(&v, left_e.span)? {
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
            ExprKind::Super => Err(self.bare_super(e.span)),
            ExprKind::Attr { obj, name } => {
                if let Some(found) = self.super_attr(obj, name)? {
                    return Ok(bind(found));
                }
                let o = self.eval(obj)?;
                self.get_attr(&o, (name.sym, name.span), obj.span)
            }
            ExprKind::Index { obj, index } => {
                let o = self.eval(obj)?;
                let i = self.eval(index)?;
                self.index(&o, &i, obj.span, index.span)
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                let o = self.eval(obj)?;
                let bounds = self.bounds([start, end, step], e.span)?;
                self.slice(&o, bounds, obj.span)
            }
            ExprKind::List(items) => Ok(Value::list(self.all(items)?)),
            ExprKind::Tuple(items) => Ok(Value::tuple(self.all(items)?)),
            ExprKind::Dict(pairs) => {
                let made = Shared::new(Map::default());
                for (k, v) in pairs {
                    let key = self.eval(k)?;
                    let key = self.key(&key, k.span)?;
                    let v = self.eval(v)?;
                    let key = self.known_key(&made, key, k.span)?;
                    made.grow(|d| d.insert(key, v));
                }
                Ok(Value::Dict(made))
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                let mut out = Out::List(Shared::new(vec![]));
                if *kind == CompKind::Dict {
                    out = Out::Dict(Shared::new(Map::default()));
                }
                let scope = self.tree.scope;
                let result = self.comprehension(clauses, element, value.as_deref(), &mut out);
                self.tree.scope = scope;
                result?;
                Ok(match out {
                    // عناصرها محسوبة هنا كلها، والآلة الافتراضية تحسبها عند طلبها.
                    Out::List(items) if *kind == CompKind::Generator => Value::Iter(
                        dad_runtime::IterObj::new(dad_runtime::Iter::List(items, 0, false)),
                    ),
                    Out::List(items) => Value::List(items),
                    Out::Dict(d) => Value::Dict(d),
                })
            }
            _ => Ok(Value::Null),
        }
    }

    fn all(&mut self, items: &[Expr]) -> Eval<Vec<Value>> {
        items.iter().map(|e| self.eval(e)).collect()
    }

    fn comprehension(
        &mut self,
        clauses: &[CompClause],
        element: &Expr,
        value: Option<&Expr>,
        out: &mut Out,
    ) -> Eval<()> {
        match clauses.split_first() {
            None => {
                let v = self.eval(element)?;
                match (out, value) {
                    (Out::Dict(d), Some(value)) => {
                        let key: Key = self.key(&v, element.span)?;
                        let v = self.eval(value)?;
                        let d = *d;
                        let key = self.known_key(&d, key, element.span)?;
                        d.grow(|d| d.insert(key, v));
                    }
                    (Out::List(items), _) => {
                        if items.data.borrow().len() >= MAX_ITEMS {
                            return Err(too_many(element.span));
                        }
                        items.grow(|l| l.push(v));
                    }
                    _ => {}
                }
                Ok(())
            }
            Some((CompClause::If(cond), rest)) => {
                if self.condition(cond)? {
                    self.comprehension(rest, element, value, out)?;
                }
                Ok(())
            }
            Some((CompClause::For { iter, .. }, _)) => {
                let over = self.eval(iter)?;
                let mut it = self.iterate(&over, iter.span, true)?;
                let outer = self.tree.scope;
                // المكرر والناتج والنطاق الخارجي وُلدت كلها قبل الحلقة.
                let _hold = self.heap.hold();
                let result = self.comprehension_for(&mut it, clauses, element, value, out);
                it.release();
                self.tree.scope = outer;
                result
            }
        }
    }

    fn comprehension_for(
        &mut self,
        it: &mut Iter,
        clauses: &[CompClause],
        element: &Expr,
        value: Option<&Expr>,
        out: &mut Out,
    ) -> Eval<()> {
        let Some((CompClause::For { pattern, iter }, rest)) = clauses.split_first() else {
            return Ok(());
        };
        let outer = self.tree.scope;
        while let Some(v) = self.advance(it, iter.span)? {
            self.step(iter.span)?;
            self.tree.scope = Some(Scope::new(pattern.names.len(), outer));
            self.unpack(pattern, v, iter.span)?;
            self.comprehension(rest, element, value, out)?;
            self.tree.scope = outer;
            self.safepoint();
        }
        Ok(())
    }

    // ───── الاستدعاء ─────

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Eval<Value> {
        // الدالة الملحقة تُستدعى مباشرة بلا إنشاء دالة مربوطة.
        let (func, this) = match &callee.kind {
            ExprKind::Super => return Err(self.bare_super(callee.span)),
            ExprKind::Attr { obj, name } => match self.super_attr(obj, name)? {
                Some(found) => found,
                None => {
                    let o = self.eval(obj)?;
                    self.method(&o, (name.sym, name.span), obj.span)?
                }
            },
            _ => (self.eval(callee)?, None),
        };
        let mut positional = Vec::with_capacity(args.len());
        let mut spans = Vec::with_capacity(args.len());
        let mut named: Vec<Named> = vec![];
        for a in args {
            let value = self.eval(&a.value)?;
            let at = a.value.span;
            match a.kind {
                ArgKind::Positional => {
                    positional.push(value);
                    spans.push(at);
                }
                ArgKind::Named(n) => named.push((n.sym, value, n.span)),
                ArgKind::Star => {
                    positional.extend(self.collect(&value, at)?);
                    spans.resize(positional.len(), at);
                }
                ArgKind::DoubleStar => self.spread_named(&value, at, &mut named)?,
            }
        }
        let given = Args {
            span,
            name: callee.span,
            this: Value::Unset,
            positional: &positional,
            spans: Spans::Each(&spans),
            named: &named,
        };
        self.call_with(&func, this, given)
    }

    /// `الأصل().س`، أو None إن كان `obj` شيئاً آخر.
    fn super_attr(&mut self, obj: &Expr, name: &Ident) -> Eval<Option<Method>> {
        let args = match &obj.kind {
            ExprKind::Super => return Err(self.bare_super(obj.span)),
            ExprKind::Call { callee, args } if callee.kind == ExprKind::Super => args,
            _ => return Ok(None),
        };
        if !args.is_empty() {
            return Err(self.super_args(obj.span));
        }
        let this = self.tree.this;
        self.0
            .super_attr(this, (name.sym, name.span), obj.span)
            .map(Some)
    }

    /// حدود التقطيع الثلاثة. `whole` مكان التعبير كله.
    pub fn bounds(&mut self, parts: [&Option<Box<Expr>>; 3], whole: Span) -> Eval<Bounds> {
        let mut out: Bounds = [None; 3];
        for (slot, e) in out.iter_mut().zip(parts) {
            if let Some(e) = e {
                let v = self.eval(e)?;
                *slot = self.bound(&v, e.span)?;
            }
        }
        self.check_step(&out, parts[2].as_ref().map_or(whole, |e| e.span))?;
        Ok(out)
    }
}

enum Out {
    List(Gc<ListObj>),
    Dict(Gc<DictObj>),
}
