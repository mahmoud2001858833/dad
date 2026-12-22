//! فحوص «طابق» التي تحتاج أكثر من مقارنة.

use crate::ops::error;
use crate::value::{Class, Gc, Layout, Shared, Value};
use crate::{bind, Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span, Symbol};

/// هل القيمة قائمة أو صف بهذا الطول؟ `open` في النمط نجمة، فيكفي أن تكون بهذا الطول أو أطول.
pub fn has_len(v: &Value, len: usize, open: bool) -> bool {
    let n = match v.base() {
        Value::List(l) => l.data.borrow().len(),
        Value::Tuple(t) => t.get().len(),
        _ => return false,
    };
    n == len || open && n > len
}

/// العناصر موزعة على `parts` نمطاً. الذي عليه نجمة رقمه `star` ويأخذ الباقي قائمة.
pub fn split(v: &Value, parts: usize, star: Option<usize>) -> Vec<Value> {
    let mut all = match v.base() {
        Value::List(l) => l.data.borrow().clone(),
        Value::Tuple(t) => t.get().clone(),
        _ => vec![],
    };
    if let Some(at) = star {
        let rest = (all.len() + 1).saturating_sub(parts);
        let rest = all.splice(at..at + rest, [Value::Null]).collect();
        all[at] = Value::list(rest);
    }
    all.resize(parts, Value::Unset);
    all
}

impl Runtime {
    /// قيمة المفتاح في القاموس، أو فراغ.
    pub fn match_key(&mut self, v: &Value, key: &Value, at: Span) -> Eval<Value> {
        let Value::Dict(d) = v.base() else {
            return Ok(Value::Unset);
        };
        let key = self.key(key, at)?;
        let key = self.known_key(&d, key, at)?;
        let found = d.data.borrow().get(&key).copied();
        Ok(found.unwrap_or(Value::Unset))
    }

    /// قاموس بما بقي بعد مفاتيح النمط.
    pub fn match_rest(&mut self, v: &Value, keys: &[Value], at: Span) -> Eval<Value> {
        let Value::Dict(d) = v.base() else {
            return Ok(Value::Unset);
        };
        let mut rest = d.data.borrow().clone();
        for k in keys {
            let key = self.key(k, at)?;
            let key = self.known_key(&d, key, at)?;
            rest.shift_remove(&key);
        }
        Ok(Value::Dict(Shared::new(rest)))
    }

    pub fn match_class(&mut self, v: &Value, class: &Value, at: Span) -> Eval<bool> {
        match self.class_value(class) {
            Value::Class(c) => Ok(self.class_of(v).is_a(c)),
            c => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("النمط يحتاج صنفاً قبل القوس، لا {}", c.described()),
            )
            .label(at, "ليس صنفاً")
            .help("مثل: حالة نقطة(س = ٠) أو: حالة نص()")
            .into()),
        }
    }

    pub fn match_attr(&mut self, v: &Value, name: Symbol, at: Span) -> Eval<Value> {
        let found = self.find_attr(v, name, at)?;
        Ok(found.map_or(Value::Unset, bind))
    }

    /// النمط الموضعي رقم `i`: خاصية باسم معامل «بناء» المقابل، أو القيمة نفسها في الأنواع المدمجة.
    pub fn match_position(
        &mut self,
        v: &Value,
        class: &Value,
        i: usize,
        at: (Span, Span),
    ) -> Eval<Value> {
        let Value::Class(c) = self.class_value(class) else {
            return Ok(Value::Unset);
        };
        let name = match c.find(self.syms.init) {
            Some(Value::Function(f)) => f.get().info.params.get(i + 1).map(|p| p.name),
            Some(_) if c.info().layout == Layout::Error && i == 0 => Some(self.syms.message),
            _ if i == 0 && c.info().builtin && c.info().layout != Layout::Error => return Ok(*v),
            _ => None,
        };
        let Some(name) = name else {
            return Err(self.no_position(c, i, at));
        };
        self.match_attr(v, name, at.0)
    }

    fn no_position(&self, c: Gc<Class>, i: usize, at: (Span, Span)) -> Box<crate::Raise> {
        let name = c.info().name.clone();
        error(
            ErrorCode::TYPE_MISMATCH,
            format!("الصنف «{name}» ليس له قيمة موضعية رقم {}", eastern(i + 1)),
        )
        .label(at.0, "نمط زائد")
        .secondary(at.1, "القيم الموضعية بترتيب معاملات «بناء»")
        .help(format!("استخدم اسم الخاصية: حالة {name}(الاسم = ...)"))
        .into()
    }
}
