use dad_macros::dad_module;

#[dad_module("_رياضيات")]
mod module {
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Raise, Value};
    use num_bigint::BigInt;
    use num_integer::Integer;
    use num_traits::{FromPrimitive, One, Signed, ToPrimitive, Zero};

    fn domain(cx: &Cx, why: &str) -> Box<Raise> {
        cx.invalid(0, why, "قيمة خارج المسموح").into()
    }

    /// الناتج، أو خطأ إن خرج عن مدى العشري.
    fn finite(cx: &Cx, v: f64) -> Eval<f64> {
        if v.is_finite() {
            return Ok(v);
        }
        Err(cx
            .error(ErrorCode::NUMBER_RANGE, "الناتج أكبر من أن يُمثَّل", "هنا")
            .into())
    }

    /// الجذر التربيعي.
    /// ترجع: عدد عشري
    /// الأخطاء: خطأ_قيمة إن كان العدد سالباً
    /// مثال: رياضيات.جذر(٩) ← ٣٫٠
    #[dad_function("جذر")]
    fn sqrt(cx: &mut Cx, #[ar("س")] x: f64) -> Eval<f64> {
        if x < 0.0 {
            return Err(domain(cx, "لا يوجد جذر حقيقي لعدد سالب"));
        }
        Ok(x.sqrt())
    }

    /// الدالة الأسية: ه مرفوعاً إلى القوة س. وللقوى العادية استخدم **.
    /// ترجع: عدد عشري
    /// الأخطاء: خطأ_فيضان إن كان الناتج أكبر من أن يُمثَّل
    /// مثال: رياضيات.أس(٠) ← ١٫٠
    #[dad_function("أس")]
    fn exp(cx: &mut Cx, #[ar("س")] x: f64) -> Eval<f64> {
        finite(cx, x.exp())
    }

    /// اللوغاريتم. بلا أساس هو الطبيعي، أي بالأساس ه.
    /// ترجع: عدد عشري
    /// الأخطاء: خطأ_قيمة إن كان العدد صفراً أو سالباً، أو الأساس غير موجب أو يساوي ١
    /// مثال: رياضيات.لو(١٠٠، ١٠) ← ٢٫٠
    #[dad_function("لو")]
    fn log(
        cx: &mut Cx,
        #[ar("س")] x: f64,
        #[ar("الأساس")]
        #[default(None)]
        base: Option<f64>,
    ) -> Eval<f64> {
        if x <= 0.0 {
            return Err(domain(cx, "اللوغاريتم للأعداد الموجبة فقط"));
        }
        let Some(base) = base else {
            return Ok(x.ln());
        };
        if base <= 0.0 || base == 1.0 {
            return Err(domain(cx, "أساس اللوغاريتم عدد موجب غير ١"));
        }
        Ok(match base {
            10.0 => x.log10(),
            2.0 => x.log2(),
            _ => x.ln() / base.ln(),
        })
    }

    /// جيب الزاوية، والزاوية بالراديان.
    /// ترجع: عدد عشري من -١ إلى ١
    /// مثال: رياضيات.جيب(٠) ← ٠٫٠
    #[dad_function("جيب")]
    fn sin(_cx: &mut Cx, #[ar("الزاوية")] x: f64) -> Eval<f64> {
        Ok(x.sin())
    }

    /// جيب تمام الزاوية، والزاوية بالراديان.
    /// ترجع: عدد عشري من -١ إلى ١
    /// مثال: رياضيات.جتا(٠) ← ١٫٠
    #[dad_function("جتا")]
    fn cos(_cx: &mut Cx, #[ar("الزاوية")] x: f64) -> Eval<f64> {
        Ok(x.cos())
    }

    /// ظل الزاوية، والزاوية بالراديان.
    /// ترجع: عدد عشري
    /// مثال: رياضيات.ظل(٠) ← ٠٫٠
    #[dad_function("ظل")]
    fn tan(_cx: &mut Cx, #[ar("الزاوية")] x: f64) -> Eval<f64> {
        Ok(x.tan())
    }

    /// الزاوية التي جيبها هذا العدد.
    /// ترجع: زاوية بالراديان
    /// الأخطاء: خطأ_قيمة إن لم يكن العدد من -١ إلى ١
    /// مثال: رياضيات.جيب_عكسي(٠) ← ٠٫٠
    #[dad_function("جيب_عكسي")]
    fn asin(cx: &mut Cx, #[ar("س")] x: f64) -> Eval<f64> {
        match x {
            -1.0..=1.0 => Ok(x.asin()),
            _ => Err(domain(cx, "الجيب عدد من -١ إلى ١")),
        }
    }

    /// الزاوية التي جيب تمامها هذا العدد.
    /// ترجع: زاوية بالراديان
    /// الأخطاء: خطأ_قيمة إن لم يكن العدد من -١ إلى ١
    /// مثال: رياضيات.جتا_عكسي(١) ← ٠٫٠
    #[dad_function("جتا_عكسي")]
    fn acos(cx: &mut Cx, #[ar("س")] x: f64) -> Eval<f64> {
        match x {
            -1.0..=1.0 => Ok(x.acos()),
            _ => Err(domain(cx, "جيب التمام عدد من -١ إلى ١")),
        }
    }

    /// الزاوية التي ظلها ص ÷ س. وبالقيمتين تعرف في أي ربع تقع النقطة (س، ص).
    /// ترجع: زاوية بالراديان
    /// مثال: رياضيات.ظل_عكسي(٠، ١) ← ٠٫٠
    #[dad_function("ظل_عكسي")]
    fn atan(
        _cx: &mut Cx,
        #[ar("ص")] y: f64,
        #[ar("س")]
        #[default(1.0)]
        x: f64,
    ) -> Eval<f64> {
        Ok(y.atan2(x))
    }

    /// يحوّل زاوية من الراديان إلى الدرجات.
    /// ترجع: عدد عشري
    /// مثال: رياضيات.إلى_درجات(٠) ← ٠٫٠
    #[dad_function("إلى_درجات")]
    fn degrees(_cx: &mut Cx, #[ar("الزاوية")] x: f64) -> Eval<f64> {
        Ok(x.to_degrees())
    }

    /// يحوّل زاوية من الدرجات إلى الراديان.
    /// ترجع: عدد عشري
    /// مثال: رياضيات.إلى_راديان(٠) ← ٠٫٠
    #[dad_function("إلى_راديان")]
    fn radians(_cx: &mut Cx, #[ar("الدرجات")] x: f64) -> Eval<f64> {
        Ok(x.to_radians())
    }

    /// طول وتر المثلث القائم الذي ضلعاه هذان العددان.
    /// ترجع: عدد عشري
    /// مثال: رياضيات.وتر(٣، ٤) ← ٥٫٠
    #[dad_function("وتر")]
    fn hypot(_cx: &mut Cx, #[ar("أ")] x: f64, #[ar("ب")] y: f64) -> Eval<f64> {
        Ok(x.hypot(y))
    }

    fn whole(cx: &Cx, v: Value, f: fn(f64) -> f64) -> Eval<Value> {
        match v {
            Value::Int(_) | Value::BigInt(_) => Ok(v),
            Value::Float(x) => Ok(dad_runtime::from_big(
                BigInt::from_f64(f(x)).unwrap_or_default(),
            )),
            _ => Err(cx.wrong(0, "عدد")),
        }
    }

    /// أصغر عدد صحيح لا يقل عن س.
    /// ترجع: عدد صحيح
    /// مثال: رياضيات.سقف(٢٫١) ← ٣
    #[dad_function("سقف")]
    fn ceil(cx: &mut Cx, #[ar("س")] x: Value) -> Eval<Value> {
        whole(cx, x, f64::ceil)
    }

    /// أكبر عدد صحيح لا يزيد عن س.
    /// ترجع: عدد صحيح
    /// مثال: رياضيات.أرضية(٢٫٩) ← ٢
    #[dad_function("أرضية")]
    fn floor(cx: &mut Cx, #[ar("س")] x: Value) -> Eval<Value> {
        whole(cx, x, f64::floor)
    }

    /// القاسم المشترك الأكبر: أكبر عدد يقسم كل الأعداد.
    /// ترجع: عدد صحيح غير سالب
    /// مثال: رياضيات.القاسم_المشترك(١٢، ١٨) ← ٦
    #[dad_function("القاسم_المشترك")]
    fn gcd(
        _cx: &mut Cx,
        #[ar("الأعداد")]
        #[rest]
        all: Vec<BigInt>,
    ) -> Eval<BigInt> {
        Ok(all.iter().fold(BigInt::zero(), |a, b| a.gcd(b)))
    }

    /// المضاعف المشترك الأصغر: أصغر عدد تقسمه كل الأعداد.
    /// ترجع: عدد صحيح غير سالب
    /// مثال: رياضيات.المضاعف_المشترك(٤، ٦) ← ١٢
    #[dad_function("المضاعف_المشترك")]
    fn lcm(
        _cx: &mut Cx,
        #[ar("الأعداد")]
        #[rest]
        all: Vec<BigInt>,
    ) -> Eval<BigInt> {
        if all.iter().any(Zero::is_zero) {
            return Ok(BigInt::zero());
        }
        Ok(all.iter().fold(BigInt::one(), |a, b| a.lcm(b).abs()))
    }

    /// عدد نحسب به جداءً طويلاً. الأكبر يحتاج وقتاً وذاكرة بلا فائدة.
    const MOST: u64 = 100_000;

    fn count(cx: &Cx, i: usize, n: &BigInt) -> Eval<u64> {
        match n.to_u64() {
            Some(n) if n <= MOST => Ok(n),
            _ => Err(cx
                .invalid(i, "العدد خارج المسموح", "من ٠ إلى ١٠٠٠٠٠")
                .into()),
        }
    }

    /// حاصل ضرب الأعداد من ١ إلى ن.
    /// ترجع: عدد صحيح
    /// الأخطاء: خطأ_قيمة إن كان العدد سالباً أو أكبر من ١٠٠٠٠٠
    /// مثال: رياضيات.مضروب(٥) ← ١٢٠
    #[dad_function("مضروب")]
    fn factorial(cx: &mut Cx, #[ar("ن")] n: BigInt) -> Eval<BigInt> {
        let n = count(cx, 0, &n)?;
        Ok(product(1, n))
    }

    /// جداء الأعداد من `lo` إلى `hi`. القسمة إلى نصفين أسرع كثيراً مع الأعداد الكبيرة.
    fn product(lo: u64, hi: u64) -> BigInt {
        if lo > hi {
            return BigInt::one();
        }
        if hi - lo < 16 {
            return (lo..=hi).map(BigInt::from).product();
        }
        let mid = lo + (hi - lo) / 2;
        product(lo, mid) * product(mid + 1, hi)
    }

    /// بكم طريقة نختار ك عناصر من ن، بلا ترتيب.
    /// ترجع: عدد صحيح
    /// الأخطاء: خطأ_قيمة إن كان أحد العددين سالباً أو أكبر من ١٠٠٠٠٠
    /// مثال: رياضيات.توافيق(٥، ٢) ← ١٠
    #[dad_function("توافيق")]
    fn combinations(cx: &mut Cx, #[ar("ن")] n: BigInt, #[ar("ك")] k: BigInt) -> Eval<BigInt> {
        let (n, k) = (count(cx, 0, &n)?, count(cx, 1, &k)?);
        if k > n {
            return Ok(BigInt::zero());
        }
        let k = k.min(n - k);
        Ok(product(n - k + 1, n) / product(1, k))
    }

    /// بكم طريقة نرتب ك عناصر من ن.
    /// ترجع: عدد صحيح
    /// الأخطاء: خطأ_قيمة إن كان أحد العددين سالباً أو أكبر من ١٠٠٠٠٠
    /// مثال: رياضيات.تباديل(٥، ٢) ← ٢٠
    #[dad_function("تباديل")]
    fn permutations(cx: &mut Cx, #[ar("ن")] n: BigInt, #[ar("ك")] k: BigInt) -> Eval<BigInt> {
        let (n, k) = (count(cx, 0, &n)?, count(cx, 1, &k)?);
        Ok(match k > n {
            true => BigInt::zero(),
            false => product(n - k + 1, n),
        })
    }

    /// الجزء الصحيح من الجذر التربيعي، بلا تقريب مهما كبر العدد.
    /// ترجع: عدد صحيح
    /// الأخطاء: خطأ_قيمة إن كان العدد سالباً
    /// مثال: رياضيات.جذر_صحيح(١٧) ← ٤
    #[dad_function("جذر_صحيح")]
    fn isqrt(cx: &mut Cx, #[ar("ن")] n: BigInt) -> Eval<BigInt> {
        if n.is_negative() {
            return Err(domain(cx, "لا يوجد جذر حقيقي لعدد سالب"));
        }
        Ok(n.sqrt())
    }
}

pub use module::MODULE;
