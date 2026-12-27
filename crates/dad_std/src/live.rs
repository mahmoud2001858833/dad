//! ما يُرسل إلى الزوار وقت حدوثه: طابور لكل زائر، يملؤه البرنامج ويفرغه خيط اتصاله.
//!
//! البرنامج لا ينتظر زائراً: الإرسال وضع في الطابور. وزائر لا يلحق يمتلئ طابوره فينقطع وحده،
//! ولا تمتلئ الذاكرة به.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// أكثر ما ينتظر في طابور زائر واحد: رسائل، وبايتات.
const MESSAGES: usize = 1024;
const BYTES: usize = 8 << 20;

type Piece = Arc<[u8]>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Queue {
    pieces: VecDeque<Piece>,
    bytes: usize,
    ended: bool,
}

/// ما ينتظر الإرسال إلى زائر.
#[derive(Default)]
pub struct Feed {
    queue: Mutex<Queue>,
    ready: Condvar,
}

#[cfg_attr(web, allow(dead_code))]
pub enum Next {
    Piece(Piece),
    /// لا جديد خلال المهلة.
    Quiet,
    End,
}

impl Feed {
    /// خطأ إن انتهى، أو امتلأ لأن الزائر لا يلحق، فينتهي.
    pub fn push(&self, piece: Piece) -> bool {
        let mut q = lock(&self.queue);
        if q.ended {
            return false;
        }
        let full = q.pieces.len() >= MESSAGES || q.bytes + piece.len() > BYTES;
        if full && !q.pieces.is_empty() {
            *q = Queue {
                ended: true,
                ..Queue::default()
            };
        } else {
            q.bytes += piece.len();
            q.pieces.push_back(piece);
        }
        let taken = !q.ended;
        drop(q);
        self.ready.notify_one();
        taken
    }

    /// لا جديد بعد الآن. ما في الطابور يُرسل أولاً.
    pub fn end(&self) {
        lock(&self.queue).ended = true;
        self.ready.notify_all();
    }

    pub fn ended(&self) -> bool {
        lock(&self.queue).ended
    }

    #[cfg_attr(web, allow(dead_code))]
    pub fn next(&self, wait: Duration) -> Next {
        let mut q = lock(&self.queue);
        let mut waited = false;
        loop {
            if let Some(p) = q.pieces.pop_front() {
                q.bytes -= p.len();
                return Next::Piece(p);
            }
            if q.ended {
                return Next::End;
            }
            if waited {
                return Next::Quiet;
            }
            let woken = self.ready.wait_timeout(q, wait);
            let (guard, time) = woken.unwrap_or_else(|e| e.into_inner());
            q = guard;
            waited = time.timed_out();
        }
    }
}

/// قناة: ما يُرسل فيها يصل إلى كل من اشترك.
#[derive(Default)]
pub struct Hub(Mutex<Vec<Arc<Feed>>>);

impl Hub {
    pub fn join(&self) -> Arc<Feed> {
        let feed = Arc::new(Feed::default());
        let mut all = lock(&self.0);
        all.retain(|f| !f.ended());
        all.push(feed.clone());
        feed
    }

    /// ترجع كم زائراً أُرسلت إليه.
    pub fn send(&self, piece: Piece) -> usize {
        let mut all = lock(&self.0);
        all.retain(|f| f.push(piece.clone()));
        all.len()
    }

    pub fn count(&self) -> usize {
        let mut all = lock(&self.0);
        all.retain(|f| !f.ended());
        all.len()
    }

    pub fn end(&self) {
        for f in std::mem::take(&mut *lock(&self.0)) {
            f.end();
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.end();
    }
}

/// رسالة SSE. كل سطر من البيانات وحده، فلا يضيف ما فيها حقولاً.
pub fn event(name: &str, data: &str) -> Piece {
    let mut out = String::with_capacity(data.len() + name.len() + 16);
    if !name.is_empty() {
        out.push_str("event: ");
        out.push_str(name);
        out.push('\n');
    }
    let data = data.replace("\r\n", "\n").replace('\r', "\n");
    for line in data.split('\n') {
        out.push_str("data: ");
        out.push_str(line);
        out.push('\n');
    }
    out.push('\n');
    out.into_bytes().into()
}

// ───── المقبس ─────

#[cfg_attr(web, allow(dead_code))]
pub enum Message {
    Text(String),
    Bytes(Vec<u8>),
}

impl Message {
    fn len(&self) -> usize {
        match self {
            Message::Text(s) => s.len(),
            Message::Bytes(b) => b.len(),
        }
    }
}

/// يوقظ من ينتظر رسالة، وهل ترك الانتظار؟
pub struct Waiter {
    pub tell: Box<dyn FnOnce() + Send>,
    pub gone: crate::background::Cancel,
}

#[derive(Default)]
struct Inbox {
    messages: VecDeque<Message>,
    bytes: usize,
    ended: bool,
    waiting: Vec<Waiter>,
}

/// مقبس WebSocket: طابور لما نرسله، وآخر لما وصل ولم يأخذه البرنامج.
#[derive(Default)]
pub struct Socket {
    pub out: Feed,
    inbox: Mutex<Inbox>,
    room: Condvar,
}

/// كم رسالة نقبل قبل أن يأخذها البرنامج. بعدها لا نقرأ، فينتظر المرسل.
const UNREAD: usize = 64;

impl Socket {
    /// رسالة وصلت. تنتظر إن لم يلحق البرنامج. خطأ إن أغلق المقبس.
    #[cfg_attr(web, allow(dead_code))]
    pub fn deliver(&self, m: Message) -> bool {
        let mut i = lock(&self.inbox);
        while !i.ended && (i.messages.len() >= UNREAD || i.bytes > BYTES) {
            i = self.room.wait(i).unwrap_or_else(|e| e.into_inner());
        }
        if i.ended {
            return false;
        }
        i.bytes += m.len();
        i.messages.push_back(m);
        wake(i);
        true
    }

    /// لا رسائل بعد ما وصل.
    pub fn finish(&self) {
        let mut i = lock(&self.inbox);
        i.ended = true;
        self.room.notify_all();
        wake(i);
    }

    /// None إن لم يصل شيء بعد، وSome(None) إن انتهى.
    pub fn take(&self) -> Option<Option<Message>> {
        let mut i = lock(&self.inbox);
        match i.messages.pop_front() {
            Some(m) => {
                i.bytes -= m.len();
                self.room.notify_one();
                Some(Some(m))
            }
            None => i.ended.then_some(None),
        }
    }

    pub fn watch(&self, w: Waiter) {
        let mut i = lock(&self.inbox);
        i.waiting.retain(|w| !w.gone.cancelled());
        i.waiting.push(w);
        if i.ended || !i.messages.is_empty() {
            wake(i);
        }
    }

    pub fn send(&self, op: u8, payload: &[u8]) -> bool {
        self.out.push(frame(op, payload))
    }

    /// من جهتنا. ما أُرسل قبله يصل.
    pub fn close(&self, code: u16, why: &str) {
        let mut body = code.to_be_bytes().to_vec();
        body.extend_from_slice(why.as_bytes());
        self.send(CLOSE, &body);
        self.out.end();
        self.finish();
    }
}

fn wake(mut i: MutexGuard<'_, Inbox>) {
    let waiting = std::mem::take(&mut i.waiting);
    drop(i);
    for w in waiting {
        (w.tell)();
    }
}

pub const TEXT: u8 = 1;
pub const BINARY: u8 = 2;
pub const CLOSE: u8 = 8;
#[cfg_attr(web, allow(dead_code))]
pub const PING: u8 = 9;
#[cfg_attr(web, allow(dead_code))]
pub const PONG: u8 = 10;

/// إطار من الخادم: كامل، وبلا قناع.
fn frame(op: u8, payload: &[u8]) -> Piece {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | op);
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=0xffff => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_visitor_is_dropped_alone() {
        let hub = Hub::default();
        let (slow, quick) = (hub.join(), hub.join());
        for _ in 0..MESSAGES {
            assert_eq!(hub.send(event("", "س")), 2);
            assert!(matches!(quick.next(Duration::ZERO), Next::Piece(_)));
        }
        assert_eq!(hub.send(event("", "س")), 1);
        assert!(matches!(slow.next(Duration::ZERO), Next::End));
        // ما أُرسل قبل النهاية يصل.
        hub.end();
        assert!(matches!(quick.next(Duration::ZERO), Next::Piece(_)));
        assert!(matches!(quick.next(Duration::ZERO), Next::End));
    }

    #[test]
    fn events_keep_their_lines() {
        let got = event("خبر", "أ\r\nevent: ب\n\nج");
        let want = "event: خبر\ndata: أ\ndata: event: ب\ndata: \ndata: ج\n\n";
        assert_eq!(std::str::from_utf8(&got), Ok(want));
    }
}
