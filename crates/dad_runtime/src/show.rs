//! تحويل القيم إلى نص: نص() لما يراه القارئ، وتمثيل() لما يُكتب في الشيفرة.

use crate::foreign::is_foreign;
use crate::ops::error;
use crate::text::quoted;
use crate::value::{Gc, Instance, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::Span;

impl Runtime {
    pub fn show(&mut self, v: &Value, span: Span) -> Eval<String> {
        match v {
            Value::Str(s) => Ok(s.as_str().to_owned()),
            Value::Instance(i) => {
                if let Some(f) = i.class().find(self.syms.text) {
                    return self.text_from(v, &f, "نص", span);
                }
                if i.is_error() {
                    let message = i.fields.borrow().get(self.syms.message).copied();
                    return match message {
                        // رسالة تشير إلى الخطأ نفسه ستدور بلا نهاية.
                        Some(Value::Instance(m)) if m.same(*i) => Ok(String::new()),
                        Some(m) => self.deeper(span, |s| s.show(&m, span)),
                        None => Ok(String::new()),
                    };
                }
                self.repr(v, span)
            }
            Value::Handle(_) if is_foreign(v) => self.foreign_text("str", v, span),
            _ => self.repr(v, span),
        }
    }

    pub fn repr(&mut self, v: &Value, span: Span) -> Eval<String> {
        if is_foreign(v) {
            return self.foreign_text("repr", v, span);
        }
        if let Some(s) = v.simple(self.western) {
            return Ok(s);
        }
        match v {
            Value::Str(s) => Ok(quoted(&s.as_str())),
            Value::Module(id) => Ok(format!("<وحدة {}>", self.modules[id.0 as usize].name)),
            Value::Bound(b) => self.repr(&b.get().func, span),
            Value::Instance(i) => self.instance(v, i, span),
            Value::List(l) => self.guarded(l.address(), "[...]", span, |s| {
                let items = l.data.borrow().clone();
                Ok(format!("[{}]", s.joined(&items, span)?))
            }),
            Value::Tuple(t) => self.guarded(t.address(), "(...)", span, |s| {
                let t = t.get();
                let one = if t.len() == 1 { "،" } else { "" };
                Ok(format!("({}{one})", s.joined(&t, span)?))
            }),
            Value::Dict(d) => self.guarded(d.address(), "{...}", span, |s| {
                let pairs: Vec<_> = d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
                let mut out = vec![];
                for (k, v) in pairs {
                    out.push(format!("{}: {}", s.repr(&k, span)?, s.repr(&v, span)?));
                }
                Ok(format!("{{{}}}", out.join("، ")))
            }),
            Value::Set(x) => self.guarded(x.address(), "مجموعة(...)", span, |s| {
                let items: Vec<_> = x.data.borrow().iter().map(|k| k.value).collect();
                Ok(format!("مجموعة([{}])", s.joined(&items, span)?))
            }),
            _ => Ok(String::new()),
        }
    }

    /// ناتج جملة في الطرفية التفاعلية. «عدم» لا تُطبع.
    pub fn print_result(&mut self, v: &Value, span: Span) -> Eval<()> {
        if let Value::Null = v {
            return Ok(());
        }
        let text = self.repr(v, span)?;
        self.write(&(text + "\n"), span)
    }

    fn joined(&mut self, items: &[Value], span: Span) -> Eval<String> {
        let mut out = String::new();
        for (i, v) in items.iter().enumerate() {
            if i > 0 {
                out.push_str("، ");
            }
            out.push_str(&self.repr(v, span)?);
        }
        Ok(out)
    }

    fn instance(&mut self, v: &Value, i: &Gc<Instance>, span: Span) -> Eval<String> {
        for (name, shown) in [(self.syms.repr, "تمثيل"), (self.syms.text, "نص")] {
            if let Some(f) = i.class().find(name) {
                return self.text_from(v, &f, shown, span);
            }
        }
        if let Some(inner) = i.inner() {
            return self.repr(&inner, span);
        }
        if i.is_error() {
            let message = i.fields.borrow().get(self.syms.message).copied();
            let message = match message {
                Some(m) => self.guarded(i.address(), "...", span, |s| s.repr(&m, span)),
                None => Ok(String::new()),
            }?;
            return Ok(format!("{}({message})", i.class().info().name));
        }
        Ok(format!("<كائن {}>", i.class().info().name))
    }

    /// نص من دالة كتبها المستخدم، ويجب أن ترجع نصاً.
    fn text_from(&mut self, v: &Value, f: &Value, name: &str, span: Span) -> Eval<String> {
        let made = self.deeper(span, |s| s.call_method(v, f, span, []))?;
        match made.as_str() {
            Some(s) => Ok(s.to_owned()),
            None => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("الدالة «{name}» يجب أن ترجع نصاً"),
            )
            .label(span, format!("الناتج هنا: {}", made.described()))
            .help(match made {
                Value::Null => "لعلك نسيت «أرجع»".to_owned(),
                _ => "حوّل النتيجة: أرجع نص(...)".to_owned(),
            })
            .into()),
        }
    }

    /// يمنع الدوران بلا نهاية في قائمة تحتوي نفسها.
    fn guarded(
        &mut self,
        id: usize,
        again: &str,
        span: Span,
        f: impl FnOnce(&mut Self) -> Eval<String>,
    ) -> Eval<String> {
        if self.showing.contains(&id) {
            return Ok(again.to_owned());
        }
        self.showing.push(id);
        let r = self.deeper(span, f);
        self.showing.pop();
        r
    }
}
