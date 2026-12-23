//! الرسائل مع المحرر: قراءتها في خيط وحدها، وكتابتها من أي خيط.
//!
//! البرنامج قد يكون مشغولاً حين تصل رسالة، فخيط القراءة يجيب بنفسه عما لا يحتاج قيم البرنامج.

use crate::session::interrupted;
use dad_lexer::digit_value;
use dad_span::{FileId, SourceMap};
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// أطول رسالة نقبلها.
const LONGEST: usize = 64 << 20;
/// ما طبعه البرنامج يُرسل بهذا الإيقاع، لا رسالة لكل سطر.
const BEAT: Duration = Duration::from_millis(30);
const ENOUGH: usize = 64 << 10;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// طلب من المحرر.
pub struct Request {
    pub seq: i64,
    pub command: String,
    pub args: Json,
}

impl Request {
    pub fn text(&self, name: &str) -> Option<&str> {
        self.args.get(name)?.as_str()
    }

    pub fn number(&self, name: &str) -> Option<usize> {
        usize::try_from(self.args.get(name)?.as_i64()?).ok()
    }

    pub fn yes(&self, name: &str) -> bool {
        self.args.get(name).and_then(Json::as_bool) == Some(true)
    }
}

pub enum Message {
    Request(Request),
    /// انتهى الإعداد، ويمكن أن يبدأ البرنامج.
    Go,
    /// طلب المستخدم إنهاء البرنامج.
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Loading,
    Running,
    Paused,
    /// البرنامج متوقف، ونحسب له قيمة.
    Working,
    /// نحسب شرط نقطة توقف، ولا نعرف بعد هل نقف.
    Checking,
}

struct Out {
    to: io::Stdout,
    seq: i64,
    /// ما طبعه البرنامج ولم يُرسل بعد.
    text: Vec<u8>,
}

impl Out {
    fn write(&mut self, mut m: Json) {
        self.seq += 1;
        m["seq"] = self.seq.into();
        let m = m.to_string();
        let _ = write!(self.to, "Content-Length: {}\r\n\r\n{m}", m.len());
        let _ = self.to.flush();
    }

    /// يرسل المطبوع. الحرف الذي لم يكتمل ينتظر بقيته.
    fn flush(&mut self) {
        let whole = match std::str::from_utf8(&self.text) {
            Ok(s) => s.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => self.text.len(),
        };
        if whole == 0 {
            return;
        }
        let text: Vec<u8> = self.text.drain(..whole).collect();
        let text = String::from_utf8_lossy(&text);
        let body = json!({ "category": "stdout", "output": text });
        self.write(json!({ "type": "event", "event": "output", "body": body }));
    }
}

/// نقطة توقف وضعها المستخدم.
#[derive(Clone, Default)]
pub struct Point {
    pub id: usize,
    pub condition: Option<String>,
    pub hits: Option<Hits>,
    /// تُطبع بدل الوقوف.
    pub log: Option<String>,
}

/// متى نقف حسب عدد مرات الوصول.
#[derive(Clone, Copy)]
pub enum Hits {
    At(u64),
    From(u64),
    Every(u64),
}

impl Hits {
    /// `٥` و`=٥`، و`>=٥` و`>٥`، و`%٥`.
    fn read(text: &str) -> Option<Hits> {
        let text = text.trim();
        let digits = text.trim_start_matches(['=', '>', '%', ' ']);
        let sign = text[..text.len() - digits.len()].trim();
        let mut n = 0u64;
        for c in digits.trim_end().chars() {
            n = n.checked_mul(10)?.checked_add(digit_value(c)?.0.into())?;
        }
        if digits.is_empty() || n == 0 {
            return None;
        }
        Some(match sign {
            "" | "=" | "==" => Hits::At(n),
            ">=" => Hits::From(n),
            ">" => Hits::From(n + 1),
            "%" => Hits::Every(n),
            _ => return None,
        })
    }

    pub fn now(self, count: u64) -> bool {
        match self {
            Hits::At(n) => count == n,
            Hits::From(n) => count >= n,
            Hits::Every(n) => count.is_multiple_of(n),
        }
    }
}

/// ملف من البرنامج، والأسطر التي يمكن الوقوف عندها.
struct File {
    id: FileId,
    path: PathBuf,
    /// (السطر، أول جملة فيه)، بالترتيب.
    stops: Vec<(usize, u32)>,
}

#[derive(Default)]
struct Points {
    files: Vec<File>,
    /// شيفرة ما ليس ملفاً على القرص، كالمكتبة القياسية.
    texts: HashMap<usize, String>,
    set: HashMap<(FileId, u32), Arc<Point>>,
    last: usize,
}

/// ما يشترك فيه الخيطان.
pub struct Shared {
    out: Mutex<Out>,
    phase: Mutex<Phase>,
    points: Mutex<Points>,
    /// تغيرت نقاط التوقف منذ آخر نسخة أخذها المنقّح.
    pub changed: AtomicBool,
    /// طلب المستخدم الوقوف عند أقرب جملة.
    pub pause: AtomicBool,
    /// طلب إنهاء البرنامج.
    pub ending: AtomicBool,
    /// نقف عند كل خطأ، أو عند الذي لا يلتقطه أحد.
    pub every_error: AtomicBool,
    pub lost_error: AtomicBool,
    /// أول سطر وأول عمود عند المحرر.
    line_one: AtomicBool,
    column_one: AtomicBool,
    /// سطر الإدخال: هل ينتظره البرنامج؟ وما كُتب.
    line: Mutex<(bool, Option<String>)>,
    typed: Condvar,
}

impl Shared {
    pub fn new() -> Shared {
        Shared {
            out: Mutex::new(Out {
                to: io::stdout(),
                seq: 0,
                text: vec![],
            }),
            phase: Mutex::new(Phase::Loading),
            points: Mutex::default(),
            changed: AtomicBool::new(false),
            pause: AtomicBool::new(false),
            ending: AtomicBool::new(false),
            every_error: AtomicBool::new(false),
            lost_error: AtomicBool::new(false),
            line_one: AtomicBool::new(true),
            column_one: AtomicBool::new(true),
            line: Mutex::default(),
            typed: Condvar::new(),
        }
    }

    // ───── الإرسال ─────

    pub fn event(&self, name: &str, body: Json) {
        let mut out = lock(&self.out);
        out.flush();
        out.write(json!({ "type": "event", "event": name, "body": body }));
    }

    /// رد على طلب. الخطأ نص يراه المستخدم.
    pub fn answer(&self, r: &Request, result: Result<Json, String>) {
        let mut m = json!({
            "type": "response",
            "request_seq": r.seq,
            "command": r.command,
            "success": result.is_ok(),
        });
        match result {
            Ok(body) => m["body"] = body,
            Err(why) => {
                m["message"] = why.clone().into();
                // القوسان في النص يعنيان متغيراً عند المحرر.
                let why = why.replace('{', "(").replace('}', ")");
                m["body"] = json!({ "error": { "id": 1, "format": why, "showUser": true } });
            }
        }
        let mut out = lock(&self.out);
        out.flush();
        out.write(m);
    }

    /// سطر للمستخدم: من البرنامج (`stderr`) أو من المنقّح (`console`).
    pub fn say(&self, category: &str, text: &str) {
        self.event("output", json!({ "category": category, "output": text }));
    }

    fn print(&self, b: &[u8]) {
        let mut out = lock(&self.out);
        out.text.extend_from_slice(b);
        if out.text.len() > ENOUGH {
            out.flush();
        }
    }

    pub fn flush(&self) {
        lock(&self.out).flush();
    }

    /// يرسل ما طُبع كل قليل، فيظهر ولو طال الحساب بعده.
    pub fn beat(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(BEAT);
            me.flush();
        });
    }

    // ───── الحال ─────

    /// يرجع الحال السابقة.
    pub fn enter(&self, phase: Phase) -> Phase {
        std::mem::replace(&mut *lock(&self.phase), phase)
    }

    pub fn line_out(&self, line: usize) -> usize {
        line - usize::from(!self.line_one.load(Ordering::Relaxed))
    }

    pub fn column_out(&self, column: usize) -> usize {
        column - usize::from(!self.column_one.load(Ordering::Relaxed))
    }

    fn line_in(&self, line: usize) -> usize {
        line + usize::from(!self.line_one.load(Ordering::Relaxed))
    }

    // ───── الإدخال ─────

    /// ينتظر سطراً يكتبه المستخدم في وحدة التنقيح.
    pub fn read_line(&self, into: &mut String) -> usize {
        // والقفل معنا: طلب الإنهاء إما سبقنا فنراه هنا، أو سيجدنا ننتظر.
        let start = |line: &mut (bool, _)| line.0 = !interrupted().stopped();
        start(&mut lock(&self.line));
        self.say(
            "console",
            "البرنامج ينتظر إدخالاً. اكتبه في السطر الذي أسفل هذه النافذة ثم Enter.\n",
        );
        let mut line = lock(&self.line);
        while line.0 {
            line = self
                .typed
                .wait(line)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let Some(text) = line.1.take() else { return 0 };
        into.push_str(&text);
        into.push('\n');
        text.len() + 1
    }

    /// يعطي البرنامج السطر إن كان ينتظره. `None` يعني نهاية الإدخال.
    fn give(&self, text: Option<&str>) -> bool {
        let mut line = lock(&self.line);
        if !line.0 {
            return false;
        }
        *line = (false, text.map(str::to_owned));
        self.typed.notify_all();
        true
    }

    // ───── نقاط التوقف ─────

    /// ملفات البرنامج بعد تحميلها، وبدايات الجمل في كل منها.
    pub fn know(&self, sm: &SourceMap, starts: HashMap<FileId, Vec<u32>>) {
        let mut p = lock(&self.points);
        for (id, mut all) in starts {
            let file = sm.file(id);
            if dad_loader::is_std(&file.name) {
                p.texts.insert(id.0 as usize + 1, file.src.clone());
                continue;
            }
            all.sort_unstable();
            let line = |at: u32| file.line_col(at as usize).line;
            let mut stops: Vec<_> = all.into_iter().map(|at| (line(at), at)).collect();
            // جملتان في سطر واحد: نقف عند الأولى.
            stops.dedup_by_key(|(line, _)| *line);
            let path = real(Path::new(&file.name));
            p.files.push(File { id, path, stops });
        }
    }

    pub fn points(&self) -> HashMap<(FileId, u32), Arc<Point>> {
        lock(&self.points).set.clone()
    }

    fn set_points(&self, r: &Request) -> Json {
        let mut p = lock(&self.points);
        let path = r.args.pointer("/source/path").and_then(Json::as_str);
        let path = real(Path::new(path.unwrap_or_default()));
        let none = vec![];
        let wanted = r.args.get("breakpoints").and_then(Json::as_array);
        let wanted = wanted.unwrap_or(&none);
        let refused = |why: &str| json!({ "verified": false, "message": why });
        let Some(file) = p.files.iter().find(|f| f.path == path) else {
            let why = "هذا الملف ليس من البرنامج الذي يعمل";
            return wanted.iter().map(|_| refused(why)).collect();
        };
        let (id, stops) = (file.id, file.stops.clone());
        p.set.retain(|(f, _), _| *f != id);
        let mut answers = vec![];
        for b in wanted {
            let line = b.get("line").and_then(Json::as_u64).unwrap_or(0);
            let line = self.line_in(line as usize);
            let Some((line, at)) = stops.iter().find(|(l, _)| *l >= line) else {
                answers.push(refused("لا جملة تُنفَّذ في هذا السطر ولا بعده"));
                continue;
            };
            let field = |name: &str| {
                let text = b.get(name)?.as_str()?.trim();
                (!text.is_empty()).then(|| text.to_owned())
            };
            let hits = match field("hitCondition") {
                None => None,
                Some(text) => match Hits::read(&text) {
                    None => {
                        answers.push(refused("عدد المرات يُكتب هكذا: ٥ أو >=٥ أو %٥"));
                        continue;
                    }
                    hits => hits,
                },
            };
            p.last += 1;
            let point = Point {
                id: p.last,
                condition: field("condition"),
                hits,
                log: field("logMessage"),
            };
            p.set.insert((id, *at), Arc::new(point));
            let line = self.line_out(*line);
            answers.push(json!({ "id": p.last, "verified": true, "line": line }));
        }
        self.changed.store(true, Ordering::Relaxed);
        answers.into()
    }

    // ───── القراءة ─────

    /// يقرأ حتى يُغلق المحرر، وعندها تنتهي العملية كلها.
    pub fn listen(&self, main: &Sender<Message>) {
        let mut from = io::stdin().lock();
        while let Some(m) = read(&mut from) {
            if m.get("type").and_then(Json::as_str) != Some("request") {
                continue;
            }
            let command = m.get("command").and_then(Json::as_str).unwrap_or_default();
            let r = Request {
                seq: m.get("seq").and_then(Json::as_i64).unwrap_or(0),
                command: command.to_owned(),
                args: m.get("arguments").cloned().unwrap_or_default(),
            };
            self.receive(r, main);
        }
        std::process::exit(0);
    }

    fn receive(&self, r: Request, main: &Sender<Message>) {
        let done = match r.command.as_str() {
            "initialize" => {
                let zero = |name: &str| r.args.get(name).and_then(Json::as_bool) == Some(false);
                self.line_one
                    .store(!zero("linesStartAt1"), Ordering::Relaxed);
                self.column_one
                    .store(!zero("columnsStartAt1"), Ordering::Relaxed);
                abilities()
            }
            "launch" => return drop(main.send(Message::Request(r))),
            "setBreakpoints" => json!({ "breakpoints": self.set_points(&r) }),
            "setExceptionBreakpoints" => {
                let all = r.args.get("filters").and_then(Json::as_array);
                let has = |name: &str| all.is_some_and(|all| all.iter().any(|f| f == name));
                self.every_error.store(has("all"), Ordering::Relaxed);
                self.lost_error.store(has("uncaught"), Ordering::Relaxed);
                json!({})
            }
            "configurationDone" => {
                self.answer(&r, Ok(json!({})));
                return drop(main.send(Message::Go));
            }
            "threads" => json!({ "threads": [{ "id": 1, "name": "البرنامج" }] }),
            "pause" => {
                match *lock(&self.phase) {
                    // حساب طال: نوقفه هو، والبرنامج متوقف أصلاً.
                    Phase::Working | Phase::Checking => drop(interrupted().stop()),
                    Phase::Paused => {}
                    _ => self.pause.store(true, Ordering::Relaxed),
                }
                json!({})
            }
            "source" => {
                let id = r.number("sourceReference").unwrap_or(0);
                let text = lock(&self.points).texts.get(&id).cloned();
                let text = text.ok_or_else(|| "لا أعرف هذا الملف".to_owned());
                return self.answer(&r, text.map(|t| json!({ "content": t })));
            }
            "terminate" => {
                self.answer(&r, Ok(json!({})));
                self.ending.store(true, Ordering::Relaxed);
                interrupted().stop();
                self.give(None);
                return drop(main.send(Message::End));
            }
            "disconnect" => {
                self.answer(&r, Ok(json!({})));
                std::process::exit(0);
            }
            "evaluate" if r.text("context") == Some("repl") && self.give(r.text("expression")) => {
                json!({ "result": "", "variablesReference": 0 })
            }
            "stackTrace" | "scopes" | "variables" | "setVariable" | "evaluate" | "continue"
            | "next" | "stepIn" | "stepOut" | "exceptionInfo" => {
                // القفل يبقى حتى يُرسل، فلا يكمل البرنامج بين السؤال والإرسال.
                let phase = lock(&self.phase);
                if let Phase::Paused | Phase::Working = *phase {
                    return drop(main.send(Message::Request(r)));
                }
                drop(phase);
                return self.answer(&r, Err("البرنامج يعمل الآن. أوقفه مؤقتاً أولاً".into()));
            }
            _ => return self.answer(&r, Err(format!("الطلب «{}» غير مدعوم", r.command))),
        };
        self.answer(&r, Ok(done));
    }
}

fn abilities() -> Json {
    json!({
        "supportsConfigurationDoneRequest": true,
        "supportsConditionalBreakpoints": true,
        "supportsHitConditionalBreakpoints": true,
        "supportsLogPoints": true,
        "supportsEvaluateForHovers": true,
        "supportsSetVariable": true,
        "supportsTerminateRequest": true,
        "supportsExceptionInfoRequest": true,
        "supportsDelayedStackTraceLoading": true,
        "exceptionBreakpointFilters": [
            { "filter": "uncaught", "label": "خطأ لا يلتقطه البرنامج", "default": true },
            { "filter": "all", "label": "كل خطأ يُرفع", "default": false },
        ],
    })
}

/// رسالة واحدة، أو None عند نهاية الإدخال أو إن فسد.
fn read(from: &mut impl BufRead) -> Option<Json> {
    let mut size = None;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                size = value.trim().parse::<usize>().ok();
            }
        }
    }
    let size = size.filter(|n| *n <= LONGEST)?;
    let mut body = vec![0; size];
    from.read_exact(&mut body).ok()?;
    // رسالة لا نفهمها نتركها وحدها، فطولها معروف.
    Some(serde_json::from_slice(&body).unwrap_or_default())
}

/// المسار الحقيقي، ليطابق ما يرسله المحرر ما فتحناه.
pub fn real(p: &Path) -> PathBuf {
    dad_host::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned())
}

/// ما يطبعه البرنامج وعمّاله.
pub struct Printer(pub Arc<Shared>);

impl Write for Printer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.print(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush();
        Ok(())
    }
}
