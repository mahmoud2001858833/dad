//! خادم HTTP/1.1 بخيط لكل اتصال.
//!
//! البرنامج يعمل في خيط واحد، فلا ينتظر زائراً أبداً: كل اتصال يقرأ طلبه كاملاً في خيطه، بمهلة
//! وحدود، ثم يضعه في الطابور وينتظر الرد. زائر سكت في منتصف طلبه يشغل خيطه وحده.

use crate::http::{Got, Headers};
use crate::live::{self, Feed, Next, Socket};
use crate::reload;
use crate::socket::Frames;
use dad_host::fs::File;
use std::collections::{HashMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// أطول سطر أول وترويسات معاً.
const HEAD: usize = 32 << 10;
/// أكثر عدد ترويسات.
const FIELDS: usize = 100;
/// أبطأ سرعة نقبلها بعد انتهاء المهلة، بالبايت في الثانية.
const SLOWEST: u64 = 1 << 10;
/// كم ننتظر عند الإيقاف وصول الردود التي بدأت.
const FAREWELL: Duration = Duration::from_secs(10);
/// كل كم نتأكد أن من ننتظر أن نرسل إليه لم يذهب.
const GLANCE: Duration = Duration::from_secs(1);
/// كل كم مرة من هذه نرسل نبضة، فلا يقطع وسيط اتصالاً ساكتاً.
const BEAT: u32 = 15;
/// كل كم ننظر هل تغير ملف، مع `dad run --watch`.
const LOOK: Duration = Duration::from_millis(300);

#[derive(Clone, Copy)]
pub struct Limits {
    /// أكبر محتوى لطلب، بالبايت.
    pub body: u64,
    /// أكثر عدد اتصالات مفتوحة معاً.
    pub connections: usize,
    /// كم ننتظر زائراً ساكتاً.
    pub wait: Duration,
    /// هل نضيف [`SAFE_HEADERS`]؟
    pub safe_headers: bool,
}

/// ما نضيفه إلى كل رد لم يذكره. الأولى تمنع المتصفح من تخمين نوع ملف رفعه زائر فيشغّله، والثانية
/// تمنع موقعاً آخر من عرض صفحتنا داخله ليخدع من يضغط، والثالثة لا ترسل إليه الرابط كاملاً.
const SAFE_HEADERS: &[(&str, &str)] = &[
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "SAMEORIGIN"),
    ("Referrer-Policy", "strict-origin-when-cross-origin"),
];

fn add_safe(headers: &mut Headers) {
    for (k, v) in SAFE_HEADERS {
        if !headers.iter().any(|(had, _)| had.eq_ignore_ascii_case(k)) {
            headers.push((k.to_string(), v.to_string()));
        }
    }
}

/// محتوى الرد.
pub enum Body {
    Bytes(Vec<u8>),
    /// من مكانه الحالي، بهذا الطول. يُقرأ أثناء الإرسال، فملف كبير لا يملأ الذاكرة.
    File(File, u64),
    /// يبقى مفتوحاً، ويُرسل ما يوضع في الطابور.
    Stream(Arc<Feed>),
    /// لم يعد الاتصال HTTP.
    Socket(Arc<Socket>),
}

/// اتصال يبقى مفتوحاً حتى نغلقه.
enum Open {
    Stream(Arc<Feed>),
    Socket(Arc<Socket>),
}

impl Open {
    fn end(&self) {
        match self {
            Open::Stream(f) => f.end(),
            // «ذاهب»: المتصفح يعرف أن الخادم أُغلق.
            Open::Socket(s) => s.close(1001, ""),
        }
    }
}

struct Answer {
    status: u16,
    headers: Headers,
    body: Body,
}

/// طلب ينتظر الرد. إن أُهمل بلا رد أُغلق اتصاله.
pub struct Handed {
    answer: SyncSender<Answer>,
    shared: Arc<Shared>,
}

impl Handed {
    /// يسلّم الرد لخيط الاتصال، ولا ينتظر وصوله.
    pub fn respond(self, status: u16, headers: Headers, body: Body) {
        self.shared.lock().leaving += 1;
        let answer = Answer {
            status,
            headers,
            body,
        };
        if self.answer.send(answer).is_err() {
            self.shared.left();
        }
    }
}

#[derive(Default)]
struct State {
    /// طلبات كاملة لم يأخذها البرنامج بعد.
    waiting: VecDeque<Got>,
    connections: HashMap<u64, Arc<Connection>>,
    /// ما يبقى مفتوحاً منها.
    open: HashMap<u64, Open>,
    last: u64,
    /// ردود سلّمها البرنامج ولم تُكتب كلها بعد.
    leaving: usize,
    /// اتصالات تنتظر خيطاً، والخيوط الفارغة.
    fresh: VecDeque<Fresh>,
    idle: usize,
}

struct Fresh {
    _mine: Leave,
    connection: Arc<Connection>,
    from: SocketAddr,
}

struct Shared {
    state: Mutex<State>,
    /// وصل طلب.
    arrived: Condvar,
    /// وصل اتصال، وهناك خيط فارغ.
    joined: Condvar,
    /// كُتب رد.
    written: Condvar,
    limits: Limits,
    closing: AtomicBool,
    started: Instant,
}

struct Connection {
    stream: TcpStream,
    /// متى بدأنا ننتظر من الزائر شيئاً، وصفر حين ينتظر هو ردنا. بالمللي ثانية.
    reading: AtomicU64,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn left(&self) {
        self.lock().leaving -= 1;
        self.written.notify_all();
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64 + 1
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// اتصال سيبقى مفتوحاً. ربع الاتصالات يبقى لمن يطلب صفحة، فخطأ إن امتلأ الباقي.
    fn keep_open(&self, id: u64, what: Open) -> bool {
        let mut s = self.lock();
        if self.closing() || (s.open.len() + 1) * 4 > (self.limits.connections * 3).max(4) {
            return false;
        }
        s.open.insert(id, what);
        true
    }

    /// يغلق أقدم اتصال لم يصل منه طلب كامل، ليتسع المكان لغيره.
    fn evict(&self) -> bool {
        let s = self.lock();
        let oldest = s
            .connections
            .iter()
            .map(|(id, c)| (c.reading.load(Ordering::Relaxed), *id))
            .filter(|(since, _)| *since > 0)
            .min();
        let Some((_, id)) = oldest else { return false };
        let c = &s.connections[&id];
        c.reading.store(0, Ordering::Relaxed);
        let _ = c.stream.shutdown(Shutdown::Both);
        true
    }
}

pub struct Server {
    shared: Arc<Shared>,
    address: SocketAddr,
    accepting: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Server {
    pub fn open(host: &str, port: u16, limits: Limits) -> io::Result<Server> {
        let listener = TcpListener::bind((host, port))?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            arrived: Condvar::new(),
            joined: Condvar::new(),
            written: Condvar::new(),
            limits,
            closing: AtomicBool::new(false),
            started: Instant::now(),
        });
        let mine = shared.clone();
        let accepting = std::thread::Builder::new()
            .name("dad-accept".into())
            .spawn(move || accept(&listener, &mine))?;
        Ok(Server {
            shared,
            address,
            accepting: Mutex::new(Some(accepting)),
        })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// الطلب التالي، بعد وصوله كاملاً.
    pub fn next(&self, wait: Duration) -> Option<Got> {
        let until = Instant::now() + wait;
        let mut s = self.shared.lock();
        loop {
            if let Some(got) = s.waiting.pop_front() {
                return Some(got);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || self.shared.closing() {
                return None;
            }
            let woken = self.shared.arrived.wait_timeout(s, left);
            s = woken.unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// يتوقف عن الاستماع، وينتظر الردود التي بدأت.
    pub fn close(&self) {
        let accepting = self.accepting.lock().unwrap_or_else(|e| e.into_inner());
        let Some(accepting) = { accepting }.take() else {
            return;
        };
        self.shared.closing.store(true, Ordering::Release);
        // الخيط نائم في accept، ويوقظه اتصال منا.
        let mut me = self.address;
        if me.ip().is_unspecified() {
            me.set_ip(match me {
                SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
            });
        }
        if TcpStream::connect_timeout(&me, Duration::from_secs(1)).is_ok() {
            let _ = accepting.join();
        }
        let until = Instant::now() + FAREWELL;
        let mut s = self.shared.lock();
        // من لم يأخذه البرنامج يُهمل، فيُغلق اتصاله. والإهمال خارج القفل.
        let dropped = (std::mem::take(&mut s.waiting), std::mem::take(&mut s.fresh));
        drop(s);
        drop(dropped);
        self.shared.joined.notify_all();
        s = self.shared.lock();
        // ما وُضع في طوابيرهم يصل قبل أن نغلق.
        for o in s.open.values() {
            o.end();
        }
        while s.leaving > 0 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let woken = self.shared.written.wait_timeout(s, left);
            s = woken.unwrap_or_else(|e| e.into_inner()).0;
        }
        for c in s.connections.values() {
            if c.reading.load(Ordering::Relaxed) > 0 {
                let _ = c.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.close();
    }
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    loop {
        let stream = listener.accept();
        if shared.closing() {
            return;
        }
        let Ok((stream, from)) = stream else {
            // غالباً بلغ البرنامج حد الملفات المفتوحة في النظام.
            shared.evict();
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        let open = shared.lock().connections.len();
        if open >= shared.limits.connections && !shared.evict() {
            // كل الاتصالات تنتظر رد البرنامج. هذا الرد القصير لا ينتظر أحداً.
            let _ = stream.set_nonblocking(true);
            let _ = (&stream).write_all(&head(503, &[], 0, false));
            continue;
        }
        let connection = Arc::new(Connection {
            stream,
            reading: AtomicU64::new(shared.now()),
        });
        let mut s = shared.lock();
        s.last += 1;
        let id = s.last;
        s.connections.insert(id, connection.clone());
        s.fresh.push_back(Fresh {
            _mine: Leave(shared.clone(), id),
            connection,
            from,
        });
        // إنشاء خيط لكل اتصال أبطأ بالخُمس، فالخيط يخدم اتصالاً بعد اتصال.
        if s.idle >= s.fresh.len() {
            drop(s);
            shared.joined.notify_one();
            continue;
        }
        drop(s);
        let mine = shared.clone();
        let made = std::thread::Builder::new()
            .name("dad-http".into())
            .stack_size(256 << 10)
            .spawn(move || worker(&mine));
        if made.is_err() {
            let last = shared.lock().fresh.pop_back();
            drop(last);
        }
    }
}

fn worker(shared: &Arc<Shared>) {
    let mut s = shared.lock();
    loop {
        if let Some(fresh) = s.fresh.pop_front() {
            drop(s);
            serve(shared, &fresh.connection, fresh.from, fresh._mine.1);
            drop(fresh);
            s = shared.lock();
            continue;
        }
        if shared.closing() {
            return;
        }
        s.idle += 1;
        let woken = shared.joined.wait_timeout(s, Duration::from_secs(10));
        let (guard, time) = woken.unwrap_or_else(|e| e.into_inner());
        s = guard;
        s.idle -= 1;
        if time.timed_out() && s.fresh.is_empty() {
            return;
        }
    }
}

/// يشطب الاتصال حين ينتهي خيطه، ولو انهار.
struct Leave(Arc<Shared>, u64);

impl Drop for Leave {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.connections.remove(&self.1);
        s.open.remove(&self.1);
    }
}

fn serve(shared: &Arc<Shared>, c: &Arc<Connection>, from: SocketAddr, id: u64) {
    let limits = &shared.limits;
    let _ = c.stream.set_nodelay(true);
    let _ = c.stream.set_read_timeout(Some(limits.wait));
    let _ = c.stream.set_write_timeout(Some(limits.wait));
    let from = from.ip().to_canonical().to_string();
    let mut incoming = Incoming::new(&c.stream, *limits);
    loop {
        let request = match incoming.next() {
            Ok(Some(r)) => r,
            Ok(None) => return,
            Err(status) => {
                if (&c.stream).write_all(&head(status, &[], 0, false)).is_ok() {
                    part(&c.stream);
                }
                return;
            }
        };
        // من هنا ينتظر الزائر، فلا نغلق اتصاله لنوسع لغيره. وإن سبقنا الإغلاق فلا أحد يسمع.
        if c.reading.swap(0, Ordering::Relaxed) == 0 {
            return;
        }
        let bare = request.method == "HEAD";
        if let Some(live) = reload::on() {
            if request.url == reload::SCRIPT_AT {
                let kind = "text/javascript; charset=utf-8".to_owned();
                let answer = Answer {
                    status: 200,
                    headers: vec![("Content-Type".into(), kind)],
                    body: Body::Bytes(reload::SCRIPT.into()),
                };
                let _ = send(&c.stream, answer, bare, false, limits.wait);
                return;
            }
            if request.url == reload::EVENTS_AT {
                return watch_files(shared, &c.stream, live);
            }
        }
        let (answer, answered) = sync_channel(1);
        let handed = Handed {
            answer,
            shared: shared.clone(),
        };
        // هنا لا في خيط البرنامج: محتوى كبير يأخذ وقتاً.
        let text = match request.files() {
            true => String::new(),
            false => String::from_utf8_lossy(&request.body).into_owned(),
        };
        let mut s = shared.lock();
        if shared.closing() {
            drop(s);
            let _ = (&c.stream).write_all(&head(503, &[], 0, false));
            return part(&c.stream);
        }
        let asked = reload::on().map(|live| (live, request.headers.clone()));
        s.waiting.push_back(Got {
            handed,
            method: request.method,
            url: request.url,
            headers: request.headers,
            text,
            body: request.body,
            from: from.clone(),
        });
        let crowded = s.connections.len() * 4 > limits.connections * 3;
        drop(s);
        shared.arrived.notify_one();
        let Ok(mut answer) = answered.recv() else {
            let _ = (&c.stream).write_all(&head(503, &[], 0, false));
            return;
        };
        let keep = request.keep && !crowded && !shared.closing();
        if limits.safe_headers {
            add_safe(&mut answer.headers);
        }
        match answer.body {
            Body::Stream(feed) if !bare => {
                if shared.keep_open(id, Open::Stream(feed.clone())) {
                    let _ = stream(
                        &c.stream,
                        answer.status,
                        &answer.headers,
                        &feed,
                        limits.wait,
                    );
                } else {
                    let _ = (&c.stream).write_all(&head(503, &[], 0, false));
                }
                feed.end();
                return shared.left();
            }
            Body::Socket(socket) => {
                if !shared.keep_open(id, Open::Socket(socket.clone())) {
                    let _ = (&c.stream).write_all(&head(503, &[], 0, false));
                    socket.out.end();
                    socket.finish();
                    return shared.left();
                }
                let frames = Frames {
                    stream: &c.stream,
                    rest: std::mem::take(&mut incoming.rest),
                    most: limits.body,
                    wait: limits.wait,
                };
                return talk(shared, c, &answer.headers, &socket, frames);
            }
            _ => {}
        }
        if let Some((live, asked)) = asked {
            live.add_to(&asked, answer.status, &answer.headers, &mut answer.body);
        }
        let sent = send(&c.stream, answer, bare, keep, limits.wait);
        shared.left();
        if sent.is_err() || !keep {
            return;
        }
        c.reading.store(shared.now(), Ordering::Relaxed);
        if shared.closing() {
            return;
        }
    }
}

/// ترويسات رد لا نهاية معروفة له.
fn open_head(status: u16, headers: &Headers, connection: &str) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    add_headers(&mut out, headers);
    out.push_str(&format!("Connection: {connection}\r\n\r\n"));
    out.into_bytes()
}

/// هل أغلق الزائر جهته؟
fn gone(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let seen = stream.peek(&mut [0]);
    let gone = match seen {
        Ok(n) => n == 0,
        Err(e) => e.kind() != ErrorKind::WouldBlock,
    };
    stream.set_nonblocking(false).is_err() || gone
}

/// يرسل ما في الطابور حتى ينتهي، أو يذهب الزائر.
fn stream(
    mut to: &TcpStream,
    status: u16,
    headers: &Headers,
    feed: &Feed,
    wait: Duration,
) -> io::Result<()> {
    let head = open_head(status, headers, "close");
    write(&mut to, &head, &mut Pace::new(wait))?;
    let mut quiet = 0;
    loop {
        match feed.next(GLANCE) {
            Next::Piece(p) => {
                quiet = 0;
                write(&mut to, &p, &mut Pace::new(wait))?;
            }
            Next::Quiet if gone(to) => return Ok(()),
            Next::Quiet => {
                quiet += 1;
                if quiet % BEAT == 0 {
                    // تعليق في SSE، يتجاهله المتصفح.
                    write(&mut to, b":\n\n", &mut Pace::new(wait))?;
                }
            }
            Next::End => return Ok(()),
        }
    }
}

/// مقبس: هذا الخيط يقرأ، وآخر يكتب.
fn talk(
    shared: &Arc<Shared>,
    c: &Arc<Connection>,
    headers: &Headers,
    socket: &Arc<Socket>,
    mut frames: Frames<&TcpStream>,
) {
    let wait = shared.limits.wait;
    let head = open_head(101, headers, "Upgrade");
    let started = write(&mut &c.stream, &head, &mut Pace::new(wait));
    let spawned = started.and_then(|()| {
        let (shared, socket, c) = (shared.clone(), socket.clone(), c.clone());
        std::thread::Builder::new()
            .name("dad-socket".into())
            .stack_size(128 << 10)
            .spawn(move || {
                let mut to = &c.stream;
                loop {
                    let sent = match socket.out.next(Duration::from_secs(3600)) {
                        Next::Piece(p) => write(&mut to, &p, &mut Pace::new(wait)),
                        Next::Quiet => Ok(()),
                        Next::End => break,
                    };
                    if sent.is_err() {
                        // يوقظ خيط القراءة.
                        let _ = to.shutdown(Shutdown::Both);
                        break;
                    }
                }
                socket.out.end();
                let _ = to.shutdown(Shutdown::Write);
                shared.left();
            })
    });
    let Ok(writer) = spawned else {
        socket.out.end();
        socket.finish();
        return shared.left();
    };
    frames.run(socket);
    let _ = writer.join();
    part(&c.stream);
}

/// صفحة مفتوحة أثناء التطوير: نخبرها حين يتغير ملف.
fn watch_files(shared: &Shared, mut to: &TcpStream, live: &reload::Live) {
    let kind = ("Content-Type".to_owned(), "text/event-stream".to_owned());
    let fresh = ("Cache-Control".to_owned(), "no-store".to_owned());
    let mut out = open_head(200, &vec![kind, fresh], "close");
    out.extend_from_slice(b"retry: 300\n\n");
    let mut told = String::new();
    while !shared.closing() {
        let now = live.stamp();
        if now != told {
            out.extend_from_slice(&live::event("", &now));
            told = now;
        }
        if write(&mut to, &out, &mut Pace::new(shared.limits.wait)).is_err() || gone(to) {
            return;
        }
        out.clear();
        std::thread::sleep(LOOK);
    }
}

/// إغلاق مقبس فيه ما لم نقرأه يقطع الاتصال قبل أن يصل ردنا. نقول إننا انتهينا، ونقرأ القليل الباقي.
fn part(mut stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let until = Instant::now() + Duration::from_secs(2);
    let mut chunk = [0; 4096];
    for _ in 0..256 {
        if !matches!(stream.read(&mut chunk), Ok(1..)) || Instant::now() > until {
            return;
        }
    }
}

// ───── القراءة ─────

/// طلب كامل.
struct Whole {
    method: String,
    url: String,
    headers: Headers,
    body: Vec<u8>,
    /// هل يبقى الاتصال لطلب آخر؟
    keep: bool,
}

impl Whole {
    /// نموذج فيه ملفات.
    fn files(&self) -> bool {
        let start = b"multipart/";
        let kind = all(&self.headers, "content-type").next();
        let kind = kind.and_then(|k| k.as_bytes().get(..start.len()));
        kind.is_some_and(|k| k.eq_ignore_ascii_case(start))
    }
}

/// كم بقي لزائر بطيء: المهلة، ثم أقل سرعة نقبلها.
pub struct Pace {
    start: Instant,
    wait: Duration,
    moved: u64,
}

impl Pace {
    pub fn new(wait: Duration) -> Pace {
        Pace {
            start: Instant::now(),
            wait,
            moved: 0,
        }
    }

    pub fn late(&mut self, bytes: usize) -> bool {
        self.moved += bytes as u64;
        self.start.elapsed() > self.wait + Duration::from_secs(self.moved / SLOWEST)
    }
}

/// يقرأ الطلبات من اتصال واحداً بعد واحد. الخطأ رقم حالة يُرد به ثم يُغلق الاتصال.
struct Incoming<S> {
    stream: S,
    limits: Limits,
    /// ما وصل ولم نستعمله.
    rest: Vec<u8>,
}

/// انقطع الاتصال أو سكت.
fn broken(e: &io::Error) -> u16 {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => 408,
        _ => 400,
    }
}

impl<S: Read + Write> Incoming<S> {
    fn new(stream: S, limits: Limits) -> Self {
        Incoming {
            stream,
            limits,
            rest: vec![],
        }
    }

    /// يزيد `rest`. صفر إن أغلق الزائر جهته.
    fn more(&mut self) -> io::Result<usize> {
        let mut chunk = [0; 8 << 10];
        loop {
            match self.stream.read(&mut chunk) {
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
                Ok(n) => {
                    self.rest.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
            }
        }
    }

    /// الطلب التالي، أو None إن انتهى الاتصال بين طلبين.
    fn next(&mut self) -> Result<Option<Whole>, u16> {
        let mut pace = Pace::new(self.limits.wait);
        let mut seen = 0;
        let end = loop {
            // بعض العملاء يترك سطراً فارغاً بعد محتوى الطلب السابق.
            let blank = self.rest.iter().take_while(|b| b"\r\n".contains(b)).count();
            if blank > 0 {
                self.rest.drain(..blank);
                seen = 0;
            }
            let from = usize::saturating_sub(seen, 3);
            if let Some(at) = self.rest[from..].windows(4).position(|w| w == b"\r\n\r\n") {
                break from + at + 4;
            }
            seen = self.rest.len();
            if seen > HEAD {
                return Err(431);
            }
            let quiet = self.rest.is_empty();
            match self.more() {
                Ok(0) | Err(_) if quiet => return Ok(None),
                Ok(0) => return Err(400),
                Err(e) => return Err(broken(&e)),
                Ok(_) if quiet => pace = Pace::new(self.limits.wait),
                // الترويسات قليلة، فلها المهلة وحدها بلا زيادة.
                Ok(_) if pace.late(0) => return Err(408),
                Ok(_) => {}
            }
        };
        if end > HEAD {
            return Err(431);
        }
        let head: Vec<u8> = self.rest.drain(..end).collect();
        let mut fields = [httparse::EMPTY_HEADER; FIELDS];
        let mut request = httparse::Request::new(&mut fields);
        match request.parse(&head) {
            Ok(httparse::Status::Complete(n)) if n == end => {}
            Err(httparse::Error::TooManyHeaders) => return Err(431),
            _ => return Err(400),
        }
        let method = request.method.unwrap_or_default().to_owned();
        let url = target(request.path.unwrap_or_default()).ok_or(400u16)?;
        let modern = request.version == Some(1);
        let mut headers: Headers = vec![];
        for h in request.headers.iter() {
            let name = h.name.to_ascii_lowercase();
            headers.push((name, String::from_utf8_lossy(h.value).trim().to_owned()));
        }
        let framing = framing(&headers, modern)?;
        if let Framing::Length(n) = framing {
            if n > self.limits.body {
                return Err(413);
            }
        }
        let expects = all(&headers, "expect").any(|v| v.eq_ignore_ascii_case("100-continue"));
        if expects && modern && self.rest.is_empty() && !matches!(framing, Framing::Length(0)) {
            let go = self.stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
            go.map_err(|e| broken(&e))?;
        }
        let body = match framing {
            Framing::Length(n) => self.take(n as usize)?,
            Framing::Chunked => self.chunks()?,
        };
        let says = |word: &str| {
            all(&headers, "connection")
                .flat_map(|v| v.split(','))
                .any(|v| v.trim().eq_ignore_ascii_case(word))
        };
        let keep = match modern {
            true => !says("close"),
            false => says("keep-alive"),
        };
        Ok(Some(Whole {
            method,
            url,
            headers: joined(headers),
            body,
            keep,
        }))
    }

    /// يقرأ حتى يصبح في `rest` هذا العدد من البايتات. الذاكرة تكبر مع ما وصل، لا مع ما وُعدنا به.
    fn fill(&mut self, n: usize, pace: &mut Pace) -> Result<(), u16> {
        while self.rest.len() < n {
            match self.more() {
                Ok(0) => return Err(400),
                Ok(got) if pace.late(got) => return Err(408),
                Ok(_) => {}
                Err(e) => return Err(broken(&e)),
            }
        }
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, u16> {
        if n == 0 {
            return Ok(vec![]);
        }
        let mut pace = Pace::new(self.limits.wait);
        self.fill(n, &mut pace)?;
        let after = self.rest.split_off(n);
        Ok(std::mem::replace(&mut self.rest, after))
    }

    /// سطر ينتهي بـ CRLF، بدونها.
    fn line(&mut self, pace: &mut Pace) -> Result<Vec<u8>, u16> {
        let mut from = 0;
        loop {
            if let Some(at) = self.rest[from..].windows(2).position(|w| w == b"\r\n") {
                let mut line: Vec<u8> = self.rest.drain(..from + at + 2).collect();
                line.truncate(from + at);
                return Ok(line);
            }
            if self.rest.len() > HEAD {
                return Err(400);
            }
            from = self.rest.len().saturating_sub(1);
            self.fill(self.rest.len() + 1, pace)?;
        }
    }

    /// محتوى يصل قطعاً، كل قطعة بعد طولها.
    fn chunks(&mut self) -> Result<Vec<u8>, u16> {
        let mut pace = Pace::new(self.limits.wait);
        let mut body = vec![];
        loop {
            let line = self.line(&mut pace)?;
            let size = line.split(|b| *b == b';').next().unwrap_or_default();
            let size = size.trim_ascii_end();
            if size.is_empty() || size.len() > 15 || !size.iter().all(u8::is_ascii_hexdigit) {
                return Err(400);
            }
            let size = std::str::from_utf8(size).ok();
            let size = size.and_then(|s| u64::from_str_radix(s, 16).ok());
            let size = size.ok_or(400u16)?;
            if size == 0 {
                break;
            }
            if body.len() as u64 + size > self.limits.body {
                return Err(413);
            }
            let size = size as usize;
            self.fill(size + 2, &mut pace)?;
            if &self.rest[size..size + 2] != b"\r\n" {
                return Err(400);
            }
            body.extend_from_slice(&self.rest[..size]);
            self.rest.drain(..size + 2);
        }
        // ترويسات بعد المحتوى: نتجاوزها.
        for _ in 0..=FIELDS {
            if self.line(&mut pace)?.is_empty() {
                return Ok(body);
            }
        }
        Err(431)
    }
}

enum Framing {
    Length(u64),
    Chunked,
}

fn all<'a>(headers: &'a Headers, name: &'static str) -> impl Iterator<Item = &'a str> {
    let named = headers.iter().filter(move |(k, _)| k == name);
    named.map(|(_, v)| v.as_str())
}

/// أين ينتهي المحتوى. إن اختلف فهمنا عن فهم وسيط أمامنا، دخل طلب داخل طلب، فلا نقبل ما يُفهم بطريقتين.
fn framing(headers: &Headers, modern: bool) -> Result<Framing, u16> {
    let mut length = None;
    for v in all(headers, "content-length") {
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return Err(400);
        }
        let n: u64 = v.parse().map_err(|_| 413u16)?;
        if length.is_some_and(|before| before != n) {
            return Err(400);
        }
        length = Some(n);
    }
    let mut coded = all(headers, "transfer-encoding");
    match (coded.next(), coded.next()) {
        (None, _) => Ok(Framing::Length(length.unwrap_or(0))),
        (Some(_), _) if length.is_some() || !modern => Err(400),
        (Some(v), None) if v.eq_ignore_ascii_case("chunked") => Ok(Framing::Chunked),
        _ => Err(501),
    }
}

/// ما بعد اسم الخادم من عنوان الطلب.
fn target(url: &str) -> Option<String> {
    if url.starts_with('/') || url == "*" {
        return Some(url.to_owned());
    }
    // كما يكتبه من يمر بوسيط: http://example.com/صفحة
    let (_, rest) = url.split_once("://")?;
    let at = rest.find(['/', '?']);
    let path = at.map_or("", |at| &rest[at..]);
    match path.starts_with('/') {
        true => Some(path.to_owned()),
        false => Some(format!("/{path}")),
    }
}

/// ترويسة مكررة تصبح واحدة، كما تسمح المواصفة.
fn joined(headers: Headers) -> Headers {
    let mut all: Headers = Vec::with_capacity(headers.len());
    for (k, v) in headers {
        match all.iter_mut().find(|(name, _)| *name == k) {
            Some((_, before)) => {
                before.push_str(if k == "cookie" { "; " } else { ", " });
                before.push_str(&v);
            }
            None => all.push((k, v)),
        }
    }
    all
}

// ───── الكتابة ─────

fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// سطر الحالة والترويسات. ما يحدد نهاية الرد نكتبه نحن وحدنا.
fn head(status: u16, headers: &[(String, String)], length: u64, keep: bool) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    add_headers(&mut out, headers);
    // هاتان الحالتان بلا محتوى، ولا يُذكر له طول.
    if status != 204 && status != 304 {
        out.push_str(&format!("Content-Length: {length}\r\n"));
    }
    out.push_str(match keep {
        true => "Connection: keep-alive\r\n\r\n",
        false => "Connection: close\r\n\r\n",
    });
    out.into_bytes()
}

fn add_headers(out: &mut String, headers: &[(String, String)]) {
    for (k, v) in headers {
        let ours = ["content-length", "transfer-encoding", "connection", "date"];
        if !ours.iter().any(|o| k.eq_ignore_ascii_case(o)) {
            out.push_str(k);
            out.push_str(": ");
            out.push_str(v);
            out.push_str("\r\n");
        }
    }
    let date = httpdate::HttpDate::from(SystemTime::now());
    out.push_str(&format!("Date: {date}\r\n"));
}

fn send(
    mut to: impl Write,
    answer: Answer,
    bare: bool,
    keep: bool,
    wait: Duration,
) -> io::Result<()> {
    let open = matches!(answer.body, Body::Stream(_) | Body::Socket(_));
    let bare = bare || open || matches!(answer.status, 204 | 304);
    let mut pace = Pace::new(wait);
    match answer.body {
        Body::Bytes(bytes) => {
            let mut out = head(answer.status, &answer.headers, bytes.len() as u64, keep);
            if !bare && bytes.len() <= 16 << 10 {
                // معاً في حزمة واحدة.
                out.extend_from_slice(&bytes);
                return write(&mut to, &out, &mut pace);
            }
            write(&mut to, &out, &mut pace)?;
            if !bare {
                write(&mut to, &bytes, &mut pace)?;
            }
            Ok(())
        }
        Body::File(file, len) => {
            let out = head(answer.status, &answer.headers, len, keep);
            write(&mut to, &out, &mut pace)?;
            if bare {
                return Ok(());
            }
            let mut left = file.take(len);
            let mut chunk = vec![0; 64 << 10];
            while left.limit() > 0 {
                match left.read(&mut chunk)? {
                    // قصُر الملف بعد أن ذكرنا طوله: نقطع الاتصال، فيعرف الزائر أنه ناقص.
                    0 => return Err(ErrorKind::UnexpectedEof.into()),
                    n => write(&mut to, &chunk[..n], &mut pace)?,
                }
            }
            Ok(())
        }
        // جواب HEAD: الترويسات وحدها.
        Body::Stream(_) | Body::Socket(_) => write(
            &mut to,
            &head(answer.status, &answer.headers, 0, keep),
            &mut pace,
        ),
    }
}

fn write(to: &mut impl Write, mut bytes: &[u8], pace: &mut Pace) -> io::Result<()> {
    while !bytes.is_empty() {
        match to.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => {
                bytes = &bytes[n..];
                if pace.late(n) {
                    return Err(ErrorKind::TimedOut.into());
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// اتصال يعطي ما كُتب له قطعة قطعة، ويحفظ ما نكتبه.
    struct Fake {
        pieces: VecDeque<Vec<u8>>,
        out: Vec<u8>,
    }

    impl Read for Fake {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            let Some(piece) = self.pieces.front_mut() else {
                return Ok(0);
            };
            let n = piece.len().min(to.len());
            to[..n].copy_from_slice(&piece[..n]);
            piece.drain(..n);
            if piece.is_empty() {
                self.pieces.pop_front();
            }
            Ok(n)
        }
    }

    impl Write for Fake {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.out.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn incoming(text: &[u8], piece: usize) -> Incoming<Fake> {
        let fake = Fake {
            pieces: text.chunks(piece).map(<[u8]>::to_vec).collect(),
            out: vec![],
        };
        let limits = Limits {
            body: 100,
            connections: 1,
            wait: Duration::from_secs(60),
            safe_headers: true,
        };
        Incoming::new(fake, limits)
    }

    /// كل ما يُفهم من النص: «الطريقة العنوان المحتوى»، ثم رقم الحالة إن رُفض.
    fn read(text: &[u8], piece: usize) -> Vec<String> {
        let mut from = incoming(text, piece);
        let mut all = vec![];
        loop {
            match from.next() {
                Ok(Some(r)) => {
                    let body = String::from_utf8_lossy(&r.body).into_owned();
                    all.push(format!("{} {} {body}", r.method, r.url));
                }
                Ok(None) => return all,
                Err(status) => {
                    all.push(status.to_string());
                    return all;
                }
            }
        }
    }

    #[test]
    fn requests_are_understood_however_they_are_cut() {
        for (text, want) in [
            ("GET / HTTP/1.1\r\n\r\n", vec!["GET / "]),
            (
                "POST /a HTTP/1.1\r\nContent-Length: 3\r\n\r\nabcGET /b HTTP/1.1\r\n\r\n",
                vec!["POST /a abc", "GET /b "],
            ),
            // سطر فارغ زائد بين طلبين.
            (
                "POST /a HTTP/1.1\r\nContent-Length: 1\r\n\r\na\r\nGET /b HTTP/1.1\r\n\r\n",
                vec!["POST /a a", "GET /b "],
            ),
            (
                "POST /c HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\nA;x=1\r\n0123456789\r\n0\r\nX: y\r\n\r\nGET /d HTTP/1.1\r\n\r\n",
                vec!["POST /c abc0123456789", "GET /d "],
            ),
            ("GET http://x.com/a?b HTTP/1.1\r\n\r\n", vec!["GET /a?b "]),
            ("GET http://x.com HTTP/1.1\r\n\r\n", vec!["GET / "]),
            ("GET http://x.com?q=/ HTTP/1.1\r\n\r\n", vec!["GET /?q=/ "]),
            // ما يفهمه وسيط بطريقة ونفهمه بأخرى.
            ("POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab", vec!["400"]),
            ("POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\na", vec!["400"]),
            ("POST / HTTP/1.1\r\nContent-Length: 1, 1\r\n\r\na", vec!["400"]),
            (
                "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
                vec!["400"],
            ),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: gzip, chunked\r\n\r\n", vec!["501"]),
            ("POST / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n", vec!["400"]),
            ("GET / HTTP/1.1\r\nTransfer-Encoding : chunked\r\n\r\n", vec!["400"]),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n-1\r\n\r\n", vec!["400"]),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabcd\r\n", vec!["400"]),
            // الحدود.
            ("POST / HTTP/1.1\r\nContent-Length: 101\r\n\r\n", vec!["413"]),
            ("POST / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n", vec!["413"]),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffff\r\n", vec!["413"]),
            // انقطاع.
            ("GET / HTTP/1.1\r\n", vec!["400"]),
            ("POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nab", vec!["400"]),
            ("كلام\r\n\r\n", vec!["400"]),
            ("", vec![]),
        ] {
            for piece in [1, 2, 7, 10_000] {
                assert_eq!(read(text.as_bytes(), piece), want, "{text} على {piece}");
            }
        }
        let long = format!("GET / HTTP/1.1\r\nA: {}\r\n\r\n", "x".repeat(HEAD));
        assert_eq!(read(long.as_bytes(), 1000), ["431"]);
        let many = format!("GET / HTTP/1.1\r\n{}\r\n", "A: b\r\n".repeat(FIELDS + 1));
        assert_eq!(read(many.as_bytes(), 1000), ["431"]);
    }

    #[test]
    fn one_who_asks_before_sending_is_told_to_go_on() {
        let ask = "POST / HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: ";
        for (text, status, wrote) in [
            (
                format!("{ask}2\r\n\r\n"),
                Ok(()),
                "HTTP/1.1 100 Continue\r\n\r\n",
            ),
            // لا ندعوه إلى إرسال ما سنرفضه.
            (format!("{ask}200\r\n\r\n"), Err(413), ""),
        ] {
            let mut from = incoming(text.as_bytes(), 10_000);
            from.stream.pieces.push_back(b"ab".to_vec());
            assert_eq!(
                from.next().map(|r| assert!(r.unwrap().body == b"ab")),
                status
            );
            assert_eq!(from.stream.out, wrote.as_bytes());
        }
    }

    #[test]
    fn repeated_headers_become_one() {
        let text = "GET / HTTP/1.1\r\nCookie: a=1\r\nCookie: b=2\r\nX: 1\r\nx: 2\r\nConnection: x, Close\r\n\r\n";
        let r = incoming(text.as_bytes(), 9).next().unwrap().unwrap();
        let shown: Vec<_> = r.headers.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(shown, ["cookie=a=1; b=2", "x=1, 2", "connection=x, Close"]);
        assert!(!r.keep);
    }

    #[test]
    fn replies_say_where_they_end() {
        let shown = |status, bare, headers: &[(&str, &str)]| {
            let headers = headers.iter().map(|(k, v)| (k.to_string(), v.to_string()));
            let answer = Answer {
                status,
                headers: headers.collect(),
                body: Body::Bytes(b"abc".to_vec()),
            };
            let mut out = vec![];
            send(&mut out, answer, bare, true, Duration::from_secs(60)).unwrap();
            let text = String::from_utf8(out).unwrap();
            let lines = text.split("\r\n").filter(|l| !l.starts_with("Date: "));
            lines.collect::<Vec<_>>().join("|")
        };
        assert_eq!(
            shown(200, false, &[("X", "1"), ("content-length", "9")]),
            "HTTP/1.1 200 OK|X: 1|Content-Length: 3|Connection: keep-alive||abc"
        );
        assert_eq!(
            shown(200, true, &[]),
            "HTTP/1.1 200 OK|Content-Length: 3|Connection: keep-alive||"
        );
        assert_eq!(
            shown(204, false, &[]),
            "HTTP/1.1 204 No Content|Connection: keep-alive||"
        );
    }

    /// مدخلات فاسدة: لا انهيار، ولا محتوى أكبر من الحد، والتقطيع لا يغير الفهم.
    #[test]
    fn damaged_requests() {
        let count: u64 = std::env::var("DAD_FUZZ")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(2000);
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let whole: &[u8] = b"POST /c?x=1 HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n3\r\nabc\r\nA;x=1\r\n0123456789\r\n0\r\nX: y\r\n\r\nPUT /d HTTP/1.0\r\nContent-Length: 12\r\nExpect: 100-continue\r\n\r\nabcdefghijklGET / HTTP/1.1\r\n\r\n";
        for _ in 0..count {
            let mut text = whole.to_vec();
            for _ in 0..=dice(4) {
                let at = dice(text.len());
                match dice(5) {
                    0 => text[at] = dice(256) as u8,
                    1 => drop(text.remove(at)),
                    2 => text.insert(at, b"\r\n:;0 9fF\0"[dice(10)]),
                    3 => text.truncate(at + 1),
                    _ => {
                        let to = at + dice(text.len() - at);
                        let copy = text[at..to].to_vec();
                        let into = dice(text.len());
                        text.splice(into..into, copy);
                    }
                }
            }
            let once = read(&text, 10_000);
            assert_eq!(once, read(&text, 1), "{}", String::from_utf8_lossy(&text));
            assert!(once.iter().all(|r| r.len() < 1000));
        }
    }
}
