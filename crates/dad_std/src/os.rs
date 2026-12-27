//! أخطاء نظام التشغيل بالعربية، مع المسار الكامل.

use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_runtime::bridge::Cx;
use dad_runtime::{Eval, Raise};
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
    if dad_host::jail::refused(e) {
        return match e.kind() {
            ErrorKind::StorageFull => forbidden(
                cx,
                "كتابة كل هذه البيانات",
                "لا يكتب البرنامج المعزول أكثر من ١٦ ميجابايت",
            ),
            _ => forbidden(cx, &format!("الوصول إلى «{name}»"), FILES),
        };
    }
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

const FILES: &str = "ما لم يُسمح به من الملفات ممنوع. من يشغّل البرنامج يسمح بمجلد: --allow-read للقراءة، و--allow-write للكتابة أيضاً";
const NEVER: &str = "هذا لا يُسمح به في الوضع المعزول أبداً، لأن ما يبدأ خارجه لا يخضع له";

/// ما يحتاج الجهاز كله: لا يعطيه المتصفح ولا الوضع المعزول. `what` مثل «الاستماع على منفذ».
pub fn needs_real(cx: &Cx, what: &str) -> Eval<()> {
    has_device(cx, what)?;
    match dad_host::jail::locked() {
        true => Err(forbidden(cx, what, NEVER)),
        false => Ok(()),
    }
}

/// قاعدة البيانات في ملف. SQLite تفتح ملفاتها بنفسها، فلا يصل إليها إذن المجلد.
pub fn may_keep_database(cx: &Cx) -> Eval<()> {
    if !dad_host::jail::locked() {
        return Ok(());
    }
    let d = cx
        .error(
            ErrorCode::SANDBOX,
            "فتح قاعدة بيانات في ملف ممنوع في الوضع المعزول",
            "لا يُسمح به هنا",
        )
        .help("لقاعدة مؤقتة: قاعدة_بيانات.في_الذاكرة()");
    Err(Box::<Raise>::from(d).class("خطأ_صلاحيات"))
}

/// ما لا يعطيه المتصفح.
pub fn has_device(cx: &Cx, what: &str) -> Eval<()> {
    match dad_host::IN_BROWSER {
        true => Err(needs_device(cx, what)),
        false => Ok(()),
    }
}

/// هل يسمح الوضع المعزول بهذا الجهاز؟
pub fn may_connect(cx: &Cx, host: &str, port: u16) -> Eval<()> {
    if dad_host::jail::may_connect(host, port) {
        return Ok(());
    }
    Err(forbidden(
        cx,
        &format!("الاتصال بـ «{host}»"),
        "من يشغّل البرنامج يسمح بجهاز باسمه: --allow-net=example.com",
    ))
}

/// `help` لمن شغّل البرنامج بـ `--sandbox`. حل الطالب في `dad grade` لا خيارات له.
fn forbidden(cx: &Cx, what: &str, help: &str) -> Box<Raise> {
    let help = match dad_host::jail::by_options() {
        true => help,
        false => "في هذا الوضع يستعمل البرنامج ملفات مجلده فقط، وما يكتبه فيها محدود، بلا شبكة ولا برامج أخرى",
    };
    let message = format!("{what} ممنوع في الوضع المعزول");
    let d = cx
        .error(ErrorCode::SANDBOX, message, "لا يُسمح به هنا")
        .help(help);
    Box::<Raise>::from(d).class("خطأ_صلاحيات")
}

fn needs_device(cx: &Cx, what: &str) -> Box<Raise> {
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
