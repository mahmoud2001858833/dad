//! عمل ينتظر الشبكة أو القرص في خيط آخر، فيبقى البرنامج يستجيب لـ Ctrl+C.
//!
//! الكومة ملك خيطها، فلا تعبر قيم ضاد إلى الخيط الآخر: نأخذ منها أنواع Rust قبل البدء، ونبني
//! الناتج منها بعد الرجوع. حلقة الأحداث تستعمل هذا أيضاً: `start` تبدأ العمل، و`next` تعطي ما انتهى.

use dad_diagnostics::ErrorCode;
use dad_host::time::Instant;
use dad_runtime::bridge::Cx;
use dad_runtime::{Eval, Raise, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

/// كم ننتظر قبل أن نفحص Ctrl+C.
const STEP: Duration = Duration::from_millis(25);
/// أكثر عدد خيوط تعمل معاً. ما زاد ينتظر دوره.
const MOST: usize = 256;

type Work = Box<dyn FnOnce() + Send>;
/// يبني الناتج في خيط البرنامج.
pub type Finish = Box<dyn FnOnce(&mut Cx) -> Eval<Value> + Send>;

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Work>,
    idle: usize,
    threads: usize,
}

#[derive(Default)]
struct Pool {
    queue: Mutex<Queue>,
    wake: Condvar,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(Pool::default)
}

fn submit(work: Work) {
    // لا خيوط في المتصفح: العمل يتم هنا، ومن ينتظره يجده جاهزاً.
    if dad_host::IN_BROWSER {
        return work();
    }
    let pool = pool();
    let mut q = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
    q.waiting.push_back(work);
    if q.idle >= q.waiting.len() || q.threads >= MOST {
        pool.wake.notify_one();
        return;
    }
    q.threads += 1;
    drop(q);
    let made = std::thread::Builder::new()
        .name("dad-io".into())
        .spawn(move || worker(pool));
    if made.is_err() {
        let mut q = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.threads -= 1;
        // لا خيط جديد ولا خيط قديم: نعمله هنا، فلا يبقى معلقاً.
        if q.threads == 0 {
            let work = q.waiting.pop_front();
            drop(q);
            if let Some(work) = work {
                work();
            }
        }
    }
}

fn worker(pool: &Pool) {
    let mut q = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(work) = q.waiting.pop_front() {
            drop(q);
            work();
            q = pool.queue.lock().unwrap_or_else(|e| e.into_inner());
            continue;
        }
        q.idle += 1;
        let waited = pool.wake.wait_timeout(q, Duration::from_secs(10));
        let (guard, time) = waited.unwrap_or_else(|e| e.into_inner());
        q = guard;
        q.idle -= 1;
        if time.timed_out() && q.waiting.is_empty() {
            q.threads -= 1;
            return;
        }
    }
}

fn crashed(cx: &Cx) -> Box<Raise> {
    cx.error(ErrorCode::NETWORK, "توقف خيط العمل فجأة", "هنا")
        .into()
}

/// يعمل العمل في خيط آخر وينتظره.
pub fn run<T: Send + 'static>(cx: &mut Cx, work: impl FnOnce() -> T + Send + 'static) -> Eval<T> {
    cx.rt.flush();
    let (send, get) = channel();
    submit(Box::new(move || {
        let _ = send.send(work());
    }));
    if dad_host::IN_BROWSER {
        return get.try_recv().map_err(|_| crashed(cx));
    }
    loop {
        match get.recv_timeout(STEP) {
            Ok(v) => return Ok(v),
            Err(RecvTimeoutError::Timeout) => {
                let at = cx.span();
                cx.rt.tick(at)?;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(crashed(cx)),
        }
    }
}

// ───── ما تنتظره حلقة الأحداث ─────

/// يُرفع حين لا يعود أحد ينتظر الناتج.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

struct Jobs {
    send: Sender<(i64, Finish)>,
    get: Receiver<(i64, Finish)>,
    last: i64,
    /// لكل عمل لم ينته: علامة إلغائه.
    running: std::collections::HashMap<i64, Cancel>,
}

thread_local! {
    static JOBS: RefCell<Jobs> = RefCell::new({
        let (send, get) = channel();
        Jobs { send, get, last: 0, running: Default::default() }
    });
}

/// رقم لحدث جديد. المؤقتات والأعمال تتقاسم الأرقام.
pub fn new_id() -> i64 {
    JOBS.with_borrow_mut(|j| {
        j.last += 1;
        j.last
    })
}

/// هل بقي عمل لم ينته؟
pub fn busy() -> bool {
    JOBS.with_borrow(|j| !j.running.is_empty())
}

/// يبدأ عملاً ويرجع رقمه.
pub fn start(work: impl FnOnce(&Cancel) -> Finish + Send + 'static) -> i64 {
    let cancel = Cancel::default();
    let id = new_id();
    let send = JOBS.with_borrow_mut(|j| {
        j.running.insert(id, cancel.clone());
        j.send.clone()
    });
    /// يخبر الحلقة حتى لو انهار العمل، فلا تنتظره إلى الأبد.
    struct Report(Option<Finish>, i64, Sender<(i64, Finish)>);
    impl Drop for Report {
        fn drop(&mut self) {
            let finish = self
                .0
                .take()
                .unwrap_or_else(|| Box::new(|cx| Err(crashed(cx))));
            let _ = self.2.send((self.1, finish));
        }
    }
    submit(Box::new(move || {
        let mut report = Report(None, id, send);
        if !cancel.cancelled() {
            report.0 = Some(work(&cancel));
        }
    }));
    id
}

/// حدث يقع حين تُستدعى الدالة التي مع رقمه، من أي خيط. لا ناتج له.
pub fn promise() -> (i64, Box<dyn FnOnce() + Send>) {
    let (id, tell, _) = promise_until_cancelled();
    (id, tell)
}

/// كـ [`promise`]، ومعها علامة تُرفع حين لا يعود أحد ينتظر الحدث.
pub fn promise_until_cancelled() -> (i64, Box<dyn FnOnce() + Send>, Cancel) {
    let id = new_id();
    let gone = Cancel::default();
    let send = JOBS.with_borrow_mut(|j| {
        j.running.insert(id, gone.clone());
        j.send.clone()
    });
    let tell = move || {
        let _ = send.send((id, Box::new(|_: &mut Cx| Ok(Value::Null)) as Finish));
    };
    (id, Box::new(tell), gone)
}

pub fn cancel(id: i64) {
    JOBS.with_borrow_mut(|j| {
        if let Some(c) = j.running.remove(&id) {
            c.0.store(true, Ordering::Relaxed);
        }
    });
}

/// أول عمل ينتهي قبل المهلة ولم يُلغَ. بلا مهلة ننتظر حتى ينتهي واحد.
pub fn next(cx: &mut Cx, wait: Option<Duration>) -> Eval<Option<(i64, Finish)>> {
    let until = wait.map(|w| Instant::now() + w);
    loop {
        let left = until.map_or(STEP, |u| {
            u.saturating_duration_since(Instant::now()).min(STEP)
        });
        let got = JOBS.with_borrow_mut(|j| {
            let (id, finish) = match left.is_zero() {
                true => j.get.try_recv().ok()?,
                false if dad_host::IN_BROWSER => match j.get.try_recv() {
                    Ok(done) => done,
                    Err(_) => {
                        dad_host::time::sleep(left);
                        return None;
                    }
                },
                false => j.get.recv_timeout(left).ok()?,
            };
            // عمل أُلغي لا ينتظره أحد.
            Some(j.running.remove(&id).map(|_| (id, finish)))
        });
        match got {
            Some(Some(done)) => return Ok(Some(done)),
            Some(None) => continue,
            None => {}
        }
        let at = cx.span();
        cx.rt.tick(at)?;
        if until.is_some_and(|u| Instant::now() >= u) {
            return Ok(None);
        }
    }
}
