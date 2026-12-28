use dad_macros::dad_module;

/// البرنامج والجهاز الذي يعمل عليه: المعاملات، والبيئة، وتشغيل الأوامر.
#[dad_module("نظام")]
mod module {
    use crate::os;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, PathArg};
    use dad_runtime::{Eval, Raise, Runtime, Value};
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    thread_local! {
        /// ما غيّره البرنامج من متغيرات البيئة. لا نغيّر بيئة العملية نفسها، فهي مشتركة مع كل
        /// الخيوط. الأوامر التي يشغّلها البرنامج ترى التغيير.
        static CHANGED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    }

    /// ما غيّره البرنامج، لكل عملية يشغّلها.
    pub fn changed() -> BTreeMap<String, String> {
        CHANGED.with_borrow(Clone::clone)
    }

    pub fn env_var(name: &str) -> Option<String> {
        CHANGED
            .with_borrow(|c| c.get(name).cloned())
            .or_else(|| dad_host::env::var(name))
    }

    /// ما كُتب بعد اسم الملف في الأمر.
    #[dad_value("معاملات")]
    fn args(rt: &mut Runtime) -> Value {
        Value::list(rt.args.iter().map(|a| Value::text(&**a)).collect())
    }

    /// إصدار ضاد.
    #[dad_value("الإصدار")]
    fn version(_rt: &mut Runtime) -> Value {
        Value::text(env!("CARGO_PKG_VERSION"))
    }

    /// اسم نظام التشغيل: ماك أو لينكس أو ويندوز.
    #[dad_value("المنصة")]
    fn platform(_rt: &mut Runtime) -> Value {
        Value::text(match dad_host::env::os() {
            "macos" => "ماك",
            "linux" => "لينكس",
            "windows" => "ويندوز",
            other => other,
        })
    }

    /// حال الكومة: حجمها بالبايت، وعدد كائناتها، وكم مرة جُمعت.
    /// ترجع: قاموس فيه الحجم والكائنات ومرات_الجمع
    /// مثال: نظام.ذاكرة()
    #[dad_function("ذاكرة")]
    fn memory(cx: &mut Cx) -> Eval<Value> {
        let s = cx.rt.heap.stats();
        cx.dict(vec![
            ("الحجم", Value::Int(s.bytes as i64)),
            ("الكائنات", Value::Int(s.objects as i64)),
            ("مرات_الجمع", Value::Int(i64::from(s.collections))),
        ])
    }

    /// يجمع المهملات الآن.
    /// مثال: نظام.اجمع() ← عدم
    #[dad_function("اجمع")]
    fn collect(cx: &mut Cx) -> Eval<()> {
        cx.rt.heap.request();
        Ok(())
    }

    /// يكتب سطراً على مخرج الأخطاء، فلا يختلط بناتج البرنامج إن وُجّه إلى ملف.
    /// مثال: نظام.اطبع_خطأ("اقترب امتلاء القرص") ← عدم
    #[dad_function("اطبع_خطأ")]
    fn warn(cx: &mut Cx, #[ar("النص")] text: String) -> Eval<()> {
        cx.rt.flush();
        dad_host::error(&format!("{text}\n"));
        Ok(())
    }

    /// قيمة متغير من بيئة التشغيل.
    /// ترجع: نص، أو القيمة الافتراضية إن لم يوجد
    /// مثال: نظام.متغير_بيئة("لا_يوجد"، "بديل") ← "بديل"
    #[dad_function("متغير_بيئة")]
    fn env(
        cx: &mut Cx,
        #[ar("الاسم")] name: String,
        #[ar("الافتراضي")]
        #[default(Value::Null)]
        other: Value,
    ) -> Eval<Value> {
        let _ = cx;
        let found = match name.is_empty() || name.contains(['=', '\0']) {
            true => None,
            false => env_var(&name),
        };
        Ok(found.map_or(other, Value::text))
    }

    /// يضع متغير بيئة يراه البرنامج والأوامر التي يشغّلها.
    /// الأخطاء: خطأ_قيمة إن كان الاسم فارغاً أو فيه =
    /// مثال: نظام.ضع_متغير_بيئة("اللغة"، "ضاد") ← عدم
    #[dad_function("ضع_متغير_بيئة")]
    fn set_env(
        cx: &mut Cx, #[ar("الاسم")] name: String, #[ar("القيمة")] value: String
    ) -> Eval<()> {
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return Err(cx
                .invalid(0, "اسم متغير البيئة لا يصلح", "لا يكون فارغاً ولا فيه =")
                .into());
        }
        CHANGED.with_borrow_mut(|c| c.insert(name, value));
        Ok(())
    }

    /// كل متغيرات البيئة.
    /// ترجع: قاموس من الأسماء إلى القيم
    /// مثال: نظام.متغيرات_البيئة()
    #[dad_function("متغيرات_البيئة")]
    fn all_env(cx: &mut Cx) -> Eval<Value> {
        let mut all: BTreeMap<String, String> = dad_host::env::vars().into_iter().collect();
        CHANGED.with_borrow(|c| all.extend(c.clone()));
        let pairs = all
            .iter()
            .map(|(k, v)| (k.as_str(), Value::text(v.as_str())));
        cx.dict(pairs.collect())
    }

    /// عدد أنوية المعالج التي يستطيع البرنامج استعمالها.
    /// ترجع: عدد صحيح
    /// مثال: نظام.عدد_الأنوية()
    #[dad_function("عدد_الأنوية")]
    pub fn cores(_cx: &mut Cx) -> Eval<usize> {
        if dad_host::IN_BROWSER {
            return Ok(1);
        }
        Ok(std::thread::available_parallelism().map_or(1, Into::into))
    }

    /// أين برنامج dad الذي يشغّل هذا البرنامج، لتشغّل به برنامج ضاد آخر، معزولاً مثلاً.
    /// ترجع: مسار كامل
    /// مثال: نظام.شغّل_أمر([نظام.مسار_ضاد()، "run"، "-c"، "اطبع(٥)"])["الناتج"] ← "٥\n"
    #[dad_function("مسار_ضاد")]
    fn dad_path(cx: &mut Cx) -> Eval<String> {
        os::needs_real(cx, "معرفة مسار dad")?;
        let path = dad_host::env::program()
            .map_err(|e| os::failed(cx, "معرفة مسار", std::path::Path::new("dad"), &e))?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// يغيّر المجلد الذي تبدأ منه المسارات.
    /// الأخطاء: خطأ_ملف_غير_موجود إن لم يوجد المجلد
    /// مثال: نظام.غيّر_المجلد(".") ← عدم
    #[dad_function("غيّر_المجلد")]
    fn chdir(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<()> {
        dad_host::env::set_current_dir(&path.0).map_err(|e| os::failed(cx, "دخول", &path.0, &e))
    }

    /// ينهي البرنامج. مثل «اخرج» المدمجة.
    /// الأخطاء: خروج_النظام دائماً، وبه يتوقف البرنامج
    /// مثال: نظام.اخرج(١)
    #[dad_function("اخرج")]
    fn exit(
        cx: &mut Cx,
        #[ar("الرمز")]
        #[default(0)]
        code: i64,
    ) -> Eval<()> {
        if !(0..=255).contains(&code) {
            return Err(cx.wrong(0, "عدد صحيح من ٠ إلى ٢٥٥"));
        }
        let d = cx.error(ErrorCode::USER_ERROR, "طلب البرنامج الخروج", "هنا");
        Err(Box::<Raise>::from(d)
            .class("خروج_النظام")
            .with("الرمز", Value::Int(code)))
    }

    /// يشغّل أمراً وينتظر نهايته. المعاملات تصل كما هي بلا طرفية وسيطة، فلا خطر من محارف خاصة فيها.
    /// المعاملات:
    ///   الأمر: قائمة أولها اسم البرنامج، ثم معاملاته
    ///   الإدخال: نص يُكتب للأمر
    /// ترجع: قاموس فيه الرمز (٠ عند النجاح) والناتج والأخطاء
    /// الأخطاء: خطأ_ملف_غير_موجود إن لم يوجد البرنامج
    /// مثال: نظام.شغّل_أمر(["git"، "status"])
    #[dad_function("شغّل_أمر")]
    fn run(
        cx: &mut Cx,
        #[ar("الأمر")] command: Vec<String>,
        #[ar("الإدخال")]
        #[default("")]
        input: String,
    ) -> Eval<Value> {
        use std::process::{Command, Stdio};
        os::needs_real(cx, "تشغيل أمر آخر")?;
        let Some((program, args)) = command.split_first() else {
            return Err(cx
                .invalid(0, "الأمر قائمة فارغة", "ينقص اسم البرنامج")
                .into());
        };
        let child = Command::new(program)
            .args(args)
            .envs(changed())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let failed = |cx: &Cx, e: &std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => {
                let d = cx.error(
                    ErrorCode::FILE_ACTION,
                    format!("لم أجد البرنامج «{program}»"),
                    "تعذر تشغيل الأمر",
                );
                Box::<Raise>::from(d.help("اكتب اسم البرنامج وحده في أول القائمة، ومعاملاته بعده"))
                    .class("خطأ_ملف_غير_موجود")
            }
            _ => os::failed(cx, "تشغيل", std::path::Path::new(program), e),
        };
        let mut child = child.map_err(|e| failed(cx, &e))?;
        let writer = child.stdin.take().map(|mut pipe| {
            // في خيط آخر، حتى لا ينتظر كل منا الآخر إن كان الناتج كبيراً.
            std::thread::spawn(move || std::io::Write::write_all(&mut pipe, input.as_bytes()))
        });
        let done = child.wait_with_output().map_err(|e| failed(cx, &e))?;
        if let Some(w) = writer {
            // أمر لا يقرأ الإدخال يغلقه، وهذا مقبول.
            let _ = w.join();
        }
        let text = |b: &[u8]| Value::text(String::from_utf8_lossy(b).into_owned());
        cx.dict(vec![
            ("الرمز", Value::Int(done.status.code().unwrap_or(-1).into())),
            ("الناتج", text(&done.stdout)),
            ("الأخطاء", text(&done.stderr)),
        ])
    }
}

pub use module::{changed, env_var, MODULE};
