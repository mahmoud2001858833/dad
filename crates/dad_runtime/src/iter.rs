//! المرور على العناصر: مكان واحد يعرف كيف نمر على كل نوع.

use crate::foreign::is_foreign;
use crate::generator::{generator, GenObj, Resume, Step};
use crate::heap::{Each, Gc, Heap, Marker, Pool, Trace};
use crate::ops::{error, from_big};
use crate::value::{Args, Blob, DictObj, ListObj, Range, SetObj, Str, Tuple, Value};
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::{eastern, Span};
use num_bigint::BigInt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub enum Iter {
    Range(Range, u64),
    Str(Gc<Str>, usize),
    Bytes(Gc<Blob>, usize),
    Tuple(Gc<Tuple>, usize),
    List(Gc<ListObj>, usize, bool),
    Dict(Gc<DictObj>, usize, bool),
    Set(Gc<SetObj>, usize, bool),
    /// مكرر يستعمله أكثر من مكان، ويتذكر أين وصل.
    Shared(Gc<IterObj>),
    /// كائن يعرّف «التالي»، أو مكرر من لغة أخرى.
    User(Value),
    Generator(Gc<GenObj>),
    /// الدالة، ومصدر ما نعطيها.
    Map(Value, Gc<IterObj>),
    /// الدالة ومكانها، والمصدر.
    Filter(Value, Span, Gc<IterObj>),
    Zip(Rc<[Gc<IterObj>]>),
    /// المصدر، ورقم العنصر التالي.
    Numbered(Gc<IterObj>, i128),
}

impl Iter {
    /// انتهى المرور، فيجوز تغيير عدد العناصر من جديد. التكرار لا يضر.
    ///
    /// يرجع: هل كان ممنوعاً؟
    pub fn release(&mut self) -> bool {
        let Some((locks, locked)) = self.lock() else {
            return false;
        };
        let was = std::mem::take(locked);
        if was {
            locks.set(locks.get().saturating_sub(1));
        }
        was
    }

    /// عكس [`Iter::release`].
    pub fn hold(&mut self) {
        if let Some((locks, locked)) = self.lock() {
            if !std::mem::replace(locked, true) {
                locks.set(locks.get() + 1);
            }
        }
    }

    fn lock(&mut self) -> Option<(&Cell<u32>, &mut bool)> {
        match self {
            Iter::List(l, _, locked) => Some((&l.object().locks, locked)),
            Iter::Dict(d, _, locked) => Some((&d.object().locks, locked)),
            Iter::Set(s, _, locked) => Some((&s.object().locks, locked)),
            _ => None,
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
            Iter::Bytes(g, _) => m.mark(*g),
            Iter::Tuple(g, _) => m.mark(*g),
            Iter::List(g, ..) => m.mark(*g),
            Iter::Dict(g, ..) => m.mark(*g),
            Iter::Set(g, ..) => m.mark(*g),
            Iter::Shared(g) => m.mark(*g),
            Iter::User(v) => v.mark(m),
            Iter::Generator(g) => m.mark(*g),
            Iter::Map(f, source) | Iter::Filter(f, _, source) => {
                f.mark(m);
                m.mark(*source);
            }
            Iter::Zip(all) => all.iter().for_each(|i| m.mark(*i)),
            Iter::Numbered(source, _) => m.mark(*source),
        }
    }
    fn fill(&self, new: Self) {
        self.iter.replace(new.iter.into_inner());
        self.busy.set(false);
    }
    fn clear(&self) {}
}

/// ما نحتاجه من المكرر لحساب عنصره التالي. ننسخه حتى لا يبقى مستعاراً أثناء عمل المستخدم.
enum Parts {
    /// لا يشغّل أي شيفرة.
    Plain,
    User(Value),
    Shared(Gc<IterObj>),
    Generator(Gc<GenObj>),
    Map(Value, Gc<IterObj>),
    Filter(Value, Span, Gc<IterObj>),
    Zip(Rc<[Gc<IterObj>]>),
    Numbered(Gc<IterObj>, i128),
}

impl Iter {
    fn parts(&self) -> Parts {
        match self {
            Iter::User(v) => Parts::User(*v),
            Iter::Shared(i) => Parts::Shared(*i),
            Iter::Generator(g) => Parts::Generator(*g),
            Iter::Map(f, i) => Parts::Map(*f, *i),
            Iter::Filter(f, at, i) => Parts::Filter(*f, *at, *i),
            Iter::Zip(all) => Parts::Zip(all.clone()),
            Iter::Numbered(i, n) => Parts::Numbered(*i, *n),
            Iter::Range(..)
            | Iter::Str(..)
            | Iter::Tuple(..)
            | Iter::List(..)
            | Iter::Dict(..)
            | Iter::Set(..)
            | Iter::Bytes(..) => Parts::Plain,
        }
    }
}

/// مرور على عناصر كثيرة دون جمعها في الذاكرة.
pub struct Walk {
    it: Iter,
    pub each: Each,
    own: Option<Value>,
    count: u32,
}

impl Walk {
    pub fn next(&mut self, rt: &mut Runtime, span: Span) -> Eval<Option<Value>> {
        self.count = self.count.wrapping_add(1);
        if self.count.is_multiple_of(1024) {
            rt.steps(span, 1024)?;
        }
        self.each.ready();
        let next = rt.advance(&mut self.it, span);
        rt.heap.trust(false);
        next
    }

    /// كل ما نحمله إلى الدورة التالية، وما قبله يُنسى.
    pub fn carry(&self, all: &[Value]) {
        self.each.forget();
        self.own.iter().chain(all).for_each(|v| self.each.keep(*v));
    }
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
        if is_foreign(over) {
            return self.ask("iter", &[*over], span).map(Iter::User);
        }
        let count = |locks: &std::cell::Cell<u32>| {
            if lock {
                locks.set(locks.get() + 1);
            }
        };
        Ok(match over.base() {
            Value::Range(r) => Iter::Range(r.get(), 0),
            Value::Str(s) => Iter::Str(s, 0),
            Value::Bytes(b) => Iter::Bytes(b, 0),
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
            Value::Iter(i) => {
                if generator(over).is_some_and(|g| g.is_async()) {
                    return Err(error(
                        ErrorCode::NOT_ITERABLE,
                        "لا يمكن المرور على عملية غير متزامنة",
                    )
                    .label(span, "ناتجها لم يصل بعد")
                    .help(format!("انتظرها أولاً: انتظر {}", self.sm.text(span)))
                    .into());
                }
                Iter::Shared(i)
            }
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
                Value::text(&*c.encode_utf8(&mut [0; 4]))
            }),
            Iter::Bytes(b, i) => {
                *i += 1;
                b.get().get(*i - 1).map(|b| Value::Int((*b).into()))
            }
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
            it => return self.advance_calling(it.parts(), span),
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
        let parts = i.iter.borrow().parts();
        if let Parts::Plain = parts {
            return self.advance(&mut i.iter.borrow_mut(), span);
        }
        if self.stack_low() {
            return Err(self.too_nested(span));
        }
        i.busy.set(true);
        let next = self.advance_calling(parts, span);
        i.busy.set(false);
        if let (Iter::Numbered(_, n), Ok(Some(_))) = (&mut *i.iter.borrow_mut(), &next) {
            *n += 1;
        }
        next
    }

    /// المكررات التي قد تشغّل شيفرة المستخدم.
    fn advance_calling(&mut self, parts: Parts, span: Span) -> Eval<Option<Value>> {
        let trusted = self.heap.trusted();
        // المصدر نصل إليه من المكرر، وهو محمي إن كان كل ما عند المستدعي محمياً.
        self.heap.trust(trusted);
        let next = match parts {
            Parts::Plain => Ok(None),
            Parts::User(v) => self.advance_user(v, span),
            Parts::Shared(i) => self.advance_shared(i, span),
            Parts::Generator(g) => match self.resume(g, Resume::Send(Value::Null), span)? {
                Step::Yield(v) => Ok(Some(v)),
                Step::Done(_) => Ok(None),
            },
            Parts::Map(f, source) => match self.advance_shared(source, span)? {
                Some(v) => {
                    self.heap.trust(trusted);
                    self.call_user(&f, v, span).map(Some)
                }
                None => Ok(None),
            },
            Parts::Filter(f, at, source) => loop {
                let Some(v) = self.advance_shared(source, span)? else {
                    break Ok(None);
                };
                self.step(span)?;
                // العنصر نحمله أثناء السؤال عنه، فلا نتعهد بشيء.
                self.heap.trust(false);
                let keep = self.call_user(&f, v, span)?;
                if self.answer(&keep, "الدالة المعطاة لمصفّاة", at)? {
                    break Ok(Some(v));
                }
            },
            Parts::Zip(all) => {
                let mut row = Vec::with_capacity(all.len());
                for i in all.iter() {
                    let Some(v) = self.advance_shared(*i, span)? else {
                        return Ok(None);
                    };
                    self.heap.trust(false);
                    row.push(v);
                }
                Ok(Some(Value::tuple(row)))
            }
            Parts::Numbered(source, n) => Ok(self
                .advance_shared(source, span)?
                .map(|v| Value::tuple(vec![from_big(BigInt::from(n)), v]))),
        };
        self.heap.trust(false);
        next
    }

    fn advance_user(&mut self, v: Value, span: Span) -> Eval<Option<Value>> {
        if is_foreign(&v) {
            return self.foreign_next(&v, span);
        }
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
        if is_foreign(over) {
            // كلها في رسالة واحدة.
            if let Value::List(l) = self.ask("list", &[*over], span)? {
                return Ok(l.data.borrow().clone());
            }
        }
        let it = self.iterate(over, span, false)?;
        match &it {
            Iter::List(l, ..) => return Ok(l.data.borrow().clone()),
            Iter::Tuple(t, _) => return Ok(t.get().clone()),
            _ => {}
        }
        let mut out = vec![];
        let mut walk = self.walk(it);
        while let Some(v) = walk.next(self, span)? {
            walk.each.keep(v);
            out.push(v);
            if out.len() > crate::ops::MAX_ITEMS {
                return Err(crate::ops::too_many(span));
            }
        }
        Ok(out)
    }

    /// حلقة على المكرر في دالة مدمجة.
    pub fn walk(&self, it: Iter) -> Walk {
        let each = self.heap.each();
        let own = match &it {
            Iter::User(v) => Some(*v),
            Iter::Shared(i) => Some(Value::Iter(*i)),
            _ => None,
        };
        own.iter().for_each(|v| each.keep(*v));
        Walk {
            it,
            each,
            own,
            count: 0,
        }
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
        let mut d = error(
            ErrorCode::UNPACK_COUNT,
            format!(
                "عدد العناصر {more} عدد الأسماء: {} مقابل {}",
                eastern(items.len()),
                eastern(wants)
            ),
        )
        .label(from, format!("عدد العناصر هنا {}", eastern(items.len())))
        .secondary(names, format!("عدد الأسماء هنا {}", eastern(wants)));
        // «لكل ك، ق في قاموس» تعطي المفاتيح، والمفتاح نص توزّع حروفه.
        if let Value::Str(_) = v {
            d = d.help("هذا نص، وعناصره حروفه. للمرور على قاموس بمفاتيحه وقيمه: القاموس.عناصر()");
        } else {
            d = d.help(fix);
        }
        Err(d.into())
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
