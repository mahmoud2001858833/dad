//! المرور على العناصر: مكان واحد يعرف كيف نمر على كل نوع.

use crate::heap::{Gc, Heap, Marker, Pool, Trace};
use crate::ops::error;
use crate::value::{Args, DictObj, ListObj, Range, SetObj, Str, Tuple, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span};
use std::cell::{Cell, RefCell};

pub enum Iter {
    Range(Range, u64),
    Str(Gc<Str>, usize),
    Tuple(Gc<Tuple>, usize),
    List(Gc<ListObj>, usize, bool),
    Dict(Gc<DictObj>, usize, bool),
    Set(Gc<SetObj>, usize, bool),
    /// مكرر يستعمله أكثر من مكان، ويتذكر أين وصل.
    Shared(Gc<IterObj>),
    /// كائن يعرّف «التالي».
    User(Value),
}

impl Iter {
    /// انتهى المرور، فيجوز تغيير عدد العناصر من جديد. التكرار لا يضر.
    pub fn release(&mut self) {
        let (locks, locked) = match self {
            Iter::List(l, _, locked) => (&l.locks, locked),
            Iter::Dict(d, _, locked) => (&d.locks, locked),
            Iter::Set(s, _, locked) => (&s.locks, locked),
            _ => return,
        };
        if std::mem::take(locked) {
            locks.set(locks.get().saturating_sub(1));
        }
    }
}

/// مكرر في الكومة.
pub struct IterObj {
    pub iter: RefCell<Iter>,
    /// نستدعي الآن «التالي» التي كتبها المستخدم.
    busy: Cell<bool>,
}

impl IterObj {
    pub fn new(it: Iter) -> Gc<IterObj> {
        Gc::new(IterObj {
            iter: RefCell::new(it),
            busy: Cell::new(false),
        })
    }
}

impl Trace for IterObj {
    fn pool(h: &Heap) -> &Pool<Self> {
        &h.iters
    }
    fn trace(&self, m: &mut Marker) {
        let IterObj { iter, busy: _ } = self;
        match &*iter.borrow() {
            Iter::Range(..) => {}
            Iter::Str(g, _) => m.mark(*g),
            Iter::Tuple(g, _) => m.mark(*g),
            Iter::List(g, ..) => m.mark(*g),
            Iter::Dict(g, ..) => m.mark(*g),
            Iter::Set(g, ..) => m.mark(*g),
            Iter::Shared(g) => m.mark(*g),
            Iter::User(v) => v.mark(m),
        }
    }
    fn fill(&self, new: Self) {
        self.iter.replace(new.iter.into_inner());
        self.busy.set(false);
    }
    fn clear(&self) {}
}

impl Runtime {
    /// `lock` يمنع تغيير عدد العناصر أثناء المرور، ويُفتح عند انتهائه.
    pub fn iterate(&mut self, over: &Value, span: Span, lock: bool) -> Eval<Iter> {
        if let Value::Instance(i) = over {
            let user = i
                .class()
                .find_owner(self.syms.iter)
                .filter(|(_, user)| *user);
            if let Some((f, _)) = user {
                let made = self.call_method(over, &f, span, [])?;
                return match &made {
                    Value::Instance(m) if m.class().find(self.syms.next).is_some() => {
                        Ok(Iter::User(made))
                    }
                    // كائن يرجع نفسه بلا «التالي» سيدور بلا نهاية.
                    Value::Instance(m) if m.class().find(self.syms.iter).is_some() => Err(error(
                        ErrorCode::NOT_ITERABLE,
                        "الدالة «مكرر» أرجعت كائناً ليس فيه «التالي»",
                    )
                    .label(span, "لا يمكن المرور على هذا الكائن")
                    .help("أرجع منها قائمة، أو كائناً يعرّف: دالة التالي(ذات)")
                    .into()),
                    _ => self.iterate(&made, span, lock),
                };
            }
            if i.class().find(self.syms.next).is_some() {
                return Ok(Iter::User(*over));
            }
        }
        let count = |locks: &std::cell::Cell<u32>| {
            if lock {
                locks.set(locks.get() + 1);
            }
        };
        Ok(match over.base() {
            Value::Range(r) => Iter::Range(r.get(), 0),
            Value::Str(s) => Iter::Str(s, 0),
            Value::Tuple(t) => Iter::Tuple(t, 0),
            Value::List(l) => {
                count(&l.locks);
                Iter::List(l, 0, lock)
            }
            Value::Dict(d) => {
                count(&d.locks);
                Iter::Dict(d, 0, lock)
            }
            Value::Set(s) => {
                count(&s.locks);
                Iter::Set(s, 0, lock)
            }
            Value::Iter(i) => Iter::Shared(i),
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
            Iter::Str(s, at) => s.get().char_at_byte(*at).map(|c| {
                *at += c.len_utf8();
                Value::text(c.to_string())
            }),
            Iter::Tuple(t, i) => {
                *i += 1;
                t.get().get(*i - 1).copied()
            }
            Iter::List(l, i, _) => {
                *i += 1;
                l.data.borrow().get(*i - 1).cloned()
            }
            Iter::Dict(d, i, _) => {
                *i += 1;
                d.data.borrow().get_index(*i - 1).map(|(k, _)| k.value)
            }
            Iter::Set(s, i, _) => {
                *i += 1;
                s.data.borrow().get_index(*i - 1).map(|k| k.value)
            }
            Iter::Shared(i) => return self.advance_shared(*i, span),
            Iter::User(v) => return self.advance_user(*v, span),
        })
    }

    /// العنصر التالي من مكرر في الكومة. لا نستعيره أثناء استدعاء المستخدم، فقد يحدث جمع عندها.
    pub fn advance_shared(&mut self, i: Gc<IterObj>, span: Span) -> Eval<Option<Value>> {
        if i.busy.get() {
            return Err(error(ErrorCode::CHANGED_IN_LOOP, "المكرر مستعمل داخل نفسه")
                .label(span, "طلبنا العنصر التالي أثناء حسابه")
                .help("أنشئ مكرراً جديداً لكل مرور")
                .into());
        }
        let other = match &*i.iter.borrow() {
            Iter::User(v) => Some(Ok(*v)),
            Iter::Shared(inner) => Some(Err(*inner)),
            _ => None,
        };
        let Some(other) = other else {
            return self.advance(&mut i.iter.borrow_mut(), span);
        };
        i.busy.set(true);
        let next = match other {
            Ok(v) => self.advance_user(v, span),
            Err(inner) => self.advance_shared(inner, span),
        };
        i.busy.set(false);
        next
    }

    fn advance_user(&mut self, v: Value, span: Span) -> Eval<Option<Value>> {
        let trusted = self.heap.trusted();
        let Some(f) = self.class_of(&v).find(self.syms.next) else {
            return Ok(None);
        };
        self.heap.trust(trusted);
        match self.call_method(&v, &f, span, []) {
            Ok(v) => Ok(Some(v)),
            Err(r) if self.raise_is(&r, "توقف_التكرار") => Ok(None),
            Err(r) => Err(r),
        }
    }

    /// كل العناصر دفعة واحدة، نسخة مستقلة عن الأصل.
    pub fn collect(&mut self, over: &Value, span: Span) -> Eval<Vec<Value>> {
        match over.base() {
            Value::Range(r) if r.get().len() > crate::ops::MAX_ITEMS as u64 => {
                return Err(crate::ops::too_many(span))
            }
            _ => {}
        }
        let mut it = self.iterate(over, span, false)?;
        match &it {
            Iter::List(l, ..) => return Ok(l.data.borrow().clone()),
            Iter::Tuple(t, _) => return Ok(t.get().clone()),
            _ => {}
        }
        let mut out = vec![];
        let each = self.heap.each();
        if let Iter::User(v) = &it {
            each.keep(*v);
        }
        loop {
            each.ready();
            let Some(v) = self.advance(&mut it, span)? else {
                break;
            };
            each.keep(v);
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

    /// يوزع عناصر القيمة على `wants` أسماء. `names` مكان الأسماء كلها.
    pub fn spread(&mut self, v: &Value, wants: usize, names: Span, from: Span) -> Eval<Vec<Value>> {
        let base = v.base();
        if v.is_number() || matches!(base, Value::Null | Value::Bool(_)) {
            return Err(error(
                ErrorCode::UNPACK_COUNT,
                format!(
                    "لا يمكن توزيع {} على {} أسماء",
                    v.described(),
                    eastern(wants)
                ),
            )
            .label(from, "قيمة واحدة، لا عناصر فيها")
            .secondary(names, format!("هنا {} أسماء", eastern(wants)))
            .help("التوزيع يحتاج صفاً أو قائمة، مثل: أ، ب = ١، ٢")
            .into());
        }
        let items = self.collect(v, from)?;
        if items.len() == wants {
            return Ok(items);
        }
        let (more, fix) = if items.len() > wants {
            ("أكثر من", "أضف أسماء للعناصر الباقية، أو خذ جزءاً منها")
        } else {
            ("أقل من", "احذف الأسماء الزائدة، أو أضف القيم الناقصة")
        };
        Err(error(
            ErrorCode::UNPACK_COUNT,
            format!(
                "عدد العناصر {more} عدد الأسماء: {} مقابل {}",
                eastern(items.len()),
                eastern(wants)
            ),
        )
        .label(from, format!("عدد العناصر هنا {}", eastern(items.len())))
        .secondary(names, format!("عدد الأسماء هنا {}", eastern(wants)))
        .help(fix)
        .into())
    }

    /// يستدعي دالة وجدناها في صنف الكائن.
    pub fn call_method<const N: usize>(
        &mut self,
        this: &Value,
        func: &Value,
        span: Span,
        values: [Value; N],
    ) -> Eval<Value> {
        self.call_with(func, Some(*this), Args::inner(span, &values))
    }
}
