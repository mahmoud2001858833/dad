//! تقييم التعابير.

use crate::ops::{error, from_big};
use crate::value::{Args, Key, Map, Scope, Shared, Value};
use crate::{Eval, Interp};
use dad_ast::*;
use dad_diagnostics::ErrorCode;
use dad_span::Span;
use num_bigint::BigInt;

impl Interp {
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
                for (op, right_e) in rest {
                    let right = self.eval(right_e)?;
                    if !self.compare(*op, &left, &right, left_e.span, right_e.span)? {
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
                    return Ok(crate::attrs::bind(found));
                }
                let o = self.eval(obj)?;
                self.get_attr(&o, name, obj.span)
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
                let bounds = self.bounds([start, end, step])?;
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
                    made.data.borrow_mut().insert(key, v);
                }
                Ok(Value::Dict(made))
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                let mut out = Out::List(vec![]);
                if *kind == CompKind::Dict {
                    out = Out::Dict(Shared::new(Map::default()));
                }
                let scope = self.frame.scope.clone();
                let result = self.comprehension(clauses, element, value.as_deref(), &mut out);
                self.frame.scope = scope;
                result?;
                Ok(match out {
                    Out::List(items) => Value::list(items),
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
                        let d = d.clone();
                        let key = self.known_key(&d, key, element.span)?;
                        d.data.borrow_mut().insert(key, v);
                    }
                    (Out::List(items), _) => {
                        if items.len() >= crate::ops::MAX_ITEMS {
                            return Err(crate::ops::too_many(element.span));
                        }
                        items.push(v);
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
            Some((CompClause::For { pattern, iter }, rest)) => {
                let over = self.eval(iter)?;
                let mut it = self.iterate(&over, iter.span, true)?;
                let outer = self.frame.scope.clone();
                while let Some(v) = self.advance(&mut it, iter.span)? {
                    self.tick(iter.span)?;
                    self.frame.scope = Some(Scope::new(pattern.names.len(), outer.clone()));
                    self.unpack(pattern, v, iter.span)?;
                    self.comprehension(rest, element, value, out)?;
                    self.frame.scope.clone_from(&outer);
                }
                Ok(())
            }
        }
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
                    self.method(&o, name, obj.span)?
                }
            },
            _ => (self.eval(callee)?, None),
        };
        let mut given = Args {
            span,
            name: callee.span,
            this: Value::Unset,
            positional: Vec::with_capacity(args.len()),
            named: vec![],
        };
        for a in args {
            let value = self.eval(&a.value)?;
            let at = a.value.span;
            match a.kind {
                ArgKind::Positional => given.positional.push((value, at)),
                ArgKind::Named(n) => given.named.push((n.sym, value, n.span)),
                ArgKind::Star => {
                    let items = self.collect(&value, at)?;
                    given.positional.extend(items.into_iter().map(|v| (v, at)));
                }
                ArgKind::DoubleStar => self.spread_named(&value, at, &mut given)?,
            }
        }
        self.call_with(&func, this, given)
    }

    fn spread_named(&mut self, v: &Value, at: Span, given: &mut Args) -> Eval<()> {
        let Value::Dict(d) = v.base() else {
            return Err(error(
                ErrorCode::BAD_ARGUMENT,
                format!("** تحتاج قاموساً، لا {}", v.described()),
            )
            .label(at, "المطلوب هنا قاموس مفاتيحه أسماء المعاملات")
            .help("للقوائم والصفوف استخدم نجمة واحدة: *القيم")
            .into());
        };
        let pairs: Vec<(Value, Value)> = d
            .data
            .borrow()
            .iter()
            .map(|(k, v)| (k.value.clone(), v.clone()))
            .collect();
        for (k, v) in pairs {
            let Some(name) = k.as_str() else {
                return Err(error(
                    ErrorCode::BAD_ARGUMENT,
                    format!("مفاتيح ** يجب أن تكون نصوصاً، لا {}", k.described()),
                )
                .label(at, "في هذا القاموس مفتاح ليس نصاً")
                .into());
            };
            let name = self.sym(name);
            given.named.push((name, v, at));
        }
        Ok(())
    }
}

enum Out {
    List(Vec<Value>),
    Dict(std::rc::Rc<crate::value::DictObj>),
}
