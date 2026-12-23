//! أخطاء نظام التشغيل بالعربية، مع المسار الكامل.

use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_runtime::bridge::Cx;
use dad_runtime::Raise;
use std::io::{Error, ErrorKind};
use std::path::Path;

/// المجلد الذي يقع فيه المسار، كاملاً، لأن المستخدم قد لا يعرف من أين يعمل برنامجه.
fn place(path: &Path) -> String {
    let full = dad_host::fs::absolute(path).unwrap_or_else(|_| path.to_owned());
    let parent = full.parent().unwrap_or(&full);
    parent.display().to_string()
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// `verb` ما كنا نحاوله، مثل «قراءة».
pub fn failed(cx: &Cx, verb: &str, path: &Path, e: &Error) -> Box<Raise> {
    let (name, place) = (name(path), place(path));
    let made = |m: String, class| -> (Diagnostic, &'static str) {
        let d = cx.error(ErrorCode::FILE_ACTION, m, &format!("مشكلة في ال{verb}"));
        (d, class)
    };
    let (d, class) = match e.kind() {
        ErrorKind::NotFound => {
            let (d, class) = made(
                format!("«{name}» غير موجود في المجلد {place}"),
                "خطأ_ملف_غير_موجود",
            );
            let d = if dad_host::fs::is_dir(Path::new(&place)) {
                d.help("تأكد من الاسم ومن الامتداد. ولترى ما في المجلد: ملفات.قائمة_المجلد(\".\")")
            } else {
                d.help("المجلد نفسه غير موجود. أنشئه أولاً: ملفات.أنشئ_مجلد(...)")
            };
            (d, class)
        }
        // ويندوز يسمي قراءة المجلد كأنه ملف منعاً.
        ErrorKind::PermissionDenied if cfg!(windows) && dad_host::fs::is_dir(path) => {
            made(format!("«{name}» مجلد وليس ملفاً"), "خطأ_نظام")
        }
        ErrorKind::PermissionDenied => made(
            format!("لا صلاحية لـ{verb} «{name}» في المجلد {place}"),
            "خطأ_صلاحيات",
        ),
        ErrorKind::AlreadyExists => made(
            format!("«{name}» موجود من قبل في المجلد {place}"),
            "خطأ_نظام",
        ),
        ErrorKind::DirectoryNotEmpty => {
            let (d, class) = made(format!("المجلد «{name}» فيه ملفات، فلم يُحذف"), "خطأ_نظام");
            let help = "لحذفه بكل ما فيه: ملفات.احذف_مجلد(المسار، بمحتوياته = صح)";
            (d.help(help), class)
        }
        ErrorKind::IsADirectory => made(format!("«{name}» مجلد وليس ملفاً"), "خطأ_نظام"),
        ErrorKind::NotADirectory => made(format!("«{name}» ليس مجلداً"), "خطأ_نظام"),
        ErrorKind::StorageFull => made("امتلأ القرص".to_owned(), "خطأ_نظام"),
        _ if dad_host::fs::is_dir(path) => made(format!("«{name}» مجلد وليس ملفاً"), "خطأ_نظام"),
        _ => {
            let (d, class) = made(
                format!("مشكلة في {verb} «{name}» في المجلد {place}"),
                "خطأ_نظام",
            );
            (d.note(format!("السبب من نظام التشغيل: {e}")), class)
        }
    };
    let d = d.note(format!("المسار: {}", path.display()));
    Box::<Raise>::from(d).class(class)
}

/// ما لا يستطيع المتصفح إعطاءه. `what` مثل «الاستماع على منفذ».
pub fn needs_device(cx: &Cx, what: &str) -> Box<Raise> {
    let d = cx
        .error(
            ErrorCode::NOT_IN_BROWSER,
            format!("{what} لا يعمل في المتصفح"),
            "يحتاج جهازاً حقيقياً",
        )
        .help("ثبّت ضاد على جهازك وشغّل البرنامج منه");
    Box::<Raise>::from(d).class("خطأ_نظام")
}

/// محتوى ليس بالشكل المتوقع: ملف تالف، أو نص لا يُحلَّل.
pub fn bad_format(cx: &Cx, message: impl Into<String>, label: &str) -> Diagnostic {
    cx.error(ErrorCode::BAD_FORMAT, message, label)
}
