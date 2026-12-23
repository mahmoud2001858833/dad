use dad_macros::dad_module;

#[dad_module("_مسار")]
mod module {
    use crate::os;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, PathArg};
    use dad_runtime::Eval;
    use std::path::{Component, Path, PathBuf};

    /// بشرطة / على كل الأنظمة: ويندوز يفهمها، فالبرنامج يطبع الشيء نفسه أينما عمل.
    fn text(p: &Path) -> String {
        let text = p.to_string_lossy().into_owned();
        match cfg!(windows) && !text.starts_with(r"\\?\") {
            true => text.replace('\\', "/"),
            false => text,
        }
    }

    /// يضيف جزءاً إلى المسار.
    #[dad_function("_اربط")]
    fn join(
        _cx: &mut Cx, #[ar("الأول")] a: PathArg, #[ar("الثاني")] b: PathArg
    ) -> Eval<String> {
        Ok(text(&a.0.join(b.0)))
    }

    /// الاسم، والاسم بلا امتداد، والامتداد، والأب.
    #[dad_function("_فكك")]
    fn split(
        _cx: &mut Cx, #[ar("المسار")] p: PathArg
    ) -> Eval<(String, String, String, String)> {
        let part = |s: Option<&std::ffi::OsStr>| {
            s.map_or(String::new(), |s| s.to_string_lossy().into_owned())
        };
        let ext = part(p.0.extension());
        let ext = if ext.is_empty() {
            ext
        } else {
            format!(".{ext}")
        };
        let parent = match p.0.parent() {
            Some(x) if x == Path::new("") => ".".to_owned(),
            Some(x) => text(x),
            None => text(&p.0),
        };
        Ok((part(p.0.file_name()), part(p.0.file_stem()), ext, parent))
    }

    /// أجزاء المسار بالترتيب.
    #[dad_function("_أجزاء")]
    fn parts(_cx: &mut Cx, #[ar("المسار")] p: PathArg) -> Eval<Vec<String>> {
        let part = |c: Component| c.as_os_str().to_string_lossy().into_owned();
        Ok(p.0.components().map(part).collect())
    }

    /// المسار الكامل من جذر القرص، بلا . أو ..
    #[dad_function("_مطلق")]
    fn absolute(cx: &mut Cx, #[ar("المسار")] p: PathArg) -> Eval<String> {
        let full = dad_host::fs::absolute(&p.0).map_err(|e| os::failed(cx, "قراءة", &p.0, &e))?;
        let mut out = PathBuf::new();
        for c in full.components() {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                c => out.push(c),
            }
        }
        Ok(text(&out))
    }

    /// هل يبدأ المسار من جذر القرص؟
    #[dad_function("_هل_مطلق")]
    fn is_absolute(_cx: &mut Cx, #[ar("المسار")] p: PathArg) -> Eval<bool> {
        Ok(p.0.is_absolute())
    }

    /// المجلد الذي يعمل منه البرنامج.
    #[dad_function("_الحالي")]
    fn current(cx: &mut Cx) -> Eval<String> {
        let here = dad_host::env::current_dir();
        Ok(text(&here.map_err(|e| {
            os::failed(cx, "قراءة", Path::new("."), &e)
        })?))
    }

    /// مجلد المستخدم.
    #[dad_function("_البيت")]
    fn home(cx: &mut Cx) -> Eval<String> {
        match dad_host::env::home_dir().filter(|p| !p.as_os_str().is_empty()) {
            Some(p) => Ok(text(&p)),
            None => Err(cx
                .error(
                    ErrorCode::FILE_ACTION,
                    "لا يُعرف مجلد المستخدم على هذا الجهاز",
                    "هنا",
                )
                .into()),
        }
    }

    /// مجلد الملفات المؤقتة.
    #[dad_function("_المؤقت")]
    fn temp(_cx: &mut Cx) -> Eval<String> {
        Ok(text(&dad_host::env::temp_dir()))
    }
}

pub use module::MODULE;
