//! العمّال المعزولون: كل عامل خيط نظام، فيه وقت تشغيل كامل وكومة وحده.
//!
//! لا ذاكرة مشتركة، فلا أقفال في لغة ضاد ولا سباقات. القيم تُنسخ (انظر `packet`)، والدالة تُعرف
//! بملفها واسمها، فيحمّل العامل الملف ويجدها فيه. من الملف الرئيسي ينفذ العامل الاستيراد
//! والتعريفات فقط، وإلا أعاد كل عامل تشغيل البرنامج كله، ومعه إنشاء العمّال.

use crate::packet::Packet;
use dad_ast::{Expr, ExprKind, ModuleId, Program, StmtKind};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_loader::{Loader, Shared};
use dad_macros::dad_module;
use dad_runtime::{
    error, Args, Engine, NativeFn, Raise, Runtime, Stop, Value, HIERARCHY, STACK_SIZE,
};
use dad_span::{eastern, FileId, Span};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// الملف الذي فيه الدالة.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Root {
    name: String,
    src: Arc<str>,
    kind: RootKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RootKind {
    /// ملف البرنامج، أو ما كُتب في سطر الأوامر.
    Main,
    File,
    Std,
}

enum Callee {
    Native(&'static NativeFn),
    Named(Arc<Root>, String),
}

struct Job {
    callee: Callee,
    values: Vec<Packet>,
    slot: Arc<Slot>,
}

/// خطأ حدث داخل العامل، بكل ما يلزم لرفعه من جديد عندنا.
struct Failure {
    code: ErrorCode,
    /// اسم صنفه ثم أسماء أصوله.
    class: Vec<String>,
    message: String,
    help: Vec<String>,
    /// أين كان العامل، الأحدث أولاً.
    places: Vec<String>,
}

enum Outcome {
    Value(Packet),
    Failed(Box<Failure>),
    Cancelled,
}

#[derive(Default)]
struct Progress {
    done: bool,
    outcome: Option<Outcome>,
    /// من ينتظر في حلقة الأحداث.
    tell: Option<Box<dyn FnOnce() + Send>>,
    /// علامة إيقاف العامل الذي ينفذه الآن.
    stop: Option<Arc<AtomicBool>>,
    cancelled: bool,
}

#[derive(Default)]
struct Slot {
    progress: Mutex<Progress>,
    ready: Condvar,
}

impl Slot {
    fn finish(&self, outcome: Outcome) {
        let mut p = lock(&self.progress);
        if p.done {
            return;
        }
        (p.done, p.stop) = (true, None);
        p.outcome = Some(outcome);
        let tell = p.tell.take();
        drop(p);
        self.ready.notify_all();
        if let Some(tell) = tell {
            tell();
        }
    }

    fn cancel(&self) {
        let mut p = lock(&self.progress);
        p.cancelled = true;
        if let Some(stop) = &p.stop {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Default)]
struct Queue {
    state: Mutex<(VecDeque<Job>, bool)>,
    wake: Condvar,
}

impl Queue {
    /// العمل التالي. None بعد الإغلاق وانتهاء ما في الطابور.
    fn next(&self) -> Option<Job> {
        let mut s = lock(&self.state);
        loop {
            if let Some(job) = s.0.pop_front() {
                return Some(job);
            }
            if s.1 {
                return None;
            }
            s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn close(&self) {
        lock(&self.state).1 = true;
        self.wake.notify_all();
    }
}

/// ما يحتاجه العامل من البرنامج.
#[derive(Clone)]
struct Setup {
    engine: &'static dyn Engine,
    max_calls: usize,
    western: bool,
    queue: Arc<Queue>,
}

/// خيوط أنهت مجمّعها وتنتظر غيره. ذاكرة كل خيط تبقى له، فإعادة استعماله أرخص من خيط جديد.
static IDLE: Mutex<Vec<Sender<Setup>>> = Mutex::new(vec![]);

fn hire(setup: Setup) -> std::io::Result<()> {
    let mut setup = setup;
    while let Some(thread) = lock(&IDLE).pop() {
        match thread.send(setup) {
            Ok(()) => return Ok(()),
            Err(e) => setup = e.0,
        }
    }
    std::thread::Builder::new()
        .name("dad-worker".into())
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let (send, get) = channel();
            let mut setup = setup;
            loop {
                Worker::new(setup).work();
                lock(&IDLE).push(send.clone());
                match get.recv() {
                    Ok(next) => setup = next,
                    Err(_) => return,
                }
            }
        })
        .map(|_| ())
}

struct Worker {
    rt: Runtime,
    loader: Loader,
    roots: HashMap<Arc<Root>, ModuleId>,
    stop: Arc<AtomicBool>,
    queue: Arc<Queue>,
}

impl Worker {
    fn new(s: Setup) -> Worker {
        let stop = Arc::new(AtomicBool::new(false));
        // سطر الإدخال للبرنامج الرئيسي وحده.
        let input = Box::new(|_: &mut String| Ok(0));
        let out = Box::new(std::io::BufWriter::new(std::io::stdout()));
        let mut rt = Runtime::new(out, input, stop.clone(), vec![], s.engine);
        rt.max_calls = s.max_calls;
        rt.set_western(s.western);
        let loader = Loader::new(rt.builtin_ids(), rt.install(crate::MODULES));
        Worker {
            rt,
            loader,
            roots: HashMap::new(),
            stop,
            queue: s.queue,
        }
    }

    fn work(mut self) {
        while let Some(job) = self.queue.next() {
            {
                let mut p = lock(&job.slot.progress);
                if p.cancelled {
                    drop(p);
                    job.slot.finish(Outcome::Cancelled);
                    continue;
                }
                self.stop.store(false, Ordering::Relaxed);
                p.stop = Some(self.stop.clone());
            }
            /// حتى لو انهار الخيط لا يبقى أحد ينتظر.
            struct Last(Arc<Slot>);
            impl Drop for Last {
                fn drop(&mut self) {
                    self.0.finish(Outcome::Failed(Box::new(Failure {
                        code: ErrorCode::USER_ERROR,
                        class: vec!["خطأ".into()],
                        message: "توقف العامل فجأة".into(),
                        help: vec![],
                        places: vec![],
                    })));
                }
            }
            let last = Last(job.slot.clone());
            let outcome = self.run(job.callee, job.values);
            self.rt.flush();
            last.0.finish(outcome);
        }
    }

    fn run(&mut self, callee: Callee, values: Vec<Packet>) -> Outcome {
        let (id, name) = match &callee {
            Callee::Native(f) => (None, f.name),
            Callee::Named(root, name) => match self.load(root) {
                Ok(id) => (Some(id), name.as_str()),
                Err(d) => return self.stopped(Stop::Error(d), vec![]),
            },
        };
        let at = Span::new(FileId(0), 0, 0);
        let result = self.rt.call_apart(id, |rt| {
            let f = match (&callee, id) {
                (Callee::Native(f), _) => Some(Value::Native(f)),
                (_, Some(id)) => rt.top_level(id, name),
                _ => None,
            };
            let f = f.ok_or_else(|| {
                let m = format!("لم يجد العامل الدالة «{name}»");
                error(ErrorCode::UNDEFINED, m)
                    .label(at, "")
                    .help("عرّفها في المستوى الأعلى من الملف، لا داخل «إذا» أو دالة أخرى")
            })?;
            let mut all = vec![];
            for v in values {
                all.push(v.unpack(rt, at)?);
            }
            // القيم في إطار الدالة الآن، فلا نحمل غيرها.
            rt.heap.trust(true);
            let v = rt.call_with(&f, None, Args::inner(at, &all))?;
            crate::packet::pack(&v, "قيمة ناتج العامل", at)
        });
        match result {
            Ok(v) => Outcome::Value(v),
            Err((stop, class)) => self.stopped(stop, class),
        }
    }

    fn stopped(&self, stop: Stop, class: Vec<String>) -> Outcome {
        let d = match stop {
            Stop::Interrupted => return Outcome::Cancelled,
            Stop::Exit(n) => {
                return Outcome::Failed(Box::new(Failure {
                    code: ErrorCode::USER_ERROR,
                    class: vec!["خطأ".into()],
                    message: format!(
                        "استدعى العامل اخرج({}). الخروج للبرنامج الرئيسي وحده",
                        dad_span::to_eastern(&n.to_string())
                    ),
                    help: vec![],
                    places: vec![],
                }))
            }
            Stop::Error(d) => *d,
        };
        let shown = |s: &Span| {
            let file = self.rt.sm.file(s.file);
            let line = file.line_col(s.start as usize).line;
            format!("{}:{}", file.name, eastern(line))
        };
        let real = |s: &Span| s.file.0 != 0 || s.end > 0;
        let mut places: Vec<_> = d
            .trace
            .iter()
            .filter(|(n, s)| n != "البرنامج الرئيسي" && real(s))
            .map(|(name, s)| format!("{name} ← {}", shown(s)))
            .collect();
        if places.is_empty() {
            places.extend(
                d.labels
                    .first()
                    .filter(|l| real(&l.span))
                    .map(|l| shown(&l.span)),
            );
        }
        Outcome::Failed(Box::new(Failure {
            code: d.code,
            class,
            message: d.message,
            help: d.help,
            places,
        }))
    }

    fn load(&mut self, root: &Arc<Root>) -> Result<ModuleId, Box<Diagnostic>> {
        if let Some(id) = self.roots.get(root) {
            return Ok(*id);
        }
        let real = root.kind != RootKind::Std && !root.name.starts_with('<');
        let path = real.then(|| Path::new(&*root.name));
        let known = path.and_then(|p| self.loader.id(p));
        let id = match known {
            Some(id) => id,
            None => {
                let file = self.rt.sm.add(root.name.clone(), &*root.src);
                let mut cx = Shared {
                    sm: &mut self.rt.sm,
                    names: &mut self.rt.names,
                };
                let loaded = self.loader.load(&mut cx, file, path);
                if let Some(d) = loaded.diags.into_iter().find(Diagnostic::is_error) {
                    return Err(Box::new(d));
                }
                if root.kind == RootKind::Main {
                    let m = &mut self.loader.modules[loaded.id.0 as usize];
                    m.program = Rc::new(definitions(&m.program));
                }
                self.rt.take_modules(&self.loader.modules);
                loaded.id
            }
        };
        self.roots.insert(root.clone(), id);
        Ok(id)
    }
}

/// ما ينفذه العامل من الملف الرئيسي: الاستيراد، وتعريف الدوال والأصناف، والثوابت التي قيمتها
/// مكتوبة كما هي.
fn definitions(p: &Program) -> Program {
    let keep = |k: &StmtKind| match k {
        StmtKind::Import(_) | StmtKind::FuncDecl(_) | StmtKind::ClassDecl(_) => true,
        StmtKind::VarDecl {
            value, is_const, ..
        } => *is_const && plain(value),
        _ => false,
    };
    Program {
        stmts: p.stmts.iter().filter(|s| keep(&s.kind)).cloned().collect(),
        beyond_core: p.beyond_core,
    }
}

/// قيمة لا يستدعي حسابها شيئاً.
fn plain(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_) => true,
        ExprKind::Str(parts) => parts.iter().all(|p| matches!(p, dad_ast::StrPart::Text(_))),
        ExprKind::List(all) | ExprKind::Tuple(all) => all.iter().all(plain),
        ExprKind::Unary { expr, .. } => plain(expr),
        ExprKind::Binary { lhs, rhs, .. } => plain(lhs) && plain(rhs),
        _ => false,
    }
}

/// يرفع في البرنامج ما حدث داخل العامل.
fn raised(f: Failure, at: Span) -> Box<Raise> {
    let known = |name: &String| HIERARCHY.iter().find(|(n, _)| n == name);
    let builtin = f.class.iter().find_map(known);
    // صنف عرّفه المستخدم لا يعبر، فنرفع أقرب أصل مدمج له، ويبقى اسمه في الرسالة.
    let message = match f.class.first().filter(|n| known(n).is_none()) {
        Some(name) => format!("{name}: {}", f.message),
        None => f.message,
    };
    let mut d = Diagnostic::error(f.code, message)
        .at_runtime()
        .label(at, "فشل هذا العمل داخل العامل");
    d.help = f.help;
    if f.code == ErrorCode::USER_ERROR {
        d.kind = Some(builtin.map_or("خطأ", |(n, _)| n).to_owned());
    }
    if f.code == ErrorCode::UNDEFINED {
        d = d.help(
            "العامل لا ينفذ من الملف الرئيسي إلا الاستيراد والتعريفات، فأعط الدالة ما تحتاجه معاملاً",
        );
    }
    if !f.places.is_empty() {
        d = d.note(format!(
            "مكانه داخل العامل، الأحدث أولاً: {}",
            f.places.join("، ")
        ));
    }
    let r: Box<Raise> = d.into();
    match builtin {
        Some((name, _)) => r.class(name),
        None => r,
    }
}

struct Crew {
    queue: Arc<Queue>,
    /// كل ملف نقرؤه مرة واحدة.
    roots: HashMap<FileId, Arc<Root>>,
}

impl Drop for Crew {
    fn drop(&mut self) {
        self.queue.close();
    }
}

#[dad_module("_توازي")]
mod module {
    use super::{
        hire, lock, raised, Callee, Crew, Job, Outcome, Queue, Root, RootKind, Setup, Slot,
    };
    use crate::background;
    use crate::packet::pack;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Gc, Handle, Raise, Value};
    use std::sync::Arc;
    use std::time::Duration;

    const CLOSED: &str = "المجمّع مغلق";

    /// يبدأ هذا العدد من العمّال.
    #[dad_function("_وظف")]
    fn start(cx: &mut Cx, #[ar("العدد")] count: i64) -> Eval<Value> {
        if !(1..=256).contains(&count) {
            return Err(cx
                .invalid(0, "عدد العمّال من ١ إلى ٢٥٦", "عدد غير صالح")
                .into());
        }
        let queue = Arc::new(Queue::default());
        let crew = Crew {
            queue: queue.clone(),
            roots: Default::default(),
        };
        if dad_host::IN_BROWSER {
            return Err(crate::os::needs_device(cx, "العمل على أكثر من نواة"));
        }
        for _ in 0..count {
            let setup = Setup {
                engine: cx.rt.engine(),
                max_calls: cx.rt.max_calls,
                western: cx.rt.western(),
                queue: queue.clone(),
            };
            hire(setup).map_err(|e| {
                cx.error(
                    ErrorCode::BAD_ARGUMENT,
                    "تعذر إنشاء خيط جديد",
                    "عمّال أكثر مما يتحمله الجهاز",
                )
                .note(format!("السبب: {e}"))
            })?;
        }
        Ok(Handle::holding("مجمّع عمّال", crew))
    }

    #[allow(missing_docs)]
    fn callee(cx: &mut Cx, h: Gc<Handle>, f: &Value) -> Eval<Callee> {
        let bad = |cx: &Cx, m: String, help: &str| -> Box<Raise> {
            cx.error(
                ErrorCode::BAD_ARGUMENT,
                m,
                "العامل يجد الدالة بملفها واسمها",
            )
            .help(help)
            .into()
        };
        let func = match f {
            Value::Native(f) => return Ok(Callee::Native(f)),
            Value::Function(func) => func,
            v => {
                let m = format!("العامل ينفذ دالة، لا {}", v.described());
                return Err(bad(
                    cx,
                    m,
                    "أعط اسم الدالة بلا أقواس، ثم قيمها: أرسل(احسب، ١، ٢)",
                ));
            }
        };
        let Some((module, name)) = cx.rt.place_of(f) else {
            let m = format!(
                "الدالة «{}» ليست في المستوى الأعلى من ملفها",
                func.get().name
            );
            return Err(bad(
                cx,
                m,
                "انقلها خارج الدوال والأصناف، وسمّها، وأعطها ما تحتاجه معاملات",
            ));
        };
        // دالة أعادها مزخرف مكتوب في ملف آخر: الملف المهم ملف الوحدة التي فيها الاسم.
        let file = match func.get().module == module {
            true => func.get().info.head.file,
            false => match cx.rt.modules[module.0 as usize].program.stmts.first() {
                Some(s) => s.span.file,
                None => func.get().info.head.file,
            },
        };
        if let Some(root) = cx.handle(h, CLOSED, |c: &mut Crew| c.roots.get(&file).cloned())? {
            return Ok(Callee::Named(root, name));
        }
        let kind = if dad_loader::is_std(&cx.rt.sm.file(file).name) {
            RootKind::Std
        } else if cx.rt.is_main(module) {
            RootKind::Main
        } else {
            RootKind::File
        };
        let source = cx.rt.sm.file(file);
        let root = Arc::new(Root {
            name: source.name.clone(),
            src: source.src.as_str().into(),
            kind,
        });
        cx.handle(h, CLOSED, |c: &mut Crew| c.roots.insert(file, root.clone()))?;
        Ok(Callee::Named(root, name))
    }

    /// يضع عملاً في الطابور، ويرجع مقبضه.
    #[dad_function("_كلف")]
    fn submit(
        cx: &mut Cx,
        #[ar("المجمّع")] h: Gc<Handle>,
        #[ar("الدالة")] f: Value,
        #[ar("القيم")] values: Value,
    ) -> Eval<Value> {
        let callee = callee(cx, h, &f)?;
        let mut packed = vec![];
        for v in cx.collect(&values)? {
            packed.push(pack(&v, "القيمة", cx.a.span)?);
        }
        let slot = Arc::new(Slot::default());
        let queue = cx.handle(h, CLOSED, |c: &mut Crew| c.queue.clone())?;
        lock(&queue.state).0.push_back(Job {
            callee,
            values: packed,
            slot: slot.clone(),
        });
        queue.wake.notify_one();
        Ok(Handle::holding("عمل", slot))
    }

    fn slot(cx: &Cx, h: Gc<Handle>) -> Eval<Arc<Slot>> {
        cx.handle(h, "العمل", |s: &mut Arc<Slot>| s.clone())
    }

    /// هل انتهى العمل؟
    #[dad_function("_انتهى")]
    fn done(cx: &mut Cx, #[ar("العمل")] h: Gc<Handle>) -> Eval<bool> {
        Ok(lock(&slot(cx, h)?.progress).done)
    }

    /// ينتظر العمل ويرجع ناتجه أو يرفع خطأه. يُستدعى مرة واحدة لكل عمل.
    #[dad_function("_ناتج_عمل")]
    fn result(cx: &mut Cx, #[ar("العمل")] h: Gc<Handle>) -> Eval<Value> {
        let s = slot(cx, h)?;
        cx.rt.flush();
        let at = cx.a.span;
        let outcome = loop {
            let p = lock(&s.progress);
            let (mut p, _) = s
                .ready
                .wait_timeout_while(p, Duration::from_millis(25), |p| !p.done)
                .unwrap_or_else(|e| e.into_inner());
            if p.done {
                break p.outcome.take();
            }
            drop(p);
            cx.rt.tick(at)?;
        };
        match outcome {
            Some(Outcome::Value(v)) => v.unpack(cx.rt, at),
            Some(Outcome::Failed(f)) => Err(raised(*f, at)),
            Some(Outcome::Cancelled) | None => {
                let r: Box<Raise> = cx
                    .error(
                        ErrorCode::USER_ERROR,
                        "أُلغي العمل قبل أن يكتمل",
                        "كنا ننتظره هنا",
                    )
                    .into();
                Err(r.class("خطأ_ملغى"))
            }
        }
    }

    /// حدث يقع عندما ينتهي العمل، لحلقة الأحداث.
    #[dad_function("_حدث_عمل")]
    fn event(cx: &mut Cx, #[ar("العمل")] h: Gc<Handle>) -> Eval<i64> {
        let s = slot(cx, h)?;
        let (id, tell) = background::promise();
        let mut p = lock(&s.progress);
        if p.done {
            drop(p);
            tell();
        } else {
            p.tell = Some(tell);
        }
        Ok(id)
    }

    /// لا يبدأ إن كان في الطابور، ويوقف العامل إن كان يعمل.
    #[dad_function("_ألغ_عمل")]
    fn cancel(cx: &mut Cx, #[ar("العمل")] h: Gc<Handle>) -> Eval<()> {
        slot(cx, h)?.cancel();
        Ok(())
    }

    /// لا عمل جديداً. ما في الطابور يكتمل.
    #[dad_function("_سرح")]
    fn close(_cx: &mut Cx, #[ar("المجمّع")] h: Gc<Handle>) -> Eval<()> {
        *h.data.borrow_mut() = None;
        Ok(())
    }
}

pub use module::MODULE;
