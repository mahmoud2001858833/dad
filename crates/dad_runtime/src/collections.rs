//! القوائم والقواميس والصفوف والمجموعات: المفاتيح، والفهرسة، والتقطيع، والدوال الملحقة.

use crate::foreign::is_foreign;
use crate::ops::{error, from_big, nearest};
use crate::raise::Raise;
use crate::value::{
    Args, DictObj, Gc, Key, KeySet, ListObj, Map, NativeFn, Quick, Range, SetObj, Shared, Tuple,
    Value,
};
use crate::{Eval, Runtime};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{eastern, Span};
use indexmap::Equivalent;
use num_bigint::BigInt;
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};

/// بداية ونهاية وخطوة، وكل منها قد يغيب.
pub type Bounds = [Option<i64>; 3];

/// يجمع كل المفاتيح ذات التجزئة نفسها، لنقارنها خارج الاستعارة.
pub struct Probe {
    hash: u64,
    found: RefCell<Vec<Key>>,
}

impl Hash for Probe {
    fn hash<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.hash);
    }
}

impl Equivalent<Key> for Probe {
    fn equivalent(&self, k: &Key) -> bool {
        if k.hash == self.hash {
            self.found.borrow_mut().push(k.clone());
        }
        false
    }
}

fn hashed(kind: u8, x: impl Hash) -> u64 {
    let mut h = Quick::default();
    kind.hash(&mut h);
    x.hash(&mut h);
    h.finish()
}

/// من أين جاءت «عدم»؟ أكثر ما يحيّر المبتدئ: ق = ق.أضف(س).
pub const NOTHING_HELP: &str =
    "«عدم» تعني لا شيء. دوال مثل أضف ورتّب تغيّر القائمة نفسها ولا ترجعها، والدالة بلا «أرجع» ترجع عدم";

/// وصف معامل هو قائمة لعناصرها نوع محدد.
pub const ELEMENTS: &str = "قائمة، وعناصرها من النوع الصحيح";

impl Runtime {
    // ───── المفاتيح ─────

    pub fn key(&mut self, v: &Value, span: Span) -> Eval<Key> {
        let (hash, custom) = self.hash(v, span)?;
        Ok(Key {
            hash,
            value: *v,
            custom,
        })
    }

    pub fn hash(&mut self, v: &Value, span: Span) -> Eval<(u64, bool)> {
        let simple = |h| Ok((h, false));
        match v {
            Value::Handle(_) if is_foreign(v) => {
                // قد تساوي قيمة هناك قيمة عندنا، فالجواب من صاحبها.
                let h = self.ask("hash", &[*v], span)?;
                Ok((self.hash(&h, span)?.0, true))
            }
            Value::Unset | Value::Null => simple(hashed(0, 0)),
            Value::Bool(b) => simple(hashed(1, b)),
            Value::Int(n) => simple(hashed(2, n)),
            Value::BigInt(n) => simple(hashed(3, &*n.get())),
            // ١ و١٫٠ متساويان، فتجزئتهما واحدة.
            Value::Float(f) if f.fract() == 0.0 => {
                use num_traits::FromPrimitive;
                let whole = from_big(BigInt::from_f64(*f).unwrap_or_default());
                self.hash(&whole, span)
            }
            Value::Float(f) if f.is_nan() => simple(hashed(4, 0)),
            Value::Float(f) => simple(hashed(4, f.to_bits())),
            Value::Str(s) => simple(s.get().hash(|s| hashed(5, s))),
            Value::Bytes(b) => simple(hashed(11, &*b.get())),
            Value::Tuple(t) => {
                let (mut all, mut custom) = (vec![], false);
                for v in &*t.get() {
                    let (h, c) = self.deeper(span, |i| i.hash(v, span))?;
                    all.push(h);
                    custom |= c;
                }
                Ok((hashed(6, all), custom))
            }
            Value::Range(r) => {
                let r = r.get();
                simple(hashed(7, (r.start, r.end, r.step)))
            }
            Value::Function(f) => simple(hashed(8, f.address())),
            Value::Native(f) => simple(hashed(8, std::ptr::from_ref(*f) as usize)),
            Value::Bound(_) => simple(hashed(9, 0)),
            Value::Class(c) => simple(hashed(8, c.address())),
            Value::Module(m) => simple(hashed(10, m)),
            Value::Iter(i) => simple(hashed(8, i.address())),
            Value::Weak(w) => simple(hashed(8, w.address())),
            Value::Handle(h) => simple(hashed(8, h.address())),
            Value::Instance(i) => {
                if let Some(f) = i.class().find(self.syms.hash) {
                    let v = self.call_method(v, &f, span, [])?;
                    return match v {
                        Value::Int(_) | Value::BigInt(_) => Ok((self.hash(&v, span)?.0, true)),
                        v => Err(error(
                            ErrorCode::BAD_KEY,
                            "الدالة «تجزئة» يجب أن ترجع عدداً صحيحاً",
                        )
                        .label(span, format!("الناتج هنا: {}", v.described()))
                        .help("مثال: أرجع تجزئة((ذات.س، ذات.ص))")
                        .into()),
                    };
                }
                if i.class().find(self.syms.eq).is_some() {
                    return Err(error(
                        ErrorCode::BAD_KEY,
                        format!("لا يمكن استخدام {} كمفتاح", v.described()),
                    )
                    .label(span, "الصنف يعرّف عامل == ولا يعرّف تجزئة")
                    .help("عرّف في الصنف: دالة تجزئة(ذات)، وأرجع منها تجزئة الحقول التي تقارنها")
                    .into());
                }
                if i.inner().is_some() {
                    return Err(self.unhashable(v, span));
                }
                simple(hashed(8, i.address()))
            }
            Value::List(_) | Value::Dict(_) | Value::Set(_) => Err(self.unhashable(v, span)),
        }
    }

    fn unhashable(&self, v: &Value, span: Span) -> Box<Raise> {
        let d = error(
            ErrorCode::BAD_KEY,
            format!("لا يمكن استخدام {} كمفتاح", v.described()),
        )
        .label(span, "قيمة قابلة للتغيير")
        .note("لو تغيّر المفتاح بعد إضافته لضاع مكانه");
        match v {
            Value::List(_) => d
                .help("استخدم صفاً بدلاً منها: (١، ٢) بدل [١، ٢]، أو صف(القائمة)")
                .into(),
            _ => d.help("المفاتيح: أعداد ونصوص وصفوف من قيم ثابتة").into(),
        }
    }

    /// إن كان المفتاح كائناً يعرّف المساواة، يرجع المفتاح المساوي الموجود فعلاً.
    pub fn canonical(&mut self, key: Key, span: Span, find: impl FnOnce(&Probe)) -> Eval<Key> {
        if !key.custom {
            return Ok(key);
        }
        let probe = Probe {
            hash: key.hash,
            found: RefCell::default(),
        };
        find(&probe);
        for k in probe.found.into_inner() {
            if self.equal(&k.value, &key.value, span)? {
                return Ok(k);
            }
        }
        Ok(key)
    }

    pub fn set_key(&mut self, s: &SetObj, key: Key, span: Span) -> Eval<Key> {
        self.canonical(key, span, |p| {
            let _ = s.data.borrow().get(p);
        })
    }

    /// خطأ إن كانت حلقة تمر على هذه المجموعة الآن.
    pub fn unlocked(&self, locks: &Cell<u32>, what: &str, span: Span) -> Eval<()> {
        if locks.get() == 0 {
            return Ok(());
        }
        let copy = match what {
            "القاموس" => "لكل المفتاح في صف(القاموس)",
            "المجموعة" => "لكل العنصر في صف(المجموعة)",
            _ => "لكل العنصر في القائمة.انسخ()",
        };
        Err(error(
            ErrorCode::CHANGED_IN_LOOP,
            format!("لا يمكن إضافة عناصر أو حذفها من {what} أثناء المرور عليها"),
        )
        .label(span, "هنا يتغير عدد العناصر والحلقة لم تنته")
        .help(format!("مرّ على نسخة: {copy}"))
        .into())
    }

    // ───── الفهرسة ─────

    fn position(&self, i: &Value, len: usize, what: &str, at: Span) -> Eval<usize> {
        let n = match i {
            Value::Int(n) => *n,
            Value::BigInt(_) => i64::MAX,
            _ => {
                let mut d = error(
                    ErrorCode::TYPE_MISMATCH,
                    format!("الفهرس يجب أن يكون عدداً صحيحاً، لا {}", i.described()),
                )
                .label(at, "رقم العنصر، والعد يبدأ من ٠");
                if let Value::Float(_) = i {
                    d = d.help("استخدم القسمة الصحيحة // بدل /، أو عدد(...)");
                }
                return Err(d.into());
            }
        };
        let real = if n < 0 {
            n.checked_add(len as i64).unwrap_or(-1)
        } else {
            n
        };
        if let Ok(p) = usize::try_from(real) {
            if p < len {
                return Ok(p);
            }
        }
        let shown = i.simple(self.western).unwrap_or_default();
        let mut d = error(
            ErrorCode::BAD_INDEX,
            format!("الفهرس {shown} خارج حدود {what}"),
        )
        .label(at, format!("الطول {}", eastern(len)));
        let sets = |t: &str| t.starts_with('=') && !t.starts_with("==");
        if n == len as i64 && what == "القائمة" && self.after_index(at).is_some_and(sets) {
            d = d.help("الفهرس يغيّر عنصراً موجوداً. لإضافة عنصر في الآخر: القائمة.أضف(القيمة)");
        }
        d = if len == 0 {
            d.help("لا عناصر فيها. تحقق من الطول قبل القراءة")
        } else {
            d.help(format!(
                "المسموح من ٠ إلى {}، أو من -١ إلى -{} للعد من الآخر",
                eastern(len - 1),
                eastern(len)
            ))
        };
        if n == len as i64 && len > 0 {
            d = d.note(format!(
                "العد يبدأ من ٠، فآخر عنصر رقمه {}",
                eastern(len - 1)
            ));
        }
        Err(Box::<Raise>::from(d)
            .with("الفهرس", *i)
            .with("الطول", Value::Int(len as i64)))
    }

    pub fn index(&mut self, o: &Value, i: &Value, obj_at: Span, at: Span) -> Eval<Value> {
        if is_foreign(o) {
            return self.ask("index", &[*o, *i], obj_at.to(at));
        }
        if let Value::Instance(x) = o {
            if let Some(f) = x.class().find(self.syms.get) {
                return self.call_method(o, &f, obj_at.to(at), [*i]);
            }
        }
        match o.base() {
            Value::List(l) => {
                let l = l.data.borrow();
                Ok(l[self.position(i, l.len(), "القائمة", at)?])
            }
            Value::Tuple(t) => {
                let t = t.get();
                Ok(t[self.position(i, t.len(), "الصف", at)?])
            }
            Value::Str(s) => {
                let s = s.get();
                let p = self.position(i, s.len(), "النص", at)?;
                Ok(Value::text(s.slice(p, p + 1)))
            }
            Value::Bytes(b) => {
                let b = b.get();
                let p = self.position(i, b.len(), "البايتات", at)?;
                Ok(Value::Int(b[p].into()))
            }
            Value::Range(r) => {
                let r = r.get();
                let len = usize::try_from(r.len()).unwrap_or(usize::MAX);
                Ok(Value::Int(
                    r.nth(self.position(i, len, "المدى", at)? as u64),
                ))
            }
            Value::Dict(d) => {
                let k = self.key(i, at)?;
                let k = self.known_key(&d, k, at)?;
                let found = d.data.borrow().get(&k).copied();
                found.map_or_else(|| Err(self.missing_key(&d, i, at)), Ok)
            }
            Value::Set(_) => Err(
                error(ErrorCode::TYPE_MISMATCH, "المجموعة ليس لعناصرها أرقام")
                    .label(obj_at, "لا يمكن أخذ عنصر منها برقمه")
                    .help("حوّلها إلى قائمة: قائمة(...)، أو استخدم «في» لمعرفة وجود عنصر")
                    .into(),
            ),
            _ => Err(self.no_index(o, obj_at)),
        }
    }

    fn no_index(&self, o: &Value, at: Span) -> Box<Raise> {
        let d = error(
            ErrorCode::TYPE_MISMATCH,
            format!("لا يمكن استخدام الأقواس المربعة مع {}", o.described()),
        )
        .label(at, "هذه القيمة بلا عناصر");
        match o {
            Value::Instance(i) => d
                .help(format!(
                    "ليعمل مع كائنات «{}»، عرّف في الصنف: عامل [] (ذات، المفتاح)",
                    i.class().info().name
                ))
                .into(),
            Value::Null => d.help(NOTHING_HELP).into(),
            _ => d.help("تعمل مع القوائم والصفوف والقواميس والنصوص").into(),
        }
    }

    /// ما كُتب بعد «]» التي تغلق الفهرس.
    fn after_index(&self, at: Span) -> Option<&str> {
        let rest = self.sm.file(at.file).src.get(at.end as usize..)?;
        Some(rest.trim_start().strip_prefix(']')?.trim_start())
    }

    pub fn missing_key(&mut self, d: &DictObj, k: &Value, at: Span) -> Box<Raise> {
        let shown = self.show(k, at).unwrap_or_default();
        let mut e = error(
            ErrorCode::MISSING_KEY,
            format!("المفتاح «{shown}» غير موجود في القاموس"),
        )
        .label(at, "لا توجد قيمة لهذا المفتاح");
        let near = k.as_str().and_then(|k| {
            let map = d.data.borrow();
            let keys: Vec<String> = map
                .keys()
                .filter_map(|k| k.value.as_str().map(|s| s.to_owned()))
                .collect();
            nearest(&k, &keys)
        });
        if let Some(near) = near {
            e = e.help(format!("هل تقصد «{near}»؟"));
        }
        let e = if self.after_index(at).is_some_and(|t| t.starts_with("+=")) {
            e.help("أول مرة لا توجد قيمة نزيد عليها. اكتب: ق[المفتاح] = ق.احصل(المفتاح، ٠) + ١")
        } else {
            e.help("للقراءة بلا خطأ استخدم: القاموس.احصل(المفتاح، القيمة_الافتراضية)")
        };
        Box::<Raise>::from(e).with("المفتاح", *k)
    }

    pub fn set_index(&mut self, o: &Value, i: Value, v: Value, obj_at: Span, at: Span) -> Eval<()> {
        if is_foreign(o) {
            return self.ask("setindex", &[*o, i, v], obj_at.to(at)).map(|_| ());
        }
        if let Value::Instance(x) = o {
            if let Some(f) = x.class().find(self.syms.set) {
                self.call_method(o, &f, obj_at.to(at), [i, v])?;
                return Ok(());
            }
        }
        match o.base() {
            Value::List(l) => {
                let len = l.data.borrow().len();
                let p = self.position(&i, len, "القائمة", at)?;
                let _old = std::mem::replace(&mut l.data.borrow_mut()[p], v);
                Ok(())
            }
            Value::Dict(d) => {
                let k = self.key(&i, at)?;
                self.put(&d, k, v, at, obj_at.to(at))
            }
            Value::Str(_) | Value::Bytes(_) | Value::Tuple(_) | Value::Range(_) => {
                Err(self.fixed(o, obj_at))
            }
            _ => Err(self.no_index(o, obj_at)),
        }
    }

    fn fixed(&self, o: &Value, at: Span) -> Box<Raise> {
        let (what, help) = match o.base() {
            Value::Str(_) => (
                "النص ثابت، فلا تتغير عناصره",
                "أنشئ نصاً جديداً، مثل: النص.استبدل(\"أ\"، \"ب\")",
            ),
            Value::Bytes(_) => (
                "البايتات ثابتة، فلا تتغير عناصرها",
                "أنشئ قيمة جديدة، مثل: الأولى[:٤] + بايتات([٠]) + الأولى[٥:]",
            ),
            Value::Tuple(_) => (
                "الصف ثابت، فلا تتغير عناصره",
                "استخدم قائمة إن كانت العناصر ستتغير: قائمة(الصف)",
            ),
            _ => (
                "المدى ثابت، فلا تتغير عناصره",
                "حوّله إلى قائمة: قائمة(المدى)",
            ),
        };
        error(ErrorCode::TYPE_MISMATCH, what)
            .label(at, "لا يمكن تغيير عنصر هنا")
            .help(help)
            .into()
    }

    pub fn del_index(&mut self, o: &Value, i: &Value, obj_at: Span, at: Span) -> Eval<()> {
        if is_foreign(o) {
            return self.ask("delindex", &[*o, *i], obj_at.to(at)).map(|_| ());
        }
        let span = obj_at.to(at);
        match o.base() {
            Value::List(l) => {
                let len = l.data.borrow().len();
                let p = self.position(i, len, "القائمة", at)?;
                self.unlocked(&l.locks, "القائمة", span)?;
                let _old = l.data.borrow_mut().remove(p);
                Ok(())
            }
            Value::Dict(d) => {
                let k = self.key(i, at)?;
                let k = self.known_key(&d, k, at)?;
                if !d.data.borrow().contains_key(&k) {
                    return Err(self.missing_key(&d, i, at));
                }
                self.unlocked(&d.locks, "القاموس", span)?;
                let _old = d.data.borrow_mut().shift_remove(&k);
                Ok(())
            }
            Value::Str(_) | Value::Bytes(_) | Value::Tuple(_) | Value::Range(_) => {
                Err(self.fixed(o, obj_at))
            }
            _ => Err(self.no_index(o, obj_at)),
        }
    }

    // ───── التقطيع ─────

    /// حد واحد من حدود التقطيع، و«عدم» كأنه لم يُكتب.
    pub fn bound(&self, v: &Value, at: Span) -> Eval<Option<i64>> {
        match v {
            Value::Null => Ok(None),
            Value::Int(n) => Ok(Some(*n)),
            v => Err(error(
                ErrorCode::TYPE_MISMATCH,
                format!("حدود التقطيع أعداد صحيحة، لا {}", v.described()),
            )
            .label(at, "المطلوب هنا عدد صحيح")
            .help("الصيغة: [البداية:النهاية:الخطوة]، وكل منها اختياري")
            .into()),
        }
    }

    /// `at` مكان الخطوة.
    pub fn check_step(&self, b: &Bounds, at: Span) -> Eval<()> {
        if b[2] != Some(0) {
            return Ok(());
        }
        Err(
            error(ErrorCode::BAD_ARGUMENT, "خطوة التقطيع لا يمكن أن تكون صفراً")
                .label(at, "بهذه الخطوة لن نتحرك من مكاننا")
                .help("استخدم ١ للأمام، أو -١ لعكس الترتيب")
                .into(),
        )
    }

    /// أرقام العناصر المطلوبة. الحدود الزائدة تُقص بلا خطأ.
    fn picked(b: &Bounds, len: usize) -> Range {
        let len = len as i64;
        let step = b[2].unwrap_or(1);
        let clip = |n: i64, lo: i64, hi: i64| {
            let n = if n < 0 { n.saturating_add(len) } else { n };
            n.clamp(lo, hi)
        };
        let (start, end) = if step > 0 {
            (
                b[0].map_or(0, |n| clip(n, 0, len)),
                b[1].map_or(len, |n| clip(n, 0, len)),
            )
        } else {
            (
                b[0].map_or(len - 1, |n| clip(n, -1, len - 1)),
                b[1].map_or(-1, |n| clip(n, -1, len - 1)),
            )
        };
        Range { start, end, step }
    }

    pub fn slice(&mut self, o: &Value, b: Bounds, at: Span) -> Eval<Value> {
        if is_foreign(o) {
            let [a, z, step] = b.map(edge);
            return self.ask("slice", &[*o, a, z, step], at);
        }
        let take = |items: &[Value]| -> Vec<Value> {
            let r = Self::picked(&b, items.len());
            (0..r.len()).map(|i| items[r.nth(i) as usize]).collect()
        };
        match o.base() {
            Value::List(l) => Ok(Value::list(take(&l.data.borrow()))),
            Value::Tuple(t) => Ok(Value::tuple(take(&t.get()))),
            Value::Str(s) => {
                let s = s.get();
                let r = Self::picked(&b, s.len());
                if r.step == 1 {
                    let (from, to) = (r.start as usize, r.end.max(r.start) as usize);
                    return Ok(Value::text(s.slice(from, to)));
                }
                let mut out = String::new();
                for i in 0..r.len() {
                    let p = r.nth(i) as usize;
                    out.push_str(s.slice(p, p + 1));
                }
                Ok(Value::text(out))
            }
            Value::Bytes(all) => {
                let all = all.get();
                let r = Self::picked(&b, all.len());
                if r.step == 1 {
                    let (from, to) = (r.start as usize, r.end.max(r.start) as usize);
                    return Ok(Value::bytes(all[from..to].to_vec()));
                }
                let made = (0..r.len()).map(|i| all[r.nth(i) as usize]);
                Ok(Value::bytes(made.collect()))
            }
            Value::Range(x) => {
                let x = x.get();
                let len = usize::try_from(x.len()).unwrap_or(usize::MAX);
                let r = Self::picked(&b, len.min(i64::MAX as usize));
                let place = |n: i64| x.start.saturating_add(n.saturating_mul(x.step));
                Ok(Value::range(Range {
                    start: place(r.start),
                    end: place(r.end),
                    step: x.step.saturating_mul(r.step),
                }))
            }
            _ => Err(self.no_index(o, at)),
        }
    }

    /// `new` غائب عند الحذف.
    pub fn set_slice(&mut self, o: &Value, b: Bounds, new: Option<&Value>, at: Span) -> Eval<()> {
        if is_foreign(o) {
            let [a, z, step] = b.map(edge);
            let all = [*o, a, z, step, new.copied().unwrap_or(Value::Null)];
            let (what, count) = match new {
                Some(_) => ("setslice", 5),
                None => ("delslice", 4),
            };
            return self.ask(what, &all[..count], at).map(|_| ());
        }
        let Value::List(l) = o.base() else {
            return Err(match o.base() {
                Value::Str(_) | Value::Bytes(_) | Value::Tuple(_) | Value::Range(_) => {
                    self.fixed(o, at)
                }
                _ => self.no_index(o, at),
            });
        };
        let items = match new {
            Some(v) => self.collect(v, at)?,
            None => vec![],
        };
        let r = Self::picked(&b, l.data.borrow().len());
        let same_size = new.is_some() && items.len() as u64 == r.len();
        if !same_size {
            self.unlocked(&l.locks, "القائمة", at)?;
        }
        if r.step == 1 {
            let (from, to) = (r.start as usize, r.end.max(r.start) as usize);
            l.grow(|l| drop(l.splice(from..to, items)));
            return Ok(());
        }
        if new.is_none() {
            let gone: std::collections::HashSet<i64> = (0..r.len()).map(|i| r.nth(i)).collect();
            let mut i = -1;
            l.data.borrow_mut().retain(|_| {
                i += 1;
                !gone.contains(&i)
            });
            return Ok(());
        }
        if !same_size {
            return Err(error(
                ErrorCode::UNPACK_COUNT,
                format!(
                    "التقطيع بخطوة يحتاج العدد نفسه من القيم: {} مقابل {}",
                    eastern(r.len() as usize),
                    eastern(items.len())
                ),
            )
            .label(at, "عدد الأماكن لا يساوي عدد القيم")
            .into());
        }
        let mut data = l.data.borrow_mut();
        for (i, v) in items.into_iter().enumerate() {
            data[r.nth(i as u64) as usize] = v;
        }
        Ok(())
    }

    // ───── أدوات الدوال الملحقة ─────

    fn this_list(&self, a: &Args) -> Eval<Gc<ListObj>> {
        match a.this.base() {
            Value::List(l) => Ok(l),
            v => Err(self.wrong_this(&v, a, "قائمة")),
        }
    }

    fn this_dict(&self, a: &Args) -> Eval<Gc<DictObj>> {
        match a.this.base() {
            Value::Dict(d) => Ok(d),
            v => Err(self.wrong_this(&v, a, "قاموس")),
        }
    }

    fn this_set(&self, a: &Args) -> Eval<Gc<SetObj>> {
        match a.this.base() {
            Value::Set(s) => Ok(s),
            v => Err(self.wrong_this(&v, a, "مجموعة")),
        }
    }

    pub fn wrong_this(&self, v: &Value, a: &Args, wants: &str) -> Box<Raise> {
        error(
            ErrorCode::TYPE_MISMATCH,
            format!("هذه الدالة تعمل على {wants}، لا {}", v.described()),
        )
        .label(a.span, format!("الكائن هنا نوعه «{}»", v.type_name()))
        .into()
    }

    /// يبني قاموساً من قاموس آخر، أو من أزواج.
    pub fn fill_dict(&mut self, d: &DictObj, from: &Value, at: Span) -> Eval<()> {
        if let Value::Dict(x) = from.base() {
            let pairs: Vec<_> = x
                .data
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            for (k, v) in pairs {
                self.put(d, k, v, at, at)?;
            }
            return Ok(());
        }
        for pair in self.collect(from, at)? {
            let two = match pair.base() {
                Value::List(_) | Value::Tuple(_) => self.collect(&pair, at)?,
                _ => vec![],
            };
            let [k, v] = &two[..] else {
                return Err(error(
                    ErrorCode::BAD_ARGUMENT,
                    "القاموس يُبنى من أزواج، كل منها مفتاح وقيمة",
                )
                .label(at, format!("هنا {} ليس زوجاً", pair.described()))
                .help("مثال: قاموس([(\"أ\"، ١)، (\"ب\"، ٢)])")
                .into());
            };
            let k = self.key(k, at)?;
            self.put(d, k, *v, at, at)?;
        }
        Ok(())
    }

    /// `at` مكان المفتاح، و`whole` مكان العملية كلها.
    fn put(&mut self, d: &DictObj, k: Key, v: Value, at: Span, whole: Span) -> Eval<()> {
        let k = self.known_key(d, k, at)?;
        // مفتاح موجود: بحث واحد، ولا يتغير الحجم.
        if let Some(old) = d.data.borrow_mut().get_mut(&k) {
            *old = v;
            return Ok(());
        }
        self.unlocked(&d.locks, "القاموس", whole)?;
        d.grow(|d| d.insert(k, v));
        Ok(())
    }

    /// «قائمة += قائمة» تمدد الأولى في مكانها، كما تفعل مدّ. خطأ إن لم تكونا قائمتين.
    pub fn extend_in_place(&mut self, old: &Value, add: &Value, span: Span) -> Eval<bool> {
        let (Value::List(l), Value::List(more)) = (old, add) else {
            return Ok(false);
        };
        let more = more.data.borrow().clone();
        self.unlocked(&l.locks, "القائمة", span)?;
        l.grow(|l| l.extend(more));
        Ok(true)
    }

    pub fn fill_set(&mut self, s: &SetObj, from: &Value, at: Span) -> Eval<()> {
        for v in self.collect(from, at)? {
            let k = self.key(&v, at)?;
            let k = self.set_key(s, k, at)?;
            if !s.data.borrow().contains(&k) {
                self.unlocked(&s.locks, "المجموعة", at)?;
                s.grow(|s| s.insert(k));
            }
        }
        Ok(())
    }

    fn not_found(&mut self, v: &Value, what: &str, at: Span) -> Box<Raise> {
        let shown = self.repr(v, at).unwrap_or_default();
        let d = error(
            ErrorCode::BAD_ARGUMENT,
            format!("القيمة {shown} غير موجودة في {what}"),
        )
        .label(at, "لا يوجد ما نحذفه")
        .help("تحقق أولاً بـ «في»");
        d.into()
    }
}

fn edge(n: Option<i64>) -> Value {
    n.map_or(Value::Null, Value::Int)
}

fn arg(a: &Args, i: usize) -> Value {
    a.get(i).copied().unwrap_or(Value::Null)
}

macro_rules! method {
    ($name:literal, $min:literal, $max:expr, $example:literal, $f:expr) => {
        NativeFn {
            name: $name,
            min: $min,
            max: $max,
            named: &[],
            func: $f,
            example: $example,
            method: true,
            doc: "",
            head: "",
        }
    };
}
pub(crate) use method;

pub static LIST: &[NativeFn] = &[
    method!(
        "بناء",
        0,
        Some(1),
        "الأصل().بناء([١، ٢])",
        |i, a| {
            let l = i.this_list(a)?;
            if let Some(v) = a.get(0) {
                let items = i.collect(v, a.at(0))?;
                l.grow(|l| l.extend(items));
            }
            Ok(Value::Null)
        }
    ),
    method!("أضف", 1, Some(1), "القائمة.أضف(٥)", |i, a| {
        let l = i.this_list(a)?;
        i.unlocked(&l.locks, "القائمة", a.span)?;
        l.grow(|l| l.push(arg(a, 0)));
        Ok(Value::Null)
    }),
    method!(
        "أدرج",
        2,
        Some(2),
        "القائمة.أدرج(٠، \"أول\")",
        |i, a| {
            let l = i.this_list(a)?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            let len = l.data.borrow().len() as i64;
            let Value::Int(n) = arg(a, 0) else {
                return Err(i.bad(a, 0, "أدرج", "عدد صحيح، هو موقع العنصر الجديد"));
            };
            let n = if n < 0 { n.saturating_add(len) } else { n };
            let p = n.clamp(0, len) as usize;
            l.grow(|l| l.insert(p, arg(a, 1)));
            Ok(Value::Null)
        }
    ),
    method!(
        "مدّ",
        1,
        Some(1),
        "القائمة.مدّ([٤، ٥])",
        |i, a| {
            let l = i.this_list(a)?;
            // ننسخ أولاً، حتى تعمل أ.مدّ(أ).
            let items = i.collect(&arg(a, 0), a.at(0))?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            l.grow(|l| l.extend(items));
            Ok(Value::Null)
        }
    ),
    method!(
        "احذف",
        1,
        Some(1),
        "القائمة.احذف(\"تفاح\")",
        |i, a| {
            let l = i.this_list(a)?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            let v = arg(a, 0);
            match i.find_in(&l, &v, a.span)? {
                Some(p) => {
                    let mut data = l.data.borrow_mut();
                    if p < data.len() {
                        data.remove(p);
                    }
                    Ok(Value::Null)
                }
                None => Err(i.not_found(&v, "القائمة", a.at(0))),
            }
        }
    ),
    method!(
        "اسحب",
        0,
        Some(1),
        "القائمة.اسحب() أو القائمة.اسحب(٠)",
        |i, a| {
            let l = i.this_list(a)?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            let at = a.get(0).copied().unwrap_or(Value::Int(-1));
            let len = l.data.borrow().len();
            let p = i.position(&at, len, "القائمة", a.at(0))?;
            let v = l.data.borrow_mut().remove(p);
            Ok(v)
        }
    ),
    method!(
        "موقع",
        1,
        Some(1),
        "القائمة.موقع(\"تفاح\")",
        |i, a| {
            let l = i.this_list(a)?;
            let found = i.find_in(&l, &arg(a, 0), a.span)?;
            Ok(found.map_or(Value::Null, |p| Value::Int(p as i64)))
        }
    ),
    method!("عدّ", 1, Some(1), "القائمة.عدّ(٥)", |i, a| {
        let items = i.this_list(a)?.data.borrow().clone();
        i.count(&items, a)
    }),
    NativeFn {
        name: "رتّب",
        min: 0,
        max: Some(0),
        named: &["المفتاح", "معكوس"],
        func: |i, a| {
            let l = i.this_list(a)?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            let items = l.data.borrow().clone();
            let items = i.sorted(items, a)?;
            let _old = l.data.replace(items);
            Ok(Value::Null)
        },
        example: "القائمة.رتّب() أو القائمة.رتّب(المفتاح = دالة(س) => س.العمر، معكوس = صح)",
        method: true,
        doc: "",
        head: "",
    },
    method!(
        "اعكس",
        0,
        Some(0),
        "القائمة.اعكس()",
        |i, a| {
            i.this_list(a)?.data.borrow_mut().reverse();
            Ok(Value::Null)
        }
    ),
    method!(
        "امسح",
        0,
        Some(0),
        "القائمة.امسح()",
        |i, a| {
            let l = i.this_list(a)?;
            i.unlocked(&l.locks, "القائمة", a.span)?;
            let _old = l.data.take();
            Ok(Value::Null)
        }
    ),
    method!(
        "انسخ",
        0,
        Some(0),
        "القائمة.انسخ()",
        |i, a| {
            let items = i.this_list(a)?.data.borrow().clone();
            Ok(Value::list(items))
        }
    ),
];

pub static TUPLE: &[NativeFn] = &[
    method!("موقع", 1, Some(1), "الصف.موقع(٥)", |i, a| {
        for (n, v) in this_tuple(i, a)?.get().iter().enumerate() {
            if i.equal(v, &arg(a, 0), a.span)? {
                return Ok(Value::Int(n as i64));
            }
        }
        Ok(Value::Null)
    }),
    method!("عدّ", 1, Some(1), "الصف.عدّ(٥)", |i, a| {
        let t = this_tuple(i, a)?;
        let n = i.count(&t.get(), a);
        n
    }),
];

fn this_tuple(i: &Runtime, a: &Args) -> Eval<Gc<Tuple>> {
    match &a.this {
        Value::Tuple(t) => Ok(*t),
        v => Err(i.wrong_this(v, a, "صف")),
    }
}

impl Runtime {
    fn find_in(&mut self, l: &ListObj, v: &Value, span: Span) -> Eval<Option<usize>> {
        let items = l.data.borrow().clone();
        for (p, x) in items.iter().enumerate() {
            if self.equal(x, v, span)? {
                return Ok(Some(p));
            }
        }
        Ok(None)
    }

    fn count(&mut self, items: &[Value], a: &Args) -> Eval<Value> {
        let mut n = 0;
        for x in items {
            n += i64::from(self.equal(x, &arg(a, 0), a.span)?);
        }
        Ok(Value::Int(n))
    }

    /// رسالة «لا تقبل قيمة من نوع»، ومعها الحل إن كان معروفاً.
    pub fn not_accepted(&self, name: &str, v: &Value, at: Span, wants: &str) -> Diagnostic {
        let title = format!("الدالة «{name}» لا تقبل قيمة من نوع «{}»", v.type_name());
        let mut title = title;
        let mut label = format!("المطلوب هنا: {wants}");
        if let (Value::List(l), true) = (v.base(), wants == ELEMENTS) {
            // النوع «قائمة» مقبول، والمشكلة في العناصر.
            let mut kinds: Vec<String> = vec![];
            for x in l.data.borrow().iter() {
                let kind = format!("«{}»", x.type_name());
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            title = format!("الدالة «{name}» لا تقبل بعض عناصر هذه القائمة");
            label = format!("أنواع العناصر هنا: {}", kinds.join("، "));
        }
        let d = error(ErrorCode::BAD_ARGUMENT, title).label(at, label);
        match v {
            Value::Null => d.help(NOTHING_HELP),
            Value::Int(_) | Value::BigInt(_) | Value::Float(_) if wants == "نص" => {
                d.help(format!("حوّل العدد إلى نص أولاً: نص({})", self.sm.text(at)))
            }
            _ if wants == ELEMENTS => {
                d.help("إن كان المطلوب نصوصاً فحوّلها: [نص(س) لكل س في القائمة]")
            }
            _ => d,
        }
    }

    /// معامل من نوع غير مقبول في دالة ملحقة.
    pub fn bad(&self, a: &Args, n: usize, name: &str, wants: &str) -> Box<Raise> {
        let d = self.not_accepted(name, &arg(a, n), a.at(n), wants);
        Box::<Raise>::from(d).class("خطأ_نوع")
    }
}

fn pair(k: &Key, v: &Value) -> Value {
    Value::tuple(vec![k.value, *v])
}

pub static DICT: &[NativeFn] = &[
    method!(
        "بناء",
        0,
        Some(1),
        "الأصل().بناء({\"أ\": ١})",
        |i, a| {
            let d = i.this_dict(a)?;
            if let Some(v) = a.get(0) {
                i.fill_dict(&d, v, a.at(0))?;
            }
            Ok(Value::Null)
        }
    ),
    method!(
        "مفاتيح",
        0,
        Some(0),
        "القاموس.مفاتيح()",
        |i, a| {
            let d = i.this_dict(a)?;
            let all = d.data.borrow().keys().map(|k| k.value).collect();
            Ok(Value::list(all))
        }
    ),
    method!("قيم", 0, Some(0), "القاموس.قيم()", |i, a| {
        let d = i.this_dict(a)?;
        let all = d.data.borrow().values().cloned().collect();
        Ok(Value::list(all))
    }),
    method!(
        "عناصر",
        0,
        Some(0),
        "لكل ك، ق في القاموس.عناصر()",
        |i, a| {
            let d = i.this_dict(a)?;
            let all = d.data.borrow().iter().map(|(k, v)| pair(k, v)).collect();
            Ok(Value::list(all))
        }
    ),
    method!(
        "احصل",
        1,
        Some(2),
        "القاموس.احصل(\"الاسم\"، \"مجهول\")",
        |i, a| {
            let d = i.this_dict(a)?;
            let k = i.key(&arg(a, 0), a.at(0))?;
            let k = i.known_key(&d, k, a.at(0))?;
            let found = d.data.borrow().get(&k).copied();
            Ok(found.unwrap_or_else(|| arg(a, 1)))
        }
    ),
    method!(
        "اسحب",
        1,
        Some(2),
        "القاموس.اسحب(\"الاسم\")",
        |i, a| {
            let d = i.this_dict(a)?;
            let k = i.key(&arg(a, 0), a.at(0))?;
            let k = i.known_key(&d, k, a.at(0))?;
            if !d.data.borrow().contains_key(&k) {
                return match a.get(1) {
                    Some(v) => Ok(*v),
                    None => Err(i.missing_key(&d, &arg(a, 0), a.at(0))),
                };
            }
            i.unlocked(&d.locks, "القاموس", a.span)?;
            let v = d.data.borrow_mut().shift_remove(&k);
            Ok(v.unwrap_or(Value::Null))
        }
    ),
    method!(
        "حدّث",
        1,
        Some(1),
        "القاموس.حدّث({\"العمر\": ٢٠})",
        |i, a| {
            let d = i.this_dict(a)?;
            i.fill_dict(&d, &arg(a, 0), a.at(0))?;
            Ok(Value::Null)
        }
    ),
    method!(
        "امسح",
        0,
        Some(0),
        "القاموس.امسح()",
        |i, a| {
            let d = i.this_dict(a)?;
            i.unlocked(&d.locks, "القاموس", a.span)?;
            let _old: Map = d.data.take();
            Ok(Value::Null)
        }
    ),
    method!(
        "انسخ",
        0,
        Some(0),
        "القاموس.انسخ()",
        |i, a| {
            let copy = i.this_dict(a)?.data.borrow().clone();
            Ok(Value::Dict(Shared::new(copy)))
        }
    ),
    method!(
        "يحتوي",
        1,
        Some(1),
        "القاموس.يحتوي(\"الاسم\")",
        |i, a| {
            let found = i.contains(&a.this.base(), &arg(a, 0), a.span, a.at(0))?;
            Ok(Value::Bool(found))
        }
    ),
];

pub static SET: &[NativeFn] = &[
    method!(
        "بناء",
        0,
        Some(1),
        "الأصل().بناء([١، ٢])",
        |i, a| {
            let s = i.this_set(a)?;
            if let Some(v) = a.get(0) {
                i.fill_set(&s, v, a.at(0))?;
            }
            Ok(Value::Null)
        }
    ),
    method!(
        "أضف",
        1,
        Some(1),
        "المجموعة.أضف(٥)",
        |i, a| {
            let s = i.this_set(a)?;
            i.fill_set(&s, &Value::tuple(vec![arg(a, 0)]), a.at(0))?;
            Ok(Value::Null)
        }
    ),
    method!(
        "احذف",
        1,
        Some(1),
        "المجموعة.احذف(٥)",
        |i, a| {
            let s = i.this_set(a)?;
            let k = i.key(&arg(a, 0), a.at(0))?;
            let k = i.set_key(&s, k, a.at(0))?;
            if !s.data.borrow().contains(&k) {
                return Err(i.not_found(&arg(a, 0), "المجموعة", a.at(0)));
            }
            i.unlocked(&s.locks, "المجموعة", a.span)?;
            s.data.borrow_mut().shift_remove(&k);
            Ok(Value::Null)
        }
    ),
    method!(
        "امسح",
        0,
        Some(0),
        "المجموعة.امسح()",
        |i, a| {
            let s = i.this_set(a)?;
            i.unlocked(&s.locks, "المجموعة", a.span)?;
            let _old: KeySet = s.data.take();
            Ok(Value::Null)
        }
    ),
    method!(
        "انسخ",
        0,
        Some(0),
        "المجموعة.انسخ()",
        |i, a| {
            let copy = i.this_set(a)?.data.borrow().clone();
            Ok(Value::Set(Shared::new(copy)))
        }
    ),
    method!(
        "يحتوي",
        1,
        Some(1),
        "المجموعة.يحتوي(٥)",
        |i, a| {
            let found = i.contains(&a.this.base(), &arg(a, 0), a.span, a.at(0))?;
            Ok(Value::Bool(found))
        }
    ),
];
