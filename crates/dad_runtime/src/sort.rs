//! الترتيب: مستقر، ويسمح لدالة المقارنة أن ترفع خطأ.

use crate::heap::Each;
use crate::ops::compare_numbers;
use crate::value::{Args, Value};
use crate::{Eval, Runtime};
use dad_ast::CmpOp;
use dad_span::Span;
use std::cmp::Ordering;

type Pair = (Value, Value);

impl Runtime {
    /// يرتب حسب «المفتاح»، تنازلياً إن كان «معكوس» صح. المتساويات تبقى بترتيبها.
    pub fn sorted(&mut self, items: Vec<Value>, a: &Args) -> Eval<Vec<Value>> {
        let (mut key, mut down) = (None, false);
        for (name, v, at) in a.named {
            if self.names.resolve(*name) == "معكوس" {
                down = self.boolean(v, *at)?;
            } else if !matches!(v, Value::Null) {
                key = Some((*v, *at));
            }
        }
        if key.is_none() {
            // الحالة الأشيع: أعداد أو نصوص بلا مفتاح. المتساويان فيها لا يُفرَّق بينهما.
            let ints: Option<Vec<i64>> = items
                .iter()
                .map(|v| match v {
                    Value::Int(n) => Some(*n),
                    _ => None,
                })
                .collect();
            if let Some(mut all) = ints {
                all.sort_unstable();
                if down {
                    all.reverse();
                }
                return Ok(all.into_iter().map(Value::Int).collect());
            }
        }
        let mut pairs: Vec<Pair> = Vec::with_capacity(items.len());
        let each = self.heap.each();
        for v in items {
            each.ready();
            let k = match &key {
                Some((f, at)) => self.call_user(f, v, *at)?,
                None => v,
            };
            each.keep(k);
            pairs.push((k, v));
        }
        if down {
            pairs.reverse();
        }
        let numbers = pairs
            .iter()
            .all(|(k, _)| k.is_number() && !matches!(k, Value::Float(f) if f.is_nan()));
        if numbers {
            pairs.sort_by(|a, b| compare_numbers(&a.0, &b.0).unwrap_or(Ordering::Equal));
        } else if pairs.iter().all(|(k, _)| matches!(k, Value::Str(_))) {
            pairs.sort_by(|a, b| a.0.as_str().as_deref().cmp(&b.0.as_str().as_deref()));
        } else {
            pairs = self.merge_sort(pairs, &each, a.span)?;
        }
        if down {
            pairs.reverse();
        }
        Ok(pairs.into_iter().map(|(_, v)| v).collect())
    }

    fn merge_sort(&mut self, mut left: Vec<Pair>, each: &Each, span: Span) -> Eval<Vec<Pair>> {
        if left.len() < 2 {
            return Ok(left);
        }
        let right = left.split_off(left.len() / 2);
        let left = self.merge_sort(left, each, span)?;
        let right = self.merge_sort(right, each, span)?;
        let mut out = Vec::with_capacity(left.len() + right.len());
        let (mut l, mut r) = (left.into_iter().peekable(), right.into_iter().peekable());
        while let (Some(a), Some(b)) = (l.peek(), r.peek()) {
            let (a, b) = (a.0, b.0);
            each.ready(); // المفاتيح كلها مسجلة
            let next = if self.compare(CmpOp::Lt, &b, &a, span, span)? {
                r.next()
            } else {
                l.next()
            };
            out.extend(next);
        }
        out.extend(l);
        out.extend(r);
        Ok(out)
    }
}
