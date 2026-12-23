//! `dad debug`: المنقّح، ببروتوكول Debug Adapter Protocol عبر stdin وstdout.
//!
//! البرنامج يعمل في هذا الخيط، والمنقّح يُسأل قبل كل جملة: هل نقف؟ وحين يقف يجيب من هذا الخيط
//! نفسه، لأن قيم البرنامج لا تُقرأ من غيره. القرار في docs/DECISIONS/0025-debugger.md.

mod view;
mod wire;

use crate::session::{interrupted, rendered, Session};
use crate::{EngineKind, Format, Options};
use dad_runtime::{Debugger, Eval, Frame, Raise, Runtime, Stop, Value, What};
use dad_span::{FileId, Span};
use serde_json::{json, Value as Json};
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use view::{children, message, preview, size, Child, Evaluator, Node};
use wire::{Message, Phase, Point, Printer, Request, Shared};

/// ننتظر المحرر هذا القدر بعد انتهاء البرنامج ليقول إنه انتهى.
const FAREWELL: Duration = Duration::from_secs(5);
/// أخطاء ليست أعطالاً: طريقة عمل المولدات، و`اخرج`، والإيقاف.
const QUIET: [&str; 5] = [
    "توقف_التكرار",
    "إغلاق_المولد",
    "خروج_النظام",
    "مقاطعة_المستخدم",
    "خطأ_ملغى",
];

/// واحد للعملية: ما يكتبه العمّال وأخطاؤهم يصل من خيوط أخرى.
fn shared() -> &'static Arc<Shared> {
    static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
    SHARED.get_or_init(|| Arc::new(Shared::new()))
}

pub fn debug_command(opts: Options) -> ExitCode {
    if opts.engine == EngineKind::Tree {
        eprintln!("المنقّح يعمل مع الآلة الافتراضية وحدها، لا مع المفسّر الشجري");
        return ExitCode::from(2);
    }
    let wire = shared();
    let (to, from) = channel();
    let from = Rc::new(from);
    std::thread::spawn(move || wire.listen(&to));
    wire.beat();
    let code = loop {
        match from.recv() {
            Ok(Message::Request(r)) => {
                if let Some(code) = launch(&r, opts, &from) {
                    break code;
                }
            }
            Ok(Message::Go) => {}
            Ok(Message::End) | Err(_) => break 0,
        }
    };
    wire.event("exited", json!({ "exitCode": code }));
    wire.event("terminated", json!({}));
    // خيط القراءة ينهي العملية حين يودّعنا المحرر.
    std::thread::sleep(FAREWELL);
    ExitCode::SUCCESS
}

/// يشغّل البرنامج حتى ينتهي، ويرجع رمز خروجه. None إن لم يبدأ.
fn launch(r: &Request, opts: Options, from: &Rc<Receiver<Message>>) -> Option<i32> {
    let wire = shared();
    let refuse = |why: String| {
        wire.answer(r, Err(why));
        None
    };
    let Some(program) = r.text("program") else {
        return refuse("لم يُحدد البرنامج: اكتب مساره في program".into());
    };
    if let Some(dir) = r.text("cwd") {
        if std::env::set_current_dir(dir).is_err() {
            return refuse(format!("المجلد غير موجود: {dir}"));
        }
    }
    let args = r.args.get("args").and_then(Json::as_array);
    let args = args.into_iter().flatten();
    let args = args.filter_map(|a| Some(a.as_str()?.to_owned())).collect();
    let mut s = Session::with_output(opts, args, Box::new(Printer(wire.clone())));
    s.interp
        .set_input(Box::new(|line| Ok(shared().read_line(line))));
    s.interp.show_error = |sm, d| {
        let text = rendered(sm, std::slice::from_ref(d), Format::Full, false);
        shared().say("stderr", &text);
    };
    s.interp.worker_out = || Box::new(Printer(shared().clone()));

    let path = wire::real(Path::new(program));
    let file = match dad_loader::read_source(&path) {
        Ok(src) => s.interp.sm.add(path.display().to_string(), src),
        Err(d) => return refuse(d.message),
    };
    let loaded = s.load(file, Some(&path));
    if !loaded.diags.is_empty() {
        let text = rendered(&s.interp.sm, &loaded.diags, opts.format, false);
        wire.say("stderr", &text);
    }
    if let Some(d) = loaded.diags.iter().find(|d| d.is_error()) {
        return refuse(format!("في البرنامج خطأ: {}", d.message));
    }
    let Session {
        interp: mut rt,
        loader,
        ..
    } = s;
    rt.take_modules(&loader.modules);
    if !r.yes("noDebug") {
        wire.know(&rt.sm, starts(&rt, &loader));
        rt.set_debugger(Box::new(Dap {
            from: from.clone(),
            points: HashMap::new(),
            hits: HashMap::new(),
            step: match r.yes("stopOnEntry") {
                true => Step::Entry,
                false => Step::Run,
            },
            nodes: vec![],
            error: None,
            last: None,
            shown: None,
            eval: Some(Evaluator::new(loader)),
        }));
    }
    wire.answer(r, Ok(json!({})));
    wire.event("initialized", json!({}));
    loop {
        match from.recv() {
            Ok(Message::Go) => break,
            Ok(Message::Request(r)) => wire.answer(&r, Err("لم يبدأ البرنامج بعد".into())),
            Ok(Message::End) | Err(_) => return Some(0),
        }
    }
    wire.enter(Phase::Running);
    let result = rt.run(loaded.id);
    let show = rt.show_error;
    Some(match result {
        Ok(()) => 0,
        Err(Stop::Exit(code)) => code,
        Err(Stop::Interrupted) => 130,
        Err(Stop::Error(d)) => {
            // طلب المستخدم الإنهاء وهو يكتب إدخالاً: انقطاع الإدخال ليس خطأً في برنامجه.
            if !wire.ending.load(Ordering::Relaxed) {
                show(&rt.sm, &d);
            }
            1
        }
    })
}

/// أول كل جملة في كل ملف، من شيفرته المترجمة نفسها، فلا نَعِد بالوقوف حيث لا نقف.
fn starts(rt: &Runtime, loader: &dad_loader::Loader) -> HashMap<FileId, Vec<u32>> {
    let mut all: HashMap<FileId, Vec<u32>> = HashMap::new();
    for m in &loader.modules {
        let Some(file) = m.file else { continue };
        let found = all.entry(file).or_default();
        if dad_loader::is_std(&rt.sm.file(file).name) {
            continue;
        }
        let at = Span::new(file, 0, 0);
        let (depth, mode) = (dad_runtime::MAX_DEPTH, dad_compiler::Mode::Debug);
        let code = dad_compiler::compile(&m.program, &m.name, at, &rt.names, depth, mode);
        code.each(&mut |c| {
            for i in c.instructions().unwrap_or_default() {
                if i.op == dad_bytecode::Op::Pause {
                    let place = c.lines.find(i.at) as usize;
                    found.extend(c.lines.spans.get(place).map(|s| s.start));
                }
            }
        });
    }
    all
}

/// متى نقف بعد أن أكمل المستخدم؟ العدد عمق الاستدعاء حين طلب.
#[derive(Clone, Copy)]
enum Step {
    Entry,
    Run,
    In,
    Over(usize),
    Out(usize),
}

struct Dap {
    from: Rc<Receiver<Message>>,
    points: HashMap<(FileId, u32), Arc<Point>>,
    /// كم مرة وصلنا إلى كل نقطة.
    hits: HashMap<usize, u64>,
    step: Step,
    /// ما أعطيناه رقماً في هذه الوقفة، والإطار الذي يخصه.
    nodes: Vec<(usize, Node)>,
    /// الخطأ الذي نقف عنده: صنفه ورسالته.
    error: Option<(String, String)>,
    /// آخر خطأ رأيناه، وعمقه: الخطأ نفسه يمر علينا مرة لكل حلقة تنفيذ يخرج منها.
    last: Option<(usize, usize)>,
    /// آخر خطأ وقفنا عنده.
    shown: Option<(String, String)>,
    /// غائب أثناء استعماله.
    eval: Option<Evaluator>,
}

impl Debugger for Dap {
    fn statement(&mut self, rt: &mut Runtime, at: Span) -> Eval<()> {
        let wire = shared();
        self.last = None;
        if wire.changed.load(Ordering::Relaxed) {
            wire.changed.store(false, Ordering::Relaxed);
            self.points = wire.points();
        }
        let point = self.points.get(&(at.file, at.start)).cloned();
        let hit = point.filter(|p| {
            let stop = self.reached(rt, p);
            rt.watched.clear();
            stop
        });
        let depth = rt.vm.frames.len();
        let paused = wire.pause.load(Ordering::Relaxed);
        let why = match self.step {
            _ if hit.is_some() => "breakpoint",
            _ if paused => "pause",
            Step::Entry => "entry",
            Step::In => "step",
            Step::Over(from) if depth <= from => "step",
            Step::Out(from) if depth < from => "step",
            _ => return rt.tick(at),
        };
        let mut body = json!({ "reason": why });
        if let Some(p) = hit {
            body["hitBreakpointIds"] = json!([p.id]);
        }
        self.stop(rt, body);
        rt.tick(at)
    }

    fn raised(&mut self, rt: &mut Runtime, r: &Raise, caught: bool) {
        let depth = rt.vm.frames.len();
        let here = match &r.what {
            What::Native { diag, .. } => std::ptr::from_ref(&**diag) as usize,
            What::Object(i) => i.address(),
        };
        let again = matches!(self.last, Some((e, d)) if e == here && depth < d);
        self.last = Some((here, depth));
        let wire = shared();
        let every = wire.every_error.load(Ordering::Relaxed) && in_user_code(rt);
        let lost = wire.lost_error.load(Ordering::Relaxed) && !caught;
        if again || !(every || lost) {
            return;
        }
        let class = rt.raised_class(r).info().name.clone();
        if QUIET.contains(&class.as_str()) {
            return;
        }
        let _hold = rt.heap.hold();
        let text = match &r.what {
            What::Native { diag, .. } => diag.message.clone(),
            What::Object(i) => {
                let at = r.at.unwrap_or(Span::new(FileId(0), 0, 0));
                rt.show(&Value::Instance(*i), at)
                    .unwrap_or_else(|e| message(rt, e))
            }
        };
        let error = (class.clone(), text.clone());
        // حلقة الأحداث ترفع خطأ المهمة ثانية عند من ينتظرها.
        let events = rt.vm.frames.last().is_some_and(|f| rt.is_events(f));
        if events && self.shown.as_ref() == Some(&error) {
            return;
        }
        self.shown = Some(error);
        let body = json!({ "reason": "exception", "description": class, "text": text });
        self.error = Some((class, text));
        self.stop(rt, body);
        self.error = None;
    }
}

fn in_user_code(rt: &Runtime) -> bool {
    let top = rt.vm.frames.last().and_then(|f| rt.frame_place(f));
    top.is_some_and(|at| !dad_loader::is_std(&rt.sm.file(at.file).name))
}

impl Dap {
    /// هل تحققت شروط هذه النقطة؟ نقطة الطباعة تطبع ولا توقف.
    fn reached(&mut self, rt: &mut Runtime, p: &Point) -> bool {
        let frame = rt.vm.frames.len().saturating_sub(1);
        let _hold = rt.heap.hold();
        if let Some(text) = &p.condition {
            match self.evaluate(rt, frame, text) {
                Ok(Value::Bool(false)) => return false,
                Ok(Value::Bool(true)) => {}
                // شرط لا يصلح: نقف ونقول لماذا، فالسكوت يبدو كأن السطر لم يعمل.
                Ok(v) => {
                    let v = preview(rt, &v);
                    self.complain(rt, text, &format!("ناتجه {v}، والشرط صح أو خطأ"));
                }
                Err(why) => self.complain(rt, text, &why),
            }
        }
        let count = self.hits.entry(p.id).or_default();
        *count += 1;
        if p.hits.is_some_and(|h| !h.now(*count)) {
            return false;
        }
        let Some(log) = &p.log else { return true };
        let text = self.fill(rt, frame, log);
        rt.flush();
        shared().say("console", &(text + "\n"));
        false
    }

    fn complain(&self, rt: &mut Runtime, text: &str, why: &str) {
        rt.flush();
        shared().say("console", &format!("شرط نقطة التوقف «{text}»: {why}\n"));
    }

    /// يضع قيم ما بين { } في رسالة نقطة الطباعة.
    fn fill(&mut self, rt: &mut Runtime, frame: usize, log: &str) -> String {
        let mut out = String::new();
        let mut rest = log;
        while let Some((before, after)) = rest.split_once('{') {
            let Some((text, after)) = after.split_once('}') else {
                break;
            };
            out += before;
            out += &match self.evaluate(rt, frame, text) {
                Ok(v) => match rt.show(&v, Span::new(FileId(0), 0, 0)) {
                    Ok(s) => s,
                    Err(r) => format!("<{}>", message(rt, r)),
                },
                Err(why) => format!("<{why}>"),
            };
            rest = after;
        }
        out + rest
    }

    fn evaluate(&mut self, rt: &mut Runtime, frame: usize, text: &str) -> Result<Value, String> {
        self.working(rt, |e, rt| e.evaluate(rt, frame, text))
    }

    /// حساب قد يطول. زر الإيقاف أثناءه يوقفه هو لا البرنامج.
    fn working<T>(
        &mut self,
        rt: &mut Runtime,
        work: impl FnOnce(&mut Evaluator, &mut Runtime) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(mut e) = self.eval.take() else {
            return Err("ننتظر حساباً آخر".into());
        };
        let wire = shared();
        let before = wire.enter(Phase::Working);
        if before == Phase::Running {
            wire.enter(Phase::Checking);
        }
        let result = work(&mut e, rt);
        wire.enter(before);
        if !wire.ending.load(Ordering::Relaxed) {
            interrupted().resume();
        }
        self.eval = Some(e);
        result
    }

    /// يقف هنا، ويجيب عن الأسئلة حتى يطلب المستخدم الإكمال.
    fn stop(&mut self, rt: &mut Runtime, mut body: Json) {
        let wire = shared();
        // ما تحمله الآلة الآن لا يعرفه الجامع، والتعبيرات التي سنحسبها قد توقظه.
        let _hold = rt.heap.hold();
        rt.flush();
        wire.pause.store(false, Ordering::Relaxed);
        body["threadId"] = 1.into();
        body["allThreadsStopped"] = true.into();
        wire.enter(Phase::Paused);
        wire.event("stopped", body);
        while let Ok(m) = self.from.recv() {
            match m {
                Message::Go => {}
                Message::End => break,
                Message::Request(r) => {
                    let depth = rt.vm.frames.len();
                    let step = match r.command.as_str() {
                        "continue" => Step::Run,
                        "stepIn" => Step::In,
                        "next" => Step::Over(depth),
                        "stepOut" => Step::Out(depth),
                        _ => {
                            let result = self.serve(rt, &r);
                            wire.answer(&r, result);
                            continue;
                        }
                    };
                    self.step = step;
                    wire.enter(Phase::Running);
                    wire.answer(&r, Ok(json!({ "allThreadsContinued": true })));
                    break;
                }
            }
        }
        wire.enter(Phase::Running);
        // أسئلة وصلت قبل أن يعرف المحرر أننا أكملنا.
        while let Ok(m) = self.from.try_recv() {
            if let Message::Request(r) = m {
                wire.answer(&r, Err("أكمل البرنامج عمله".into()));
            }
        }
        self.nodes.clear();
        rt.watched.clear();
    }

    fn serve(&mut self, rt: &mut Runtime, r: &Request) -> Result<Json, String> {
        match r.command.as_str() {
            "stackTrace" => Ok(frames(rt, r)),
            "scopes" => {
                let frame = frame_of(rt, r);
                let mut all = vec![];
                if !rt.locals(frame).is_empty() {
                    let id = self.node(frame, Node::Locals);
                    all.push(json!({
                        "name": "المتغيرات المحلية",
                        "presentationHint": "locals",
                        "variablesReference": id,
                        "expensive": false,
                    }));
                }
                let id = self.node(frame, Node::Globals);
                all.push(json!({
                    "name": "متغيرات الملف",
                    "variablesReference": id,
                    "expensive": false,
                }));
                Ok(json!({ "scopes": all }))
            }
            "variables" => {
                let (frame, node) = self.known(r)?;
                // العناصر المرقمة تُطلب دفعات، والأسماء مرة واحدة.
                let numbered = matches!(&node, Node::Value(v, _) if size(v).0 > 0);
                match r.text("filter") {
                    Some("named") if numbered => return Ok(json!({ "variables": [] })),
                    Some("indexed") if !numbered => return Ok(json!({ "variables": [] })),
                    _ => {}
                }
                let all = children(rt, frame, &node);
                let start = r.number("start").unwrap_or(0);
                let count = r.number("count").filter(|n| *n > 0).unwrap_or(usize::MAX);
                let some = all.into_iter().skip(start).take(count);
                let shown: Vec<_> = some.map(|c| self.variable(rt, frame, c)).collect();
                Ok(json!({ "variables": shown }))
            }
            "evaluate" => {
                let text = r.text("expression").unwrap_or_default();
                let frame = frame_of(rt, r);
                let v = self.evaluate(rt, frame, text)?;
                let path = Some(text.to_owned());
                let mut m = self.shown(rt, frame, v, path);
                if let Some(m) = m.as_object_mut() {
                    let value = m.remove("value").unwrap_or_default();
                    m.insert("result".into(), value);
                }
                Ok(m)
            }
            "setVariable" => {
                let (frame, node) = self.known(r)?;
                let name = r.text("name").unwrap_or_default();
                let text = r.text("value").unwrap_or_default();
                let v = self.working(rt, |e, rt| e.change(rt, frame, &node, name, text))?;
                Ok(self.shown(rt, frame, v, None))
            }
            "exceptionInfo" => {
                let (class, text) = self.error.clone().ok_or("لا يوجد خطأ الآن")?;
                Ok(json!({ "exceptionId": class, "description": text, "breakMode": "always" }))
            }
            other => Err(format!("الطلب «{other}» غير مدعوم")),
        }
    }

    fn node(&mut self, frame: usize, node: Node) -> usize {
        self.nodes.push((frame, node));
        self.nodes.len()
    }

    fn known(&self, r: &Request) -> Result<(usize, Node), String> {
        let id = r
            .number("variablesReference")
            .and_then(|n| n.checked_sub(1));
        let found = id.and_then(|i| self.nodes.get(i));
        found.cloned().ok_or_else(|| "قيمة من وقفة سابقة".into())
    }

    fn variable(&mut self, rt: &mut Runtime, frame: usize, c: Child) -> Json {
        let mut m = self.shown(rt, frame, c.value, c.path.clone());
        m["name"] = c.name.into();
        if let Some(path) = c.path {
            m["evaluateName"] = path.into();
        }
        m
    }

    /// قيمة كما يعرضها المحرر: نصها ونوعها، ورقم نسأل به عما داخلها.
    fn shown(&mut self, rt: &mut Runtime, frame: usize, v: Value, path: Option<String>) -> Json {
        rt.watched.push(v);
        let (numbered, named) = size(&v);
        let id = match numbered + named {
            0 => 0,
            _ => self.node(frame, Node::Value(v, path)),
        };
        // «تمثيل» التي كتبها المستخدم قد لا تنتهي.
        let text = self.working(rt, |_, rt| Ok(preview(rt, &v)));
        json!({
            "value": text.unwrap_or_default(),
            "type": v.type_name(),
            "variablesReference": id,
            "indexedVariables": numbered,
            "namedVariables": named,
        })
    }
}

/// الإطار المطلوب، أو الأعلى. أرقامها عند المحرر تبدأ من ١.
fn frame_of(rt: &Runtime, r: &Request) -> usize {
    let top = rt.vm.frames.len().saturating_sub(1);
    let asked = r.number("frameId").and_then(|n| n.checked_sub(1));
    asked.unwrap_or(top).min(top)
}

fn frames(rt: &Runtime, r: &Request) -> Json {
    let total = rt.vm.frames.len();
    let start = r.number("startFrame").unwrap_or(0);
    let levels = r.number("levels").filter(|n| *n > 0).unwrap_or(usize::MAX);
    let all = rt.vm.frames.iter().enumerate().rev();
    let some = all.skip(start).take(levels);
    let shown: Vec<_> = some.map(|(i, f)| frame(rt, i, f)).collect();
    json!({ "stackFrames": shown, "totalFrames": total })
}

fn frame(rt: &Runtime, i: usize, f: &Frame) -> Json {
    let wire = shared();
    let name = match f.func {
        Some(_) => f.code.name.to_string(),
        None if rt.is_main(f.module) => "البرنامج الرئيسي".to_owned(),
        None => format!("وحدة {}", f.code.name),
    };
    let mut m = json!({ "id": i + 1, "name": name, "line": 0, "column": 0 });
    let Some(at) = rt.frame_place(f) else {
        return m;
    };
    let file = rt.sm.file(at.file);
    let line = file.line_col(at.start as usize).line;
    // العمود عند المحررات بوحدات UTF-16.
    let before = file.src.get(file.line_start(line)..at.start as usize);
    let column = before.unwrap_or_default().encode_utf16().count() + 1;
    m["line"] = wire.line_out(line).into();
    m["column"] = wire.column_out(column).into();
    let short = file.name.rsplit(['/', '\\']).next().unwrap_or(&file.name);
    m["source"] = json!({ "name": short });
    if dad_loader::is_std(&file.name) {
        m["source"]["sourceReference"] = (at.file.0 + 1).into();
        m["source"]["origin"] = "المكتبة القياسية".into();
        m["presentationHint"] = "subtle".into();
    } else {
        let path = wire::real(Path::new(&file.name));
        m["source"]["path"] = path.display().to_string().into();
    }
    m
}
