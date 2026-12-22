//! المرور على العناصر: مكان واحد يعرف كيف نمر على كل نوع.

use crate::ops::error;
use crate::text::DadStr;
use crate::value::{Args, DictObj, ListObj, Range, SetObj, Value};
use crate::{Eval, Interp};
use dad_diagnostics::ErrorCode;
use dad_span::Span;
use std::cell::RefCell;
use std::rc::Rc;

pub enum Iter {
    Range(Range, u64),
    Str(Rc<DadStr>, usize),
    Tuple(Rc<Vec<Value>>, usize),
    List(Rc<ListObj>, usize, bool),
    Dict(Rc<DictObj>, usize, bool),
    Set(Rc<SetObj>, usize, bool),
    /// قيم جاهزة.
    Values(std::vec::IntoIter<Value>),
    /// مكرر يستعمله أكثر من مكان، ويتذكر أين وصل.
    Shared(Rc<RefCell<Iter>>),
    /// كائن يعرّف «التالي».
    User(Value),
}

impl Drop for Iter {
    fn drop(&mut self) {
        let locks = match self {
            Iter::List(l, _, true) => &l.locks,
            Iter::Dict(d, _, true) => &d.locks,
            Iter::Set(s, _, true) => &s.locks,
            _ => return,
        };
        locks.set(locks.get().saturating_sub(1));
    }
}

impl Interp {
    /// `lock` يمنع تغيير عدد العناصر أثناء المرور، ويُفتح عند انتهائه.
    pub fn iterate(&mut self, over: &Value, span: Span, lock: bool) -> Eval<Iter> {
        if let Value::Instance(i) = over {
            let user = i.class.find_owner(self.syms.iter).filter(|(_, user)| *user);
            if let Some((f, _)) = user {
                let made = self.call_method(over, &f, span, [])?;
                return match &made {
                    Value::Instance(m) if m.class.find(self.syms.next).is_some() => {
                        Ok(Iter::User(made))
                    }
                    // كائن يرجع نفسه بلا «التالي» سيدور بلا نهاية.
                    Value::Instance(m) if m.class.find(self.syms.iter).is_some() => Err(error(
                        ErrorCode::NOT_ITERABLE,
                        "الدالة «مكرر» أرجعت كائناً ليس فيه «التالي»",
                    )
                    .label(span, "لا يمكن المرور على هذا الكائن")
                    .help("أرجع منها قائمة، أو كائناً يعرّف: دالة التالي(ذات)")
                    .into()),
                    _ => self.iterate(&made, span, lock),
                };
            }
            if i.class.find(self.syms.next).is_some() {
                return Ok(Iter::User(over.clone()));
            }
        }
        let count = |locks: &std::cell::Cell<u32>| {
            if lock {
                locks.set(locks.get() + 1);
            }
        };
        Ok(match over.base() {
            Value::Range(r) => Iter::Range(**r, 0),
            Value::Str(s) => Iter::Str(s.clone(), 0),
            Value::Tuple(t) => Iter::Tuple(t.clone(), 0),
            Value::List(l) => {
                count(&l.locks);
                Iter::List(l.clone(), 0, lock)
            }
            Value::Dict(d) => {
                count(&d.locks);
                Iter::Dict(d.clone(), 0, lock)
            }
            Value::Set(s) => {
                count(&s.locks);
                Iter::Set(s.clone(), 0, lock)
            }
            Value::Iter(i) => Iter::Shared(i.clone()),
            v => {
                let mut d = error(
                    ErrorCode::NOT_ITERABLE,
                    format!("لا يمكن المرور على {}", v.described()),
                )
                .label(span, "المطلوب هنا شيء فيه عناصر");
                if v.is_number() {
                    d = d.help(format!(
                        "لتكرار الحلقة عدداً من المرات: في مدى({})",
                        self.sm.text(span)
                    ));
                }
                if let Value::Instance(_) = v {
                    d = d.help("ليصبح المرور على كائنك ممكناً، عرّف في صنفه: دالة مكرر(ذات)");
                }
                return Err(d
                    .help("يمكن المرور على القوائم والصفوف والقواميس والمجموعات والنصوص والمدى")
                    .into());
            }
        })
    }

    pub fn advance(&mut self, it: &mut Iter, span: Span) -> Eval<Option<Value>> {
        Ok(match it {
            Iter::Range(r, i) => {
                if *i >= r.len() {
                    return Ok(None);
                }
                *i += 1;
                Some(Value::Int(r.nth(*i - 1)))
            }
            Iter::Str(s, at) => s.char_at_byte(*at).map(|c| {
                *at += c.len_utf8();
                Value::text(c.to_string())
            }),
            Iter::Tuple(t, i) => {
                *i += 1;
                t.get(*i - 1).cloned()
            }
            Iter::List(l, i, _) => {
                *i += 1;
                l.data.borrow().get(*i - 1).cloned()
            }
            Iter::Dict(d, i, _) => {
                *i += 1;
                d.data
                    .borrow()
                    .get_index(*i - 1)
                    .map(|(k, _)| k.value.clone())
            }
            Iter::Set(s, i, _) => {
                *i += 1;
                s.data.borrow().get_index(*i - 1).map(|k| k.value.clone())
            }
            Iter::Values(v) => v.next(),
            Iter::Shared(i) => {
                let i = i.clone();
                let Ok(mut inner) = i.try_borrow_mut() else {
                    return Err(error(ErrorCode::CHANGED_IN_LOOP, "المكرر مستعمل داخل نفسه")
                        .label(span, "طلبنا العنصر التالي أثناء حسابه")
                        .help("أنشئ مكرراً جديداً لكل مرور")
                        .into());
                };
                return self.advance(&mut inner, span);
            }
            Iter::User(v) => {
                let v = v.clone();
                let Some(f) = self.class_of(&v).find(self.syms.next) else {
                    return Ok(None);
                };
                return match self.call_method(&v, &f, span, []) {
                    Ok(v) => Ok(Some(v)),
                    Err(r) if self.raise_is(&r, "توقف_التكرار") => Ok(None),
                    Err(r) => Err(r),
                };
            }
        })
    }

    /// كل العناصر دفعة واحدة، نسخة مستقلة عن الأصل.
    pub fn collect(&mut self, over: &Value, span: Span) -> Eval<Vec<Value>> {
        match over.base() {
            Value::Range(r) if r.len() > crate::ops::MAX_ITEMS as u64 => {
                return Err(crate::ops::too_many(span))
            }
            _ => {}
        }
        let mut it = self.iterate(over, span, false)?;
        match &it {
            Iter::List(l, ..) => return Ok(l.data.borrow().clone()),
            Iter::Tuple(t, _) => return Ok((**t).clone()),
            _ => {}
        }
        let mut out = vec![];
        while let Some(v) = self.advance(&mut it, span)? {
            out.push(v);
            if out.len() % 1024 == 0 {
                self.tick(span)?;
                if out.len() > crate::ops::MAX_ITEMS {
                    return Err(crate::ops::too_many(span));
                }
            }
        }
        Ok(out)
    }

    /// يستدعي دالة وجدناها في صنف الكائن.
    pub fn call_method<const N: usize>(
        &mut self,
        this: &Value,
        func: &Value,
        span: Span,
        values: [Value; N],
    ) -> Eval<Value> {
        self.call_with(func, Some(this.clone()), Args::inner(span, values))
    }
}
