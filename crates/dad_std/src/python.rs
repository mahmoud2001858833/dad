//! الجسر إلى بايثون: إيجادها على الجهاز، وتشغيلها، ودوال الوحدة «بايثون».
//!
//! بايثون عملية منفصلة لا مكتبة مربوطة بنا، فيعمل `dad` على جهاز ليست فيه. الأسباب في
//! docs/DECISIONS/0020-python.md، والحديث معها في `link`.

pub use crate::link::frame;
use crate::link::{Link, Load};
use crate::{os, system};
use dad_diagnostics::ErrorCode;
use dad_macros::dad_module;
use dad_runtime::bridge::Cx;
use dad_runtime::{Eval, Raise, Runtime};
use dad_span::Span;
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

const SCRIPT: &str = include_str!("../../../python/dad/__init__.py");
/// أول ما تنفذه بايثون: يقرأ الشيفرة الحقيقية من الأنبوب. يعمل ولو كانت قديمة، ليخبرنا بذلك.
const BOOT: &str = "\
import os, sys
if sys.version_info < (3, 8): os._exit(38)
if os.name == 'nt':
    import msvcrt
    msvcrt.setmode(0, os.O_BINARY)
def _read(n):
    b = b''
    while len(b) < n:
        c = os.read(0, n - len(b))
        if not c: os._exit(1)
        b += c
    return b
def _text():
    return _read(int.from_bytes(_read(4), 'little')).decode('utf-8')
_dad = sys.modules['dad'] = type(sys)('dad')
exec(compile(_text(), '<dad>', 'exec'), _dad.__dict__)
_folder = _text()
for _name in ('os', 'sys', 'msvcrt', '_read', '_text', '_folder', '_name'):
    if _name == '_folder': _dad._folder = _folder
    globals().pop(_name, None)
globals().pop('_dad')._child()
";
const TOO_OLD: i32 = 38;

thread_local! {
    /// التي تعمل مع وقت التشغيل الحالي في هذا الخيط.
    static CURRENT: RefCell<Option<Rc<Link>>> = const { RefCell::new(None) };
}

/// بيئة بايثون الخاصة بمشروع، ويجهزها `dad install` من قسم `[بايثون]`.
pub const PYTHON_ENV: &str = ".dad/python-env";

/// برنامج بايثون داخل بيئة.
pub fn project_python(env: &Path) -> PathBuf {
    match cfg!(windows) {
        true => env.join("Scripts").join("python.exe"),
        false => env.join("bin").join("python"),
    }
}

/// أين نبحث، بالترتيب. بيئة المشروع، ثم ما حدده المستخدم، وكل منهما إن وُجد فهو وحده.
fn candidates(folder: &str) -> Vec<(String, Vec<&'static str>)> {
    let set = |name| system::env_var(name).filter(|v| !v.trim().is_empty());
    if let Some(root) = dad_loader::project_root(Path::new(folder)) {
        let own = project_python(&root.join(PYTHON_ENV));
        if dad_host::fs::present(&own) {
            return vec![(own.display().to_string(), vec![])];
        }
    }
    if let Some(p) = set("DAD_PYTHON") {
        return vec![(p, vec![])];
    }
    let mut all = vec![];
    if let Some(v) = set("VIRTUAL_ENV") {
        all.push((project_python(Path::new(&v)).display().to_string(), vec![]));
    }
    all.push(("python3".to_owned(), vec![]));
    all.push(("python".to_owned(), vec![]));
    if cfg!(windows) {
        all.push(("py".to_owned(), vec!["-3"]));
    }
    all
}

/// مجلد البرنامج، فتجد بايثون الملفات التي بجانبه.
fn folder(rt: &Runtime) -> String {
    let name = &rt.sm.file(dad_span::FileId(0)).name;
    let parent = match name.starts_with('<') {
        true => None,
        false => Path::new(name).parent().map(Path::to_owned),
    };
    let parent = parent.unwrap_or_default();
    let full = dad_host::fs::absolute(
        &dad_host::env::current_dir()
            .unwrap_or_default()
            .join(parent),
    );
    full.map_or(String::new(), |p| p.display().to_string())
}

fn try_start(cx: &mut Cx, program: &str, args: &[&str]) -> Eval<Result<Link, String>> {
    let made = Command::new(program)
        .args(args)
        .args(["-c", BOOT])
        .envs(system::changed())
        // رسائل الأخطاء العربية على ويندوز.
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let mut child = match made {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Err("غير موجود".to_owned()))
        }
        Err(e) => return Ok(Err(format!("تعذر تشغيله: {e}"))),
    };
    let (Some(mut out), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Ok(Err("تعذر تشغيله".to_owned()));
    };
    let folder = folder(cx.rt);
    let mut first = vec![];
    for text in [SCRIPT, &folder] {
        first.extend((text.len() as u32).to_le_bytes());
        first.extend(text.as_bytes());
    }
    // إن انتهت العملية قبل أن تقرأ، عرفنا ذلك من انتظار أول رسالة.
    let _ = out.write_all(&first).and_then(|()| out.flush());
    let link = Link::new(out, from, Some(child), None);
    let at = cx.span();
    Ok(match link.hello(cx.rt, at)? {
        Some(_) => Ok(link),
        None => Err(match link.ended() {
            Some(TOO_OLD) => "أقدم من 3.8".to_owned(),
            Some(c) => format!("توقف فوراً برمز {c}"),
            None => "توقف فوراً".to_owned(),
        }),
    })
}

/// الجسر، بعد تشغيل بايثون إن لم تكن تعمل.
fn link(cx: &mut Cx) -> Eval<Rc<Link>> {
    os::needs_real(cx, "تشغيل بايثون")?;
    if cx.rt.foreign.is_some() {
        if let Some(link) = CURRENT.with_borrow(|c| c.clone()) {
            return Ok(link);
        }
    }
    cx.rt.flush();
    let mut tried = vec![];
    for (program, args) in candidates(&folder(cx.rt)) {
        match try_start(cx, &program, &args)? {
            Ok(link) => {
                let link = Rc::new(link);
                attach(cx.rt, link.clone());
                return Ok(link);
            }
            Err(why) => tried.push(format!("{program}: {why}")),
        }
    }
    let chosen = system::env_var("DAD_PYTHON").is_some_and(|v| !v.trim().is_empty());
    let d = match chosen {
        true => cx
            .error(
                ErrorCode::NO_PYTHON,
                "بايثون التي في DAD_PYTHON لا تعمل",
                "هنا يحتاجها البرنامج",
            )
            .help("صحّح المسار في متغير البيئة DAD_PYTHON، أو احذفه لتبحث ضاد وحدها"),
        false => cx
            .error(
                ErrorCode::NO_PYTHON,
                "لم أجد بايثون على هذا الجهاز",
                "هنا يحتاجها البرنامج",
            )
            .help("ثبّت بايثون 3.8 أو أحدث من python.org، ثم افتح طرفية جديدة")
            .help("إن كانت مثبتة في مكان آخر، فضع مسارها في متغير البيئة DAD_PYTHON"),
    };
    let d = d.note(format!("جُرّب: {}", tried.join("، ")));
    Err(Box::<Raise>::from(d))
}

fn attach(rt: &mut Runtime, link: Rc<Link>) {
    rt.foreign = Some(link.clone());
    CURRENT.with_borrow_mut(|c| *c = Some(link));
}

/// بايثون هي التي شغّلتنا: ننفذ ما تطلبه حتى تغلق الأنبوب. والوحدة «بايثون» تتحدث معها هي.
pub fn serve(rt: &mut Runtime, at: Span, load: Load) {
    let link = Link::new(std::io::stdout(), std::io::stdin(), None, Some(load));
    let link = Rc::new(link);
    attach(rt, link.clone());
    link.serve(rt, at);
}

#[dad_module("_بايثون")]
mod module {
    use super::link;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{is_foreign, Eval, Value};

    fn ask(cx: &mut Cx, what: &str, values: &[Value]) -> Eval<Value> {
        link(cx)?;
        let at = cx.span();
        cx.rt.ask(what, values, at)
    }

    /// يستورد مكتبة من بايثون. أول استعمال يشغّل بايثون، وتبقى تعمل حتى نهاية البرنامج.
    /// المعاملات:
    ///   الاسم: كما يُكتب بعد import، مثل "math" أو "os.path"
    /// ترجع: كائن_بايثون، ودوال المكتبة بعد النقطة
    /// الأخطاء: خطأ_استيراد إن لم توجد بايثون على الجهاز، وخطأ_بايثون إن لم توجد المكتبة
    /// مثال: بايثون.وحدة("math").sqrt(١٦)
    #[dad_function("وحدة")]
    fn import(cx: &mut Cx, #[ar("الاسم")] name: String) -> Eval<Value> {
        ask(cx, "import", &[Value::text(name)])
    }

    /// يحسب تعبيراً مكتوباً بلغة بايثون. لا تعطها نصاً كتبه غيرك، فهي تنفذ كل ما فيه.
    /// ترجع: قيمة التعبير
    /// الأخطاء: خطأ_بايثون
    /// مثال: بايثون.احسب("[x * x for x in range(3)]")
    #[dad_function("احسب")]
    fn eval(cx: &mut Cx, #[ar("الشيفرة")] code: String) -> Eval<Value> {
        ask(cx, "eval", &[Value::text(code)])
    }

    /// ينفذ أسطراً مكتوبة بلغة بايثون. ما تعرّفه يبقى لما بعدها، وتصل إليه بـ «احسب».
    /// لا تعطها نصاً كتبه غيرك، فهي تنفذ كل ما فيه.
    /// الأخطاء: خطأ_بايثون
    /// مثال: بايثون.نفّذ("def double(x): return 2 * x")
    #[dad_function("نفّذ")]
    fn exec(cx: &mut Cx, #[ar("الشيفرة")] code: String) -> Eval<()> {
        ask(cx, "exec", &[Value::text(code)]).map(|_| ())
    }

    /// نسخة من القيمة في بايثون، تبقى كائن_بايثون ولا تعود قيمة ضاد. يفيد لقائمة ستغيّرها مكتبة بايثون.
    /// ترجع: كائن_بايثون
    /// مثال: بايثون.كائن([٣، ١، ٢])
    #[dad_function("كائن")]
    fn keep(cx: &mut Cx, #[ar("القيمة")] v: Value) -> Eval<Value> {
        ask(cx, "keep", &[v])
    }

    /// القيمة نفسها لا نسخة منها: ما تغيّره بايثون فيها يتغير عندك.
    /// ترجع: كائن_بايثون
    /// مثال: بايثون.غلاف([١، ٢])
    #[dad_function("غلاف")]
    fn share(cx: &mut Cx, #[ar("القيمة")] v: Value) -> Eval<Value> {
        let link = link(cx)?;
        let at = cx.span();
        link.share(cx.rt, v, at)
    }

    /// نسخة بأنواع ضاد من كائن بايثون: القائمة والقاموس والمجموعة والمصفوفة، وكل ما في داخلها.
    /// ترجع: قيمة ضاد. وقيم ضاد ترجع كما هي
    /// الأخطاء: خطأ_بايثون إن لم يكن لنوعه مقابل
    /// مثال: بايثون.إلى_ضاد(بايثون.احسب("dict(a=[1, 2])"))
    #[dad_function("إلى_ضاد")]
    fn to_dad(cx: &mut Cx, #[ar("الكائن")] v: Value) -> Eval<Value> {
        match is_foreign(&v) {
            true => ask(cx, "to_dad", &[v]),
            false => Ok(v),
        }
    }

    /// هل على الجهاز بايثون تصلح؟ لا ترفع خطأ إن لم توجد.
    /// ترجع: صح أو خطأ
    /// مثال: بايثون.متاحة()
    #[dad_function("متاحة")]
    fn available(cx: &mut Cx) -> Eval<bool> {
        match link(cx) {
            Ok(_) => Ok(true),
            Err(r) if cx.rt.raise_is(&r, "خطأ") => Ok(false),
            Err(r) => Err(r),
        }
    }

    /// أي بايثون تعمل، وما يحمله كل طرف من الآخر الآن.
    /// ترجع: قاموس فيه المسار والإصدار، وعدد كائنات_بايثون التي عند ضاد وقيم_ضاد التي عند بايثون
    /// الأخطاء: خطأ_استيراد إن لم توجد بايثون
    /// مثال: بايثون.معلومات()
    #[dad_function("معلومات")]
    fn info(cx: &mut Cx) -> Eval<Value> {
        let (path, version) = match ask(cx, "info", &[])? {
            Value::Tuple(t) => match t.get()[..] {
                [p, v] => (p, v),
                _ => (Value::Null, Value::Null),
            },
            _ => (Value::Null, Value::Null),
        };
        let theirs = ask(cx, "count", &[])?;
        let ours = link(cx)?.lent();
        cx.dict(vec![
            ("المسار", path),
            ("الإصدار", version),
            ("كائنات_بايثون", theirs),
            ("قيم_ضاد", Value::Int(ours as i64)),
        ])
    }
}

pub use module::MODULE;
