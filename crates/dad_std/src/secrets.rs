use dad_macros::dad_module;

#[dad_module("_أمان")]
mod module {
    use crate::os;
    use dad_runtime::bridge::{Cx, Raw, TextOrRaw};
    use dad_runtime::{Eval, Value};

    #[cfg(not(web))]
    use super::real;

    const HASH: &str = "حفظ كلمات السر";
    const RANDOM: &str = "توليد الأسرار";

    /// بايتات لا يستطيع أحد توقعها، من نظام التشغيل. لما يجب أن يبقى سراً، لا للألعاب.
    /// المعاملات:
    ///   العدد: كم بايتاً، من ١ إلى ٦٥٥٣٦
    /// ترجع: بايتات
    /// مثال: طول(أمان.بايتات_سرية(١٦)) ← ١٦
    #[dad_function("بايتات_سرية")]
    fn random(cx: &mut Cx, #[ar("العدد")] count: i64) -> Eval<Raw> {
        os::has_device(cx, RANDOM)?;
        #[cfg(web)]
        let made = {
            let _ = count;
            Ok(Raw(vec![]))
        };
        #[cfg(not(web))]
        let made = real::random(cx, count);
        made
    }

    /// يقارن سرّين في وقت لا يدل على موضع الاختلاف. المقارنة بـ == تتوقف عند أول حرف مختلف، فيعرف من يقيس الوقت السر حرفاً حرفاً.
    /// المعاملات:
    ///   الأول: نص أو بايتات
    ///   الثاني: نص أو بايتات
    /// ترجع: صح إن تساويا
    /// مثال: أمان.متساويان("رمز"، "رمز") ← صح
    #[dad_function("متساويان")]
    fn same(
        cx: &mut Cx, #[ar("الأول")] a: TextOrRaw, #[ar("الثاني")] b: TextOrRaw
    ) -> Eval<bool> {
        os::has_device(cx, "مقارنة الأسرار")?;
        #[cfg(web)]
        let same = a.0 == b.0;
        #[cfg(not(web))]
        let same = bool::from(subtle::ConstantTimeEq::ct_eq(&*a.0, &*b.0));
        Ok(same)
    }

    /// بصمة كلمة السر. إن كان `later` رجع رقم حدث يقع حين تجهز.
    #[dad_function("_بصمة")]
    fn hash(
        cx: &mut Cx, #[ar("الكلمة")] word: String, #[ar("لاحقا")] later: bool
    ) -> Eval<Value> {
        os::has_device(cx, HASH)?;
        #[cfg(web)]
        let made = {
            let _ = (word, later);
            Ok(Value::Null)
        };
        #[cfg(not(web))]
        let made = real::hash(cx, word, later);
        made
    }

    /// هل تطابق الكلمة البصمة؟ و`later` كما في «_بصمة».
    #[dad_function("_تطابق")]
    fn matches(
        cx: &mut Cx,
        #[ar("الكلمة")] word: String,
        #[ar("البصمة")] stored: Option<String>,
        #[ar("لاحقا")] later: bool,
    ) -> Eval<Value> {
        os::has_device(cx, HASH)?;
        #[cfg(web)]
        let made = {
            let _ = (word, stored, later);
            Ok(Value::Null)
        };
        #[cfg(not(web))]
        let made = real::matches(cx, word, stored, later);
        made
    }

    /// هل حُسبت البصمة بطريقة أضعف من المستعملة اليوم؟ عندها احسبها من جديد حين يدخل صاحبها بنجاح.
    /// المعاملات:
    ///   البصمة: ما أرجعته «بصمة_كلمة_سر»
    /// ترجع: صح أو خطأ
    /// الأخطاء: خطأ_قيمة إن لم تكن بصمة
    /// مثال: أمان.هل_بصمة_قديمة(أمان.بصمة_كلمة_سر("سر")) ← خطأ
    #[dad_function("هل_بصمة_قديمة")]
    fn is_weak(cx: &mut Cx, #[ar("البصمة")] stored: String) -> Eval<bool> {
        os::has_device(cx, HASH)?;
        #[cfg(web)]
        let weak = {
            let _ = stored;
            Ok(false)
        };
        #[cfg(not(web))]
        let weak = crate::password::is_weak(&stored).ok_or_else(|| real::not_a_hash(cx));
        weak
    }
}

pub use module::MODULE;

#[cfg(not(web))]
mod real {
    use crate::background::{self, Finish};
    use crate::os;
    use crate::password;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, Raw};
    use dad_runtime::{Eval, Raise, Value};

    fn no_random(cx: &Cx) -> Box<Raise> {
        let m = "لم يعطِ الجهاز أرقاماً عشوائية آمنة، أو لم تكفِ الذاكرة";
        let d = cx.error(ErrorCode::FILE_ACTION, m, "تعذر هنا");
        d.into()
    }

    pub fn random(cx: &mut Cx, count: i64) -> Eval<Raw> {
        let Some(count) = usize::try_from(count)
            .ok()
            .filter(|n| (1..=65536).contains(n))
        else {
            return Err(cx.invalid(0, "العدد من ١ إلى ٦٥٥٣٦", "هنا").into());
        };
        let mut out = vec![0; count];
        getrandom::fill(&mut out).map_err(|_| no_random(cx))?;
        Ok(Raw(out))
    }

    pub fn not_a_hash(cx: &Cx) -> Box<Raise> {
        os::bad_format(cx, "هذه ليست بصمة كلمة سر", "هنا")
            .help("المحفوظ هو ناتج أمان.بصمة_كلمة_سر(...) كما هو. ولا تحفظ كلمة السر نفسها أبداً")
            .into()
    }

    /// العمل في خيط آخر. ننتظره هنا، أو نرجع رقم حدثه.
    fn done<T: Send + 'static>(
        cx: &mut Cx,
        later: bool,
        work: impl FnOnce() -> T + Send + 'static,
        finish: impl FnOnce(&mut Cx, T) -> Eval<Value> + Send + 'static,
    ) -> Eval<Value> {
        if later {
            let id = background::start(move |_| {
                let got = work();
                Box::new(move |cx: &mut Cx| finish(cx, got)) as Finish
            });
            return Ok(Value::Int(id));
        }
        let got = background::run(cx, work)?;
        finish(cx, got)
    }

    pub fn hash(cx: &mut Cx, word: String, later: bool) -> Eval<Value> {
        if word.is_empty() || word.len() > password::LONGEST {
            let m = "كلمة السر فارغة، أو أطول من ٤٠٩٦ بايتاً";
            return Err(cx.invalid(0, m, "هنا").into());
        }
        done(
            cx,
            later,
            move || password::hash(&word),
            |cx, got| got.map(Value::text).ok_or_else(|| no_random(cx)),
        )
    }

    pub fn matches(cx: &mut Cx, word: String, stored: Option<String>, later: bool) -> Eval<Value> {
        done(
            cx,
            later,
            move || password::matches(&word, stored.as_deref()),
            |cx, got| got.map(Value::Bool).ok_or_else(|| not_a_hash(cx)),
        )
    }
}
