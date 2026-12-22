use dad_macros::dad_module;

/// مولّد xoshiro256++. سريع وتوزيعه جيد، ولا يصلح للأسرار.
pub struct Random([u64; 4]);

impl Random {
    pub fn seeded(mut seed: u64) -> Self {
        // splitmix64 يوزع بتات البذرة على الحالة كلها.
        Random(std::array::from_fn(|_| {
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let z = (seed ^ (seed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }))
    }

    /// بذرة من النظام، تختلف في كل تشغيل.
    fn fresh() -> Self {
        Self::seeded(dad_host::seed())
    }

    pub fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// عدد من ٠ إلى `n` - ١، بلا انحياز لأي عدد.
    pub fn below(&mut self, n: u64) -> u64 {
        let zone = u64::MAX - u64::MAX % n;
        loop {
            let x = self.next();
            if x < zone {
                return x % n;
            }
        }
    }

    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[dad_module("_عشوائي")]
mod module {
    use super::Random;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Value};
    use std::cell::RefCell;

    thread_local! {
        static STATE: RefCell<Random> = RefCell::new(Random::fresh());
    }

    fn with<R>(f: impl FnOnce(&mut Random) -> R) -> R {
        STATE.with_borrow_mut(f)
    }

    /// يثبّت الأعداد التالية: البذرة نفسها تعطي الأعداد نفسها دائماً. مفيد للاختبارات.
    /// مثال: عشوائي.بذرة(٤٢) ← عدم
    #[dad_function("بذرة")]
    fn seed(_cx: &mut Cx, #[ar("البذرة")] n: i64) -> Eval<()> {
        STATE.set(Random::seeded(n as u64));
        Ok(())
    }

    /// عدد صحيح عشوائي من الأول إلى الثاني، ومنهما.
    /// ترجع: عدد صحيح
    /// الأخطاء: خطأ_قيمة إن كان الأول أكبر من الثاني
    /// مثال: عشوائي.عدد_بين(٣، ٣) ← ٣
    #[dad_function("عدد_بين")]
    fn between(
        cx: &mut Cx, #[ar("الأدنى")] lo: i64, #[ar("الأعلى")] hi: i64
    ) -> Eval<i64> {
        if lo > hi {
            return Err(cx
                .invalid(0, "الحد الأول أكبر من الثاني", "اكتب الأصغر أولاً")
                .into());
        }
        let width = hi.abs_diff(lo);
        let n = match width.checked_add(1) {
            Some(n) => with(|r| r.below(n)),
            None => with(Random::next),
        };
        Ok(lo.wrapping_add_unsigned(n))
    }

    /// عدد عشري عشوائي، من الأول إلى ما قبل الثاني.
    /// ترجع: عدد عشري
    /// مثال: عشوائي.عشري_بين()
    #[dad_function("عشري_بين")]
    fn uniform(
        _cx: &mut Cx,
        #[ar("الأدنى")]
        #[default(0.0)]
        lo: f64,
        #[ar("الأعلى")]
        #[default(1.0)]
        hi: f64,
    ) -> Eval<f64> {
        Ok(lo + (hi - lo) * with(Random::unit))
    }

    /// عنصر عشوائي من مجموعة.
    /// ترجع: أحد العناصر
    /// الأخطاء: خطأ_قيمة إن كانت فارغة
    /// مثال: عشوائي.اختر([٧]) ← ٧
    #[dad_function("اختر")]
    fn choose(cx: &mut Cx, #[ar("العناصر")] items: Value) -> Eval<Value> {
        let items = cx.collect(&items)?;
        if items.is_empty() {
            return Err(cx.invalid(0, "لا عناصر لنختار منها", "مجموعة فارغة").into());
        }
        Ok(items[with(|r| r.below(items.len() as u64)) as usize])
    }

    /// أول `count` أماكن تأخذ عناصر عشوائية من الكل.
    fn shuffle(items: &mut [Value], count: usize) {
        for i in 0..count.min(items.len()) {
            let j = i + with(|r| r.below((items.len() - i) as u64)) as usize;
            items.swap(i, j);
        }
    }

    /// يغيّر ترتيب عناصر القائمة نفسها عشوائياً.
    /// مثال: عشوائي.اخلط([١]) ← عدم
    #[dad_function("اخلط")]
    fn mix(cx: &mut Cx, #[ar("القائمة")] list: Value) -> Eval<()> {
        let Value::List(l) = list.base() else {
            return Err(cx.wrong(0, "قائمة. ولنسخة من غيرها: عشوائي.عينة(س، طول(س))"));
        };
        let mut items = l.data.borrow_mut();
        let n = items.len();
        shuffle(&mut items, n);
        Ok(())
    }

    /// عناصر عشوائية من أماكن مختلفة، فلا يتكرر مكان.
    /// ترجع: قائمة جديدة
    /// الأخطاء: خطأ_قيمة إن كان العدد سالباً أو أكبر من عدد العناصر
    /// مثال: عشوائي.عينة([٥، ٥]، ٢) ← [٥، ٥]
    #[dad_function("عينة")]
    fn sample(
        cx: &mut Cx,
        #[ar("العناصر")] items: Value,
        #[ar("العدد")] count: i64,
    ) -> Eval<Vec<Value>> {
        let mut items = cx.collect(&items)?;
        let n = usize::try_from(count).ok().filter(|n| *n <= items.len());
        let Some(n) = n else {
            let have = dad_span::eastern(items.len());
            return Err(cx
                .invalid(1, "عدد لا يصلح لهذه العينة", &format!("من ٠ إلى {have}"))
                .into());
        };
        shuffle(&mut items, n);
        items.truncate(n);
        Ok(items)
    }
}

pub use module::MODULE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_numbers_and_even_spread() {
        let (mut a, mut b) = (Random::seeded(1), Random::seeded(1));
        assert!((0..100).all(|_| a.next() == b.next()));
        let mut seen = [0; 6];
        for _ in 0..60_000 {
            seen[a.below(6) as usize] += 1;
        }
        assert!(seen.iter().all(|n| (9_500..10_500).contains(n)), "{seen:?}");
        assert!((0..1000).all(|_| (0.0..1.0).contains(&a.unit())));
    }
}
