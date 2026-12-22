use dad_macros::dad_module;

#[dad_module("_وقت")]
mod module {
    use dad_host::time::{self, Instant};
    use dad_runtime::bridge::Cx;
    use dad_runtime::Eval;
    use std::time::Duration;

    /// الثواني منذ بداية عام ١٩٧٠ بتوقيت غرينتش. لقياس المدد استخدم العداد، فساعة الجهاز قد تتغير.
    /// ترجع: عدد عشري
    /// مثال: وقت.الآن()
    #[dad_function("الآن")]
    fn now(_cx: &mut Cx) -> Eval<f64> {
        Ok(time::wall())
    }

    /// عداد ثوانٍ دقيق لا يرجع إلى الوراء. الفرق بين قيمتين هو المدة بينهما.
    /// ترجع: عدد عشري
    /// مثال: وقت.العداد()
    #[dad_function("العداد")]
    fn counter(_cx: &mut Cx) -> Eval<f64> {
        Ok(time::counter())
    }

    /// يوقف البرنامج هذه المدة. داخل دالة غير متزامنة استخدم: انتظر متزامن.نم(ثوان).
    /// الأخطاء: خطأ_قيمة إن كانت المدة سالبة
    /// مثال: وقت.نم(٠) ← عدم
    #[dad_function("نم")]
    fn sleep(cx: &mut Cx, #[ar("الثواني")] seconds: f64) -> Eval<()> {
        let Ok(total) = Duration::try_from_secs_f64(seconds) else {
            return Err(cx
                .invalid(0, "مدة لا تصلح للنوم", "عدد ثوانٍ غير سالب")
                .into());
        };
        cx.rt.flush();
        let start = Instant::now();
        // على قطع قصيرة، حتى يستجيب لـ Ctrl+C.
        while let Some(left) = total.checked_sub(start.elapsed()).filter(|d| !d.is_zero()) {
            time::sleep(left.min(Duration::from_millis(50)));
            let at = cx.span();
            cx.rt.tick(at)?;
        }
        Ok(())
    }
}

pub use module::MODULE;
