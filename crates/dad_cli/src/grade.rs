//! `dad grade`: يشغّل حل طالب مع اختبارات المعلم ويعطي درجة. القرار: docs/DECISIONS/0021-grade.md.
//!
//! الحل شيفرة لا نثق بها، فلا يعمل شيء منه في هذه العملية. كل اختبار عملية جديدة من dad نفسه
//! ([`child_command`])، في مجلد مؤقت فارغ إلا من الحل، وبيئة فارغة، ووضع معزول. ننتظرها ثم نوقفها.

use crate::session::{watch_interrupt, Session};
use crate::{print_out, EngineKind, Format, Options};
use dad_ast::StmtKind;
use dad_diagnostics::{render_all, Diagnostic, ErrorCode, SimpleRenderer};
use dad_host::jail::{lock, Grants};
use dad_lexer::normalize_ident;
use dad_runtime::Stop;
use dad_span::{eastern, SourceMap};
use serde_json::{json, Value};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// الاسم الذي تستورد به الاختبارات ملف الطالب، أياً كان اسمه.
const SOLUTION: &str = "الحل";
const PREFIX: &str = "اختبار_";
const POINTS: &str = "الدرجة:";
/// ما نحفظه مما يطبعه الحل، وما نوقفه عنده.
const SHOWN: usize = 4 << 10;
const PRINTED: usize = 4 << 20;
/// رمزا خروج لا يصل إليهما البرنامج: «اخرج» فيه لا تنهي العملية، بل نكتب عنها تقريراً.
const OUT_OF_MEMORY: i32 = 93;
const TOO_MUCH_PRINTED: i32 = 94;

#[derive(clap::Args)]
pub struct GradeInput {
    /// ملف الطالب
    #[arg(help_heading = "المدخلات", value_name = "حل")]
    solution: PathBuf,
    /// ملف المعلم، وفيه دوال «اختبار_*» و«استورد الحل»
    #[arg(help_heading = "المدخلات", value_name = "اختبارات")]
    tests: PathBuf,
    /// التقرير بصيغة JSON بدل النص
    #[arg(long, help_heading = "الخيارات")]
    json: bool,
    /// أكثر ثوانٍ لكل اختبار، وبلا الخيار ١٠
    #[arg(
        long,
        value_name = "ثوان",
        default_value_t = 10,
        hide_default_value = true
    )]
    #[arg(value_parser = clap::value_parser!(u64).range(1..=3600), help_heading = "الخيارات")]
    time: u64,
    /// أكثر ذاكرة لكل اختبار بالميجابايت، وبلا الخيار ٢٥٦
    #[arg(
        long,
        value_name = "حجم",
        default_value_t = 256,
        hide_default_value = true
    )]
    #[arg(value_parser = clap::value_parser!(u64).range(1..=65536), help_heading = "الخيارات")]
    memory: u64,
}

// ───── التقرير ─────

struct Graded {
    name: String,
    title: String,
    points: usize,
    status: String,
    reason: String,
    printed: String,
}

impl Graded {
    fn earned(&self) -> usize {
        match self.status == "passed" {
            true => self.points,
            false => 0,
        }
    }
}

fn status_name(status: &str) -> &'static str {
    match status {
        "passed" => "نجح",
        "failed" => "ناتج غير صحيح",
        "error" => "توقف بخطأ",
        "broken" => "الحل لا يعمل",
        "exit" => "أنهى الحل البرنامج",
        "timeout" => "تجاوز الوقت",
        "memory" => "تجاوز الذاكرة",
        "output" => "طبع أكثر من اللازم",
        _ => "توقف فجأة",
    }
}

fn indented(text: &str) -> String {
    text.trim_end()
        .lines()
        .map(|l| format!("      {l}\n"))
        .collect()
}

fn report(all: &[Graded]) -> String {
    let mut text = String::new();
    // السبب واحد لها كلها، فيُكتب مرة.
    if let Some(t) = all.iter().find(|t| t.status == "broken") {
        text += &format!("الحل لا يعمل:\n{}\n", t.reason);
    }
    for t in all {
        let mark = if t.status == "passed" { '✓' } else { '✗' };
        text += &format!(
            "  {mark} {} ({} من {})\n",
            t.title,
            eastern(t.earned()),
            eastern(t.points)
        );
        if ["passed", "broken"].contains(&t.status.as_str()) {
            continue;
        }
        text += &format!("      {}\n", status_name(&t.status));
        text += &indented(&t.reason);
        if !t.printed.is_empty() {
            text += &format!("      ما طبعه الحل:\n{}", indented(&t.printed));
        }
    }
    let (got, of) = total(all);
    text + &format!("\nالدرجة: {} من {}\n", eastern(got), eastern(of))
}

fn total(all: &[Graded]) -> (usize, usize) {
    (
        all.iter().map(Graded::earned).sum(),
        all.iter().map(|t| t.points).sum(),
    )
}

fn as_json(all: &[Graded]) -> String {
    let (score, max) = total(all);
    let tests: Vec<Value> = all
        .iter()
        .map(|t| {
            json!({
                "name": t.name, "title": t.title, "status": t.status,
                "score": t.earned(), "max": t.points,
                "message": t.reason, "output": t.printed,
            })
        })
        .collect();
    format!(
        "{:#}\n",
        json!({ "score": score, "max": max, "tests": tests })
    )
}

// ───── العملية الأم ─────

/// مجلد مؤقت لاختبار واحد، يُحذف بعده.
struct Room(PathBuf);

impl Room {
    fn new(solution: &[u8]) -> io::Result<Room> {
        thread_local!(static COUNT: Cell<u32> = const { Cell::new(0) });
        let n = COUNT.replace(COUNT.get() + 1);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!("dad-grade-{}-{stamp}-{n}", std::process::id());
        let room = Room(std::env::temp_dir().join(name));
        // يفشل إن كان موجوداً: لا نستعمل مجلداً صنعه غيرنا.
        std::fs::create_dir(&room.0)?;
        std::fs::write(room.0.join(format!("{SOLUTION}.dad")), solution)?;
        Ok(room)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// كيف انتهت العملية إن لم تكتب تقريراً: الحالة، والسبب.
type Died = (&'static str, String);

struct Grader<'a> {
    solution: &'a [u8],
    tests: &'a str,
    input: &'a GradeInput,
    opts: Options,
}

impl Grader<'_> {
    /// `test` اسم الاختبار، أو لا شيء لمعرفة الاختبارات فقط.
    fn child(&self, test: Option<&str>) -> io::Result<Result<Value, Died>> {
        let room = Room::new(self.solution)?;
        let engine = match self.opts.engine {
            EngineKind::Vm => "vm",
            EngineKind::Tree => "tree",
        };
        let mut c = Command::new(std::env::current_exe()?);
        c.args(["--interp", engine]);
        if let Some(n) = self.opts.max_depth {
            c.args(["--max-depth", &n.to_string()]);
        }
        c.arg("grade-one").current_dir(&room.0);
        // لا أسرار من بيئة المعلم. وويندوز لا يعمل بلا SystemRoot.
        c.env_clear();
        c.envs(["SystemRoot", "SYSTEMROOT"].map(|k| (k, std::env::var_os(k).unwrap_or_default())));
        c.envs(["TMPDIR", "TEMP", "TMP", "HOME"].map(|k| (k, room.0.as_os_str())));
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let wanted = json!({
            "tests": self.tests,
            "file": self.input.tests.file_name().map(|n| n.to_string_lossy()),
            "test": test,
            "memory": self.input.memory,
        });
        // عملية ماتت لا تقرأ: يظهر ذلك في رمز خروجها.
        if let Some(mut to) = child.stdin.take() {
            let _ = to.write_all(wanted.to_string().as_bytes());
        }
        let mut from = child.stdout.take();
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = from.as_mut().map(|f| f.read_to_string(&mut text));
            text
        });
        let end = Instant::now() + Duration::from_secs(self.input.time);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if Instant::now() >= end {
                let _ = child.kill();
                child.wait()?;
                break None;
            }
            std::thread::sleep(Duration::from_millis(3));
        };
        let text = reader.join().unwrap_or_default();
        let Some(status) = status else {
            let limit = eastern(self.input.time as usize);
            let why = format!("لم ينتهِ خلال {limit} ثانية. ربما فيه حلقة لا تنتهي");
            return Ok(Err(("timeout", why)));
        };
        Ok(match (status.code(), serde_json::from_str(&text)) {
            (Some(0), Ok(v)) => Ok(v),
            (Some(OUT_OF_MEMORY), _) => {
                let limit = eastern(self.input.memory as usize);
                Err(("memory", format!("احتاج أكثر من {limit} ميجابايت")))
            }
            (Some(TOO_MUCH_PRINTED), _) => Err(("output", String::new())),
            _ => Err(("crashed", String::new())),
        })
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

pub fn grade_command(input: GradeInput, opts: Options) -> ExitCode {
    let refuse = |why: &str| {
        eprintln!("{}", why.trim_end());
        ExitCode::FAILURE
    };
    let solution = match std::fs::read(&input.solution) {
        Ok(s) => s,
        Err(_) => {
            return refuse(&format!(
                "لم أستطع قراءة الحل: {}",
                input.solution.display()
            ))
        }
    };
    let tests = match dad_loader::read_source(&input.tests) {
        Ok(s) => s,
        Err(d) => return refuse(&format!("لم أستطع قراءة الاختبارات: {}", d.message)),
    };
    watch_interrupt();
    let grader = Grader {
        solution: &solution,
        tests: &tests,
        input: &input,
        opts,
    };
    let failed = |e: io::Error| refuse(&format!("تعذر تشغيل المصحح: {e}"));
    let listed = match grader.child(None) {
        Ok(Ok(v)) => v,
        Ok(Err((status, why))) => {
            return refuse(&format!("تعذر فحص الملفين: {}. {why}", status_name(status)))
        }
        Err(e) => return failed(e),
    };
    if !listed["refused"].is_null() {
        return refuse(&format!(
            "في ملف الاختبارات خطأ:\n{}",
            text(&listed, "refused")
        ));
    }
    let broken = listed["broken"].as_str();
    let mut all = vec![];
    for t in listed["tests"].as_array().into_iter().flatten() {
        let name = text(t, "name");
        let ran = match broken {
            Some(why) => Ok(Err(("broken", why.to_owned()))),
            None if crate::session::was_interrupted() => return ExitCode::from(130),
            None => grader.child(Some(&name)),
        };
        let (status, reason, printed) = match ran {
            Ok(Ok(v)) => (text(&v, "status"), text(&v, "message"), text(&v, "output")),
            Ok(Err((status, why))) => (status.to_owned(), why, String::new()),
            Err(e) => return failed(e),
        };
        all.push(Graded {
            title: text(t, "title"),
            points: t["points"].as_u64().unwrap_or(1) as usize,
            name,
            status,
            reason,
            printed,
        });
    }
    if all.is_empty() {
        return refuse("لا توجد في ملف الاختبارات دالة يبدأ اسمها بـ «اختبار_»");
    }
    print_out(&if input.json {
        as_json(&all)
    } else {
        report(&all)
    });
    ExitCode::SUCCESS
}

// ───── العملية المعزولة ─────

/// يحفظ أول ما يُطبع، وينهي العملية إن زاد كثيراً.
#[derive(Clone, Default)]
struct Printed(Rc<(std::cell::RefCell<Vec<u8>>, Cell<usize>)>);

impl Write for Printed {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let (kept, count) = &*self.0;
        count.set(count.get() + b.len());
        if count.get() > PRINTED {
            std::process::exit(TOO_MUCH_PRINTED);
        }
        let mut kept = kept.borrow_mut();
        let room = SHOWN.saturating_sub(kept.len()).min(b.len());
        kept.extend_from_slice(&b[..room]);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Printed {
    fn text(&self) -> String {
        let (kept, count) = &*self.0;
        let mut text = String::from_utf8_lossy(&kept.borrow())
            .trim_end_matches('\u{fffd}')
            .to_owned();
        if count.get() > SHOWN {
            text += "…";
        }
        text
    }
}

fn shown(sm: &SourceMap, diags: &[Diagnostic]) -> String {
    let errors: Vec<_> = diags.iter().filter(|d| d.is_error()).cloned().collect();
    render_all(&errors, sm, &SimpleRenderer, false)
}

/// العنوان والدرجة من تعليق `##`. عنوان بلا تعليق: اسم الدالة نفسه.
fn described(name: &str, doc: &str) -> Result<(String, usize), String> {
    let (mut title, mut points) = (None, 1);
    for line in doc.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.strip_prefix(POINTS) {
            Some(n) => {
                points = western(n.trim())
                    .parse()
                    .ok()
                    .filter(|n| (1..=1000).contains(n))
                    .ok_or(format!(
                        "درجة «{name}» يجب أن تكون عدداً صحيحاً من ١ إلى ١٠٠٠، مثل: ## {POINTS} ٣"
                    ))?;
            }
            None => title = title.or(Some(line.to_owned())),
        }
    }
    let plain = || {
        name.chars()
            .skip(PREFIX.chars().count())
            .collect::<String>()
    };
    Ok((title.unwrap_or_else(|| plain().replace('_', " ")), points))
}

/// «٣» و«3» سواء.
fn western(n: &str) -> String {
    let digit = |c: char| "٠١٢٣٤٥٦٧٨٩".chars().position(|d| d == c);
    n.chars()
        .map(|c| digit(c).map_or(c, |d| char::from(b'0' + d as u8)))
        .collect()
}

fn out_of_memory() {
    std::process::exit(OUT_OF_MEMORY);
}

/// تكتب ناتجها JSON في stdout. ولا يكتب البرنامج فيه: مطبوعه يذهب إلى [`Printed`].
pub fn child_command(opts: Options) -> ExitCode {
    let mut wanted = String::new();
    let read = io::stdin().read_to_string(&mut wanted);
    let (Ok(_), Ok(wanted)) = (read, serde_json::from_str::<Value>(&wanted)) else {
        return ExitCode::from(2);
    };
    let here = Grants {
        write: vec![PathBuf::from(".")],
        ..Grants::default()
    };
    if lock(here).is_err() {
        return ExitCode::from(2);
    }
    let made = work(&wanted, opts);
    println!("{made}");
    ExitCode::SUCCESS
}

fn work(wanted: &Value, opts: Options) -> Value {
    let out = Printed::default();
    let opts = Options {
        format: Format::Simple,
        ..opts
    };
    let megabytes = wanted["memory"].as_u64().unwrap_or(256) as usize;
    dad_runtime::heap().set_cap(megabytes << 20, out_of_memory);
    let mut s = Session::with_output(opts, vec![], Box::new(out.clone()));
    s.interp.set_input(Box::new(|_| Ok(0)));

    // الحل وحده أولاً، فلا يُحسب خطؤه على المعلم.
    let path = PathBuf::from(format!("{SOLUTION}.dad"));
    let mut broken = match dad_loader::read_source(&path) {
        Ok(src) => {
            let file = s.interp.sm.add(path.display().to_string(), src);
            let diags = s.load(file, Some(&path)).diags;
            let bad = diags.iter().any(Diagnostic::is_error);
            bad.then(|| shown(&s.interp.sm, &diags))
        }
        Err(d) => Some(d.message.clone()),
    };
    let file = s.interp.sm.add(text(wanted, "file"), text(wanted, "tests"));
    let loaded = s.load(file, Some(Path::new("الاختبارات.dad")));
    let id = loaded.id;
    // اسم يطلبه المعلم ولم يكتبه الطالب ليس خطأ من المعلم.
    let (missing, wrong): (Vec<_>, Vec<_>) = loaded
        .diags
        .into_iter()
        .filter(Diagnostic::is_error)
        .partition(|d| d.code == ErrorCode::NAME_NOT_EXPORTED);
    if !wrong.is_empty() {
        return json!({ "refused": shown(&s.interp.sm, &wrong) });
    }
    if broken.is_none() && !missing.is_empty() {
        broken = Some(shown(&s.interp.sm, &missing));
    }
    let Some(test) = wanted["test"].as_str() else {
        return match listed(&s, id) {
            Ok(tests) => json!({ "tests": tests, "broken": broken }),
            Err(why) => json!({ "refused": why }),
        };
    };
    s.interp.take_modules(&s.loader.modules);
    let ran = s.interp.run(id);
    let ran = ran.and_then(|()| s.interp.call_global(id, test));
    let (status, message) = match ran {
        Ok(()) => ("passed", String::new()),
        Err(Stop::Exit(_)) => ("exit", String::new()),
        Err(Stop::Interrupted) => ("crashed", String::new()),
        Err(Stop::Error(d)) if d.kind.as_deref() == Some("خطأ_تأكيد") => {
            ("failed", d.message)
        }
        Err(Stop::Error(d)) => ("error", shown(&s.interp.sm, &[*d])),
    };
    json!({ "status": status, "message": message, "output": out.text() })
}

fn listed(s: &Session, id: dad_ast::ModuleId) -> Result<Vec<Value>, String> {
    let program = &s.loader.modules[id.0 as usize].program;
    let mut all = vec![];
    for x in &program.stmts {
        let StmtKind::FuncDecl(f) = &x.kind else {
            continue;
        };
        let Some(name) = f.name.map(|n| s.interp.names.shown(n.sym)) else {
            continue;
        };
        if normalize_ident(name).starts_with(PREFIX) {
            let (title, points) = described(name, f.doc.as_deref().unwrap_or(""))?;
            all.push(json!({ "name": name, "title": title, "points": points }));
        }
    }
    Ok(all)
}
