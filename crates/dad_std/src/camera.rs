//! صفحة الكاميرا. المتصفح يفتح الكاميرا على كل الأنظمة، ويرسل الصورة إلى البرنامج.

use dad_macros::dad_module;

#[dad_module("_كاميرا")]
mod module {
    use dad_runtime::bridge::Cx;
    use dad_runtime::Eval;

    /// الصفحة، وفيها هذه الإعدادات (JSON).
    #[dad_function("_صفحة")]
    fn page(_cx: &mut Cx, #[ar("الإعدادات")] settings: String) -> Eval<String> {
        // داخل <script> لا تُغلق علامة العلامة نفسها.
        let settings = settings.replace('<', "\\u003c");
        Ok(include_str!("camera.html").replacen("__SETTINGS__", &settings, 1))
    }
}

pub use module::MODULE;
