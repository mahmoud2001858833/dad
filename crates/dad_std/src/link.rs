//! الحديث مع بايثون: الرسائل، وتحويل القيم، وما يطلبه كل طرف من الآخر.
//!
//! الطرف الآخر `python/dad/__init__.py`، والرسائل موصوفة في docs/DECISIONS/0020-python.md. كل طلب
//! ينتظر جوابه، وقد يأتي قبل الجواب طلب معاكس (بايثون تستدعي دالة ضاد)، فننفذه ثم نعود إلى الانتظار.

use dad_ast::{BinOp, CmpOp};
use dad_diagnostics::ErrorCode;
use dad_host::time::Instant;
use dad_runtime::{
    described, error, from_big, is_foreign, Args, Eval, Foreign, Handle, Instance, Iter, IterObj,
    Map, Raise, Runtime, Shared, Value, FOREIGN,
};
use dad_span::Span;
use num_bigint::BigInt;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::Child;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// كم ننتظر قبل أن نفحص Ctrl+C.
const STEP: Duration = Duration::from_millis(25);
/// بعد Ctrl+C: مهلة لبايثون لتتوقف وحدها، ثم نوقفها.
const PATIENCE: Duration = Duration::from_secs(2);
/// عند نهاية البرنامج: أطول صمت نقبله من شيفرة ما زالت تعمل في بايثون.
const FAREWELL: Duration = Duration::from_secs(10);
const DEEPEST: usize = 200;
/// أعمق مما ترسله بايثون، فما زاد عليه رسالة فاسدة.
const DEEPEST_READ: usize = 1_000;
/// قائمة أطول من هذا أعدادها من نوع واحد تعبر كتلة واحدة.
const PACKED: usize = 16;

/// ينفذ ما يحتاج المحمّل: `import_module` و`eval` في بايثون.
pub type Load = Box<dyn FnMut(&mut Runtime, &str, &str, Span) -> Eval<Value>>;

/// ما نحمله من كائن في بايثون. يُحذف مع مقبضه، فنخبر بايثون في الرسالة التالية.
struct Held {
    id: u64,
    gone: Rc<RefCell<Vec<u64>>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.gone.borrow_mut().push(self.id);
    }
}

/// قيم ضاد التي عند بايثون. الرقم ← القيمة، وكم مرة أُرسلت.
#[derive(Default)]
struct Lent {
    values: HashMap<u64, (Value, u64)>,
    known: HashMap<usize, u64>,
    last: u64,
}

impl Lent {
    fn lend(&mut self, v: Value) -> u64 {
        let address = address(&v);
        let id = match address.and_then(|a| self.known.get(&a)) {
            Some(id) => *id,
            None => {
                self.last += 1;
                self.values.insert(self.last, (v, 0));
                self.known.extend(address.map(|a| (a, self.last)));
                self.last
            }
        };
        if let Some((_, count)) = self.values.get_mut(&id) {
            *count += 1;
        }
        id
    }

    fn release(&mut self, id: u64, count: u64) {
        let Some((v, left)) = self.values.get_mut(&id) else {
            return;
        };
        *left = left.saturating_sub(count);
        if *left == 0 {
            if let Some(a) = address(v) {
                self.known.remove(&a);
            }
            self.values.remove(&id);
        }
    }
}

/// القيمة الواحدة تعبر برقم واحد، فتبقى هي نفسها في بايثون.
fn address(v: &Value) -> Option<usize> {
    Some(match v {
        Value::Function(g) => g.address(),
        Value::Class(g) => g.address(),
        Value::Instance(g) => g.address(),
        Value::List(g) => g.address(),
        Value::Dict(g) => g.address(),
        Value::Set(g) => g.address(),
        Value::Iter(g) => g.address(),
        _ => return None,
    })
}

pub struct Link {
    /// غائب بعد الإغلاق.
    out: RefCell<Option<Box<dyn Write>>>,
    get: Receiver<Vec<u8>>,
    gone: Rc<RefCell<Vec<u64>>>,
    lent: RefCell<Lent>,
    /// ما أُعير في الرسالة التي نبنيها.
    trail: RefCell<Vec<u64>>,
    child: RefCell<Option<Child>>,
    load: RefCell<Option<Load>>,
    /// أول مرة لاحظنا فيها Ctrl+C أثناء هذا الانتظار.
    asked: Cell<Option<Instant>>,
}

enum Message {
    Value(Vec<u8>),
    Failed(Vec<u8>),
}

/// ما وصل ليس بالشكل المتفق عليه.
struct Garbled;

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Garbled> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(Garbled)?;
        self.0 = rest;
        Ok(head)
    }

    fn word<const N: usize>(&mut self) -> Result<[u8; N], Garbled> {
        self.take(N)?.try_into().map_err(|_| Garbled)
    }

    fn length(&mut self) -> Result<usize, Garbled> {
        Ok(u32::from_le_bytes(self.word()?) as usize)
    }

    fn text(&mut self) -> Result<&'a str, Garbled> {
        let n = self.length()?;
        std::str::from_utf8(self.take(n)?).map_err(|_| Garbled)
    }
}

/// خطأ أثناء قراءة رسالة.
enum Trouble {
    Garbled,
    Raise(Box<Raise>),
}

impl From<Garbled> for Trouble {
    fn from(_: Garbled) -> Self {
        Trouble::Garbled
    }
}

impl From<Box<Raise>> for Trouble {
    fn from(r: Box<Raise>) -> Self {
        Trouble::Raise(r)
    }
}

/// يقرأ الرسائل في خيط آخر، فيبقى البرنامج يستجيب لـ Ctrl+C أثناء الانتظار.
fn reader(mut from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (send, get) = channel();
    let work = move || loop {
        let mut head = [0; 4];
        if from.read_exact(&mut head).is_err() {
            return;
        }
        // الطول قد يكون فاسداً، فلا نحجز إلا لما يصل فعلاً.
        let size = u64::from(u32::from_le_bytes(head));
        let mut body = vec![];
        let got = from.by_ref().take(size).read_to_end(&mut body);
        if got.is_err() || body.len() as u64 != size || send.send(body).is_err() {
            return;
        }
    };
    // إن لم يبدأ الخيط أُغلقت القناة، فيظهر أن بايثون توقفت.
    let _ = std::thread::Builder::new()
        .name("dad-python".into())
        .spawn(work);
    get
}

pub fn frame(out: &mut dyn Write, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let size = u32::try_from(body.len() + 1)
        .map_err(|_| std::io::Error::other("أكبر من أن تُرسل مرة واحدة"))?;
    out.write_all(&size.to_le_bytes())?;
    out.write_all(&[kind])?;
    out.write_all(body)?;
    out.flush()
}

fn put_length(out: &mut Vec<u8>, tag: u8, n: usize) {
    out.push(tag);
    out.extend((n as u32).to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, s: &str) {
    put_length(out, b's', s.len());
    out.extend(s.as_bytes());
}

impl Link {
    pub fn new(
        out: impl Write + 'static,
        from: impl Read + Send + 'static,
        child: Option<Child>,
        load: Option<Load>,
    ) -> Link {
        Link {
            out: RefCell::new(Some(Box::new(out))),
            get: reader(from),
            gone: Rc::default(),
            lent: RefCell::default(),
            trail: RefCell::default(),
            child: RefCell::new(child),
            load: RefCell::new(load),
            asked: Cell::new(None),
        }
    }

    /// كم قيمة من ضاد ما زالت بايثون تحملها.
    pub fn lent(&self) -> usize {
        self.lent.borrow().values.len()
    }

    /// أول رسالة من بايثون بعد أن تبدأ: رقم إصدارها. None إن توقفت قبلها.
    pub fn hello(&self, rt: &mut Runtime, span: Span) -> Eval<Option<String>> {
        loop {
            match self.get.recv_timeout(STEP) {
                Ok(body) => {
                    let mut b = Bytes(body.get(1..).unwrap_or_default());
                    let _ = b.take(1);
                    return Ok(b.text().ok().map(str::to_owned));
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(r) = rt.tick(span) {
                        self.kill();
                        return Err(r);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    }

    pub fn kill(&self) -> Option<i32> {
        self.out.take();
        let mut child = self.child.take()?;
        let _ = child.kill();
        child.wait().ok()?.code()
    }

    /// رمز خروج عملية انتهت وحدها.
    pub fn ended(&self) -> Option<i32> {
        self.out.take();
        self.child.take()?.wait().ok()?.code()
    }

    fn stopped(&self, span: Span) -> Box<Raise> {
        let code = self.ended();
        let d = error(ErrorCode::NO_PYTHON, "توقفت بايثون فجأة")
            .label(span, "كنا ننتظر جوابها هنا")
            .help("كل ما كان فيها ضاع. أعد تشغيل البرنامج، وابحث عن السبب في المكتبة التي استدعيتها هنا");
        Box::<Raise>::from(match code {
            Some(c) => d.note(format!("رمز خروجها: {c}")),
            None => d,
        })
        .class("خطأ_نظام")
    }

    // ───── الإرسال ─────

    fn send(&self, kind: u8, body: &[u8], span: Span) -> Eval<()> {
        let sent = match &mut *self.out.borrow_mut() {
            None => false,
            Some(out) => {
                let gone = self.gone.take();
                let mut told = Vec::with_capacity(gone.len() * 16);
                for id in &gone {
                    told.extend(id.to_le_bytes());
                    told.extend(1u64.to_le_bytes());
                }
                let first = match gone.is_empty() {
                    true => Ok(()),
                    false => frame(out, b'X', &told),
                };
                first.and_then(|()| frame(out, kind, body)).is_ok()
            }
        };
        match sent {
            true => Ok(()),
            false => Err(self.stopped(span)),
        }
    }

    fn put(&self, out: &mut Vec<u8>, v: &Value, depth: usize, span: Span) -> Eval<()> {
        if depth > DEEPEST {
            return Err(error(
                ErrorCode::BAD_ARGUMENT,
                "القيمة متداخلة أعمق من أن تُنسخ إلى بايثون",
            )
            .label(span, "لعلها قائمة تحتوي نفسها")
            .help("لتستعمل بايثون القائمة نفسها بلا نسخ: بايثون.غلاف(القائمة)")
            .into());
        }
        match v {
            Value::Unset | Value::Null => out.push(b'N'),
            Value::Bool(b) => out.push(if *b { b'T' } else { b'F' }),
            Value::Int(n) => {
                out.push(b'i');
                out.extend(n.to_le_bytes());
            }
            Value::BigInt(n) => {
                let raw = n.get().to_signed_bytes_le();
                put_length(out, b'b', raw.len());
                out.extend(raw);
            }
            Value::Float(x) => {
                out.push(b'f');
                out.extend(x.to_le_bytes());
            }
            Value::Str(s) => put_text(out, &s.as_str()),
            Value::Bytes(b) => {
                let b = b.get();
                put_length(out, b'y', b.len());
                out.extend(&*b);
            }
            Value::Range(r) => {
                let r = r.get();
                out.push(b'r');
                for n in [r.start, r.end, r.step] {
                    out.extend(n.to_le_bytes());
                }
            }
            Value::List(l) => {
                let l = l.data.borrow();
                let all = |f: fn(&Value) -> Option<[u8; 8]>| {
                    let raw: Option<Vec<_>> = l.iter().map(f).collect();
                    raw.filter(|_| l.len() > PACKED)
                };
                let ints = all(|v| match v {
                    Value::Int(n) => Some(n.to_le_bytes()),
                    _ => None,
                });
                let packed = ints.map(|raw| (b'I', raw)).or_else(|| {
                    let floats = all(|v| match v {
                        Value::Float(x) => Some(x.to_le_bytes()),
                        _ => None,
                    });
                    floats.map(|raw| (b'G', raw))
                });
                if let Some((tag, raw)) = packed {
                    put_length(out, tag, raw.len());
                    out.extend(raw.as_flattened());
                    return Ok(());
                }
                put_length(out, b'l', l.len());
                for v in &*l {
                    self.put(out, v, depth + 1, span)?;
                }
            }
            Value::Tuple(t) => {
                let t = t.get();
                put_length(out, b't', t.len());
                for v in &*t {
                    self.put(out, v, depth + 1, span)?;
                }
            }
            Value::Set(s) => {
                let s = s.data.borrow();
                put_length(out, b'S', s.len());
                for k in &*s {
                    self.put(out, &k.value, depth + 1, span)?;
                }
            }
            Value::Dict(d) => {
                let d = d.data.borrow();
                put_length(out, b'd', d.len());
                for (k, v) in &*d {
                    self.put(out, &k.value, depth + 1, span)?;
                    self.put(out, v, depth + 1, span)?;
                }
            }
            Value::Handle(h) if is_foreign(v) => {
                out.push(b'B');
                out.extend(h.id().to_le_bytes());
            }
            _ => self.put_reference(out, v),
        }
        Ok(())
    }

    /// القيمة نفسها لا نسخة منها.
    fn put_reference(&self, out: &mut Vec<u8>, v: &Value) {
        let (kind, name) = match v {
            Value::Function(f) => (0, f.get().name.to_string()),
            Value::Native(f) => (0, f.name.to_owned()),
            Value::Bound(b) => match b.get().func {
                Value::Function(f) => (0, f.get().name.to_string()),
                Value::Native(f) => (0, f.name.to_owned()),
                _ => (0, String::new()),
            },
            Value::Class(c) => (0, c.info().name.clone()),
            Value::Iter(_) => (2, String::new()),
            v => (1, v.type_name().into_owned()),
        };
        let name = name.rsplit('.').next().unwrap_or_default();
        let id = self.lent.borrow_mut().lend(*v);
        self.trail.borrow_mut().push(id);
        out.push(b'R');
        out.extend(id.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.push(kind);
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
    }

    /// يبني رسالة. إن فشل بناؤها فما أُعير فيها لم يصل، فنستعيده.
    fn packed(&self, values: &[Value], share: bool, span: Span) -> Eval<Vec<u8>> {
        self.trail.take();
        let mut out = vec![];
        put_length(&mut out, b't', values.len());
        for v in values {
            if share && !is_foreign(v) {
                self.put_reference(&mut out, v);
                continue;
            }
            if let Err(r) = self.put(&mut out, v, 0, span) {
                let mut lent = self.lent.borrow_mut();
                for id in self.trail.take() {
                    lent.release(id, 1);
                }
                return Err(r);
            }
        }
        Ok(out)
    }

    // ───── القراءة ─────

    fn read(
        &self,
        rt: &mut Runtime,
        b: &mut Bytes,
        depth: usize,
        span: Span,
    ) -> Result<Value, Trouble> {
        if depth > DEEPEST_READ {
            return Err(Trouble::Garbled);
        }
        Ok(match b.take(1)?[0] {
            b'N' => Value::Null,
            b'T' => Value::Bool(true),
            b'F' => Value::Bool(false),
            b'i' => Value::Int(i64::from_le_bytes(b.word()?)),
            b'f' => Value::Float(f64::from_le_bytes(b.word()?)),
            b's' => Value::text(b.text()?),
            b'b' => {
                let n = b.length()?;
                from_big(BigInt::from_signed_bytes_le(b.take(n)?))
            }
            b'y' => {
                let n = b.length()?;
                Value::bytes(b.take(n)?.to_vec())
            }
            tag @ (b'I' | b'G') => {
                let n = b.length()?;
                let raw = b.take(n.checked_mul(8).ok_or(Garbled)?)?;
                let made = raw.as_chunks::<8>().0.iter().map(|x| match tag {
                    b'I' => Value::Int(i64::from_le_bytes(*x)),
                    _ => Value::Float(f64::from_le_bytes(*x)),
                });
                Value::list(made.collect())
            }
            tag @ (b'l' | b't' | b'S') => {
                let n = b.length()?;
                let mut all = vec![];
                for _ in 0..n {
                    all.push(self.read(rt, b, depth + 1, span)?);
                }
                match tag {
                    b'l' => Value::list(all),
                    b't' => Value::tuple(all),
                    _ => {
                        let mut made = dad_runtime::KeySet::default();
                        for v in all {
                            made.insert(rt.key(&v, span)?);
                        }
                        Value::Set(Shared::new(made))
                    }
                }
            }
            b'd' => {
                let n = b.length()?;
                let mut made = Map::default();
                for _ in 0..n {
                    let k = self.read(rt, b, depth + 1, span)?;
                    let v = self.read(rt, b, depth + 1, span)?;
                    made.insert(rt.key(&k, span)?, v);
                }
                Value::Dict(Shared::new(made))
            }
            b'R' => {
                let id = u64::from_le_bytes(b.word()?);
                let weight = u64::from_le_bytes(b.word()?);
                b.take(1)?;
                let n = b.length()?;
                b.take(n)?;
                let held = Held {
                    id,
                    gone: self.gone.clone(),
                };
                let made = Handle::known(FOREIGN, id, held);
                // كائن كبير هناك يقرّب الجمع هنا، وإلا تراكمت المصفوفات وكومتنا تظن نفسها صغيرة.
                rt.heap.charge(usize::try_from(weight).unwrap_or(0));
                made
            }
            b'B' => {
                let id = u64::from_le_bytes(b.word()?);
                let lent = self.lent.borrow();
                lent.values.get(&id).ok_or(Garbled)?.0
            }
            _ => return Err(Trouble::Garbled),
        })
    }

    fn value(&self, rt: &mut Runtime, body: &[u8], span: Span) -> Eval<Value> {
        self.read(rt, &mut Bytes(body), 0, span)
            .map_err(|t| match t {
                Trouble::Raise(r) => r,
                Trouble::Garbled => {
                    self.kill();
                    self.stopped(span)
                }
            })
    }

    // ───── الانتظار ─────

    fn next(&self, rt: &mut Runtime, span: Span) -> Eval<Vec<u8>> {
        loop {
            match self.get.recv_timeout(STEP) {
                Ok(m) => return Ok(m),
                Err(RecvTimeoutError::Disconnected) => return Err(self.stopped(span)),
                Err(RecvTimeoutError::Timeout) if rt.interrupted() => {
                    // الطرفية أوصلت Ctrl+C إلى بايثون أيضاً، فننتظر أن تتوقف وحدها.
                    let first = self.asked.get().unwrap_or_else(Instant::now);
                    self.asked.set(Some(first));
                    if first.elapsed() > PATIENCE {
                        self.kill();
                        rt.tick(span)?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// ينتظر الجواب، وينفذ ما يُطلب منا قبله.
    fn wait(&self, rt: &mut Runtime, span: Span) -> Eval<Message> {
        self.asked.set(None);
        loop {
            let mut body = self.next(rt, span)?;
            if body.is_empty() {
                self.kill();
                return Err(self.stopped(span));
            }
            let kind = body.remove(0);
            match kind {
                b'V' => return Ok(Message::Value(body)),
                b'E' => return Ok(Message::Failed(body)),
                _ => self.other(rt, kind, &body, span)?,
            }
        }
    }

    fn other(&self, rt: &mut Runtime, kind: u8, body: &[u8], span: Span) -> Eval<()> {
        match kind {
            b'O' => rt.write(&String::from_utf8_lossy(body), span),
            b'X' => {
                let mut lent = self.lent.borrow_mut();
                let words: Vec<u64> = (body.as_chunks::<8>().0.iter())
                    .map(|w| u64::from_le_bytes(*w))
                    .collect();
                for [id, count] in words.as_chunks::<2>().0 {
                    lent.release(*id, *count);
                }
                Ok(())
            }
            b'Q' => self.answer(rt, body, span),
            _ => Ok(()),
        }
    }

    // ───── خطأ من بايثون ─────

    fn failure(&self, rt: &mut Runtime, body: &[u8], span: Span) -> Box<Raise> {
        let told = match self.value(rt, body, span) {
            Ok(Value::Tuple(t)) => t.get().clone(),
            Ok(_) => vec![],
            Err(r) => return r,
        };
        let [kind, message, trace, file, line, value] = told[..] else {
            self.kill();
            return self.stopped(span);
        };
        if let Value::Instance(i) = value {
            if i.is_error() {
                // خطأ ضاد مر من بايثون، ويعود كما كان.
                return rt.again(&i);
            }
        }
        let text = |v: Value| v.as_str().map(|s| s.to_owned()).unwrap_or_default();
        let (name, said) = (text(kind), text(message));
        if name == "KeyboardInterrupt" {
            // إشارتنا قد تصل بعد إشارتها بلحظة.
            for _ in 0..40 {
                if let Err(r) = rt.tick(span) {
                    return r;
                }
                dad_host::time::sleep(STEP);
            }
        }
        let shown = match said.is_empty() {
            true => name.clone(),
            false => format!("{name}: {said}"),
        };
        let mut d =
            error(ErrorCode::PYTHON, format!("خطأ من بايثون: {shown}")).label(span, meaning(&name));
        if let (Value::Str(f), Value::Int(n)) = (file, line) {
            d = d.note(format!(
                "في شيفرة بايثون: السطر {} من {}",
                dad_span::eastern(n as usize),
                f.as_str()
            ));
        }
        d = match name.as_str() {
            "ModuleNotFoundError" => {
                let program = self.program(rt, span);
                let module = said.split('\'').nth(1).unwrap_or("اسم_المكتبة");
                let module = module.split('.').next().unwrap_or(module);
                d.help(format!(
                    "إن كانت مكتبة تُثبَّت، فمن الطرفية: {program} -m pip install {module}"
                ))
            }
            _ => d.help(
                "لتعالجه في برنامجك: التقط خطأ_بايثون باسم خ، وفيه خ.النوع وخ.الرسالة وخ.الأثر",
            ),
        };
        let (place, number) = match (file, line) {
            (Value::Str(_), Value::Int(_)) => (file, line),
            _ => {
                let f = rt.sm.file(span.file);
                let n = f.line_col(span.start as usize).line;
                (Value::text(f.name.as_str()), Value::Int(n as i64))
            }
        };
        Box::<Raise>::from(d)
            .with("النوع", kind)
            .with("الرسالة", message)
            .with("الأثر", trace)
            .with("الملف", place)
            .with("السطر", number)
            .with("الاستثناء", value)
    }

    fn program(&self, rt: &mut Runtime, span: Span) -> String {
        let told = self.ask(rt, "info", &[], span);
        match told {
            Ok(Value::Tuple(t)) => match t.get().first().and_then(Value::as_str) {
                Some(p) if p.contains(' ') => format!("\"{}\"", &*p),
                Some(p) => p.to_owned(),
                None => "python3".to_owned(),
            },
            _ => "python3".to_owned(),
        }
    }

    // ───── ما تطلبه بايثون من ضاد ─────

    fn answer(&self, rt: &mut Runtime, body: &[u8], span: Span) -> Eval<()> {
        let mut b = Bytes(body);
        let what = match b.take(1).and_then(|_| b.text()) {
            Ok(w) => w,
            Err(Garbled) => {
                self.kill();
                return Err(self.stopped(span));
            }
        };
        let made = self.value(rt, b.0, span).and_then(|given| {
            let given = match given {
                Value::Tuple(t) => t.get().clone(),
                _ => vec![],
            };
            self.perform(rt, what, &given, span)
        });
        rt.flush();
        let packed = made.and_then(|v| {
            let mut out = vec![];
            // الصف حول الناتج لنا وحدنا، فنحذف رأسه.
            out.extend(&self.packed(&[v], false, span)?[5..]);
            Ok(out)
        });
        match packed {
            Ok(out) => self.send(b'V', &out, span),
            Err(r) => {
                let told = self.explain(rt, *r, span);
                let out = self.packed(&told, false, span)?;
                self.send(b'E', &out, span)
            }
        }
    }

    /// صنفه، ورسالته، ومكانه، وهل هو خطأ أم طلب توقف، وكائنه.
    fn explain(&self, rt: &mut Runtime, r: Raise, span: Span) -> [Value; 6] {
        let i = rt.to_instance(r);
        let v = Value::Instance(i);
        let _hold = rt.heap.hold();
        let message = rt.show(&v, span).unwrap_or_default();
        let place = i.error.borrow().as_ref().and_then(|e| {
            let all = e.trace.iter().map(|(_, s)| *s).chain(e.at);
            all.into_iter()
                .find(|s| !dad_loader::is_std(&rt.sm.file(s.file).name))
        });
        let (file, line) = place.map_or((Value::Null, Value::Null), |s| {
            let f = rt.sm.file(s.file);
            let line = f.line_col(s.start as usize).line;
            (Value::text(f.name.as_str()), Value::Int(line as i64))
        });
        let is_error = i.class().is_a(rt.error_class("خطأ"));
        let name = Value::text(i.class().info().name.as_str());
        let original = field(rt, &i, "الاستثناء").filter(is_foreign);
        [
            name,
            Value::text(message),
            file,
            line,
            Value::Bool(is_error),
            original.unwrap_or(v),
        ]
    }

    fn perform(&self, rt: &mut Runtime, what: &str, v: &[Value], at: Span) -> Eval<Value> {
        let name = |rt: &mut Runtime, v: &Value| {
            let s = v.as_str().map(|s| s.to_owned()).unwrap_or_default();
            (rt.sym(&s), at)
        };
        Ok(match (what, v) {
            ("call", [f, Value::Tuple(args), Value::Tuple(named)]) => {
                let (args, named) = (args.get().clone(), named.get().clone());
                let named: Vec<_> = (named.as_chunks::<2>().0.iter())
                    .map(|[n, v]| (name(rt, n).0, *v, at))
                    .collect();
                let mut a = Args::inner(at, &args);
                a.named = &named;
                rt.call_with(f, None, a)?
            }
            ("attr", [o, n]) => {
                let n = name(rt, n);
                rt.get_attr(o, n, at)?
            }
            ("setattr", [o, n, v]) => {
                let n = name(rt, n);
                rt.set_attr(o, n.0, *v, at)?;
                Value::Null
            }
            ("index", [o, i]) => rt.index(o, i, at, at)?,
            ("setindex", [o, i, v]) => {
                rt.set_index(o, *i, *v, at, at)?;
                Value::Null
            }
            ("delindex", [o, i]) => {
                rt.del_index(o, i, at, at)?;
                Value::Null
            }
            ("slice", [o, a, b, c]) => {
                let b = [rt.bound(a, at)?, rt.bound(b, at)?, rt.bound(c, at)?];
                rt.check_step(&b, at)?;
                rt.slice(o, b, at)?
            }
            ("contains", [o, x]) => Value::Bool(rt.contains(o, x, at, at)?),
            ("str", [o]) => Value::text(rt.show(o, at)?),
            ("repr", [o]) => Value::text(rt.repr(o, at)?),
            ("len", [o]) => builtin(rt, "طول", *o, at)?,
            ("hash", [o]) => builtin(rt, "تجزئة", *o, at)?,
            ("bool", [o]) => Value::Bool(match o.base() {
                Value::List(l) => !l.data.borrow().is_empty(),
                Value::Dict(d) => !d.data.borrow().is_empty(),
                Value::Set(s) => !s.data.borrow().is_empty(),
                _ => true,
            }),
            ("iter", [o]) => match builtin(rt, "مكرر", *o, at)? {
                made @ Value::Instance(_) => Value::Iter(IterObj::new(Iter::User(made))),
                made => made,
            },
            ("next", [Value::Iter(i)]) => match rt.advance_shared(*i, at)? {
                Some(v) => Value::tuple(vec![v]),
                None => Value::Null,
            },
            ("binary", [op, a, b]) => {
                let op = op.as_str().map(|s| s.to_owned()).unwrap_or_default();
                match (binary(&op), comparison(&op)) {
                    (Some(op), _) => rt.binary(op, a, b, at, at)?,
                    (_, Some(op)) => rt.compared(op, a, b, at, at)?,
                    _ => return Err(unknown(at)),
                }
            }
            ("module" | "eval" | "exec", [text]) => {
                let text = text.as_str().map(|s| s.to_owned()).unwrap_or_default();
                let Some(mut load) = self.load.take() else {
                    return Err(unknown(at));
                };
                let made = load(rt, what, &text, at);
                self.load.replace(Some(load));
                made?
            }
            _ => return Err(unknown(at)),
        })
    }

    /// حلقة العمل حين تكون بايثون هي التي شغّلت ضاد.
    pub fn serve(&self, rt: &mut Runtime, span: Span) {
        while let Ok(mut body) = self.get.recv() {
            if body.is_empty() {
                return;
            }
            let kind = body.remove(0);
            if self.other(rt, kind, &body, span).is_err() {
                return;
            }
            rt.safepoint();
        }
    }

    /// مثل `ask`، لكن القيم تعبر هي نفسها لا نسخ منها.
    pub fn share(&self, rt: &mut Runtime, v: Value, span: Span) -> Eval<Value> {
        self.request(rt, "keep", &[v], true, span)
    }

    fn request(
        &self,
        rt: &mut Runtime,
        what: &str,
        values: &[Value],
        share: bool,
        span: Span,
    ) -> Eval<Value> {
        let mut out = vec![];
        put_text(&mut out, what);
        out.extend(self.packed(values, share, span)?);
        // ما طبعته ضاد يظهر قبل ما تطبعه بايثون على مخرج الأخطاء، وقبل انتظار طويل.
        rt.flush();
        self.send(b'Q', &out, span)?;
        match self.wait(rt, span)? {
            Message::Value(body) => self.value(rt, &body, span),
            Message::Failed(body) => Err(self.failure(rt, &body, span)),
        }
    }
}

impl Foreign for Link {
    fn ask(&self, rt: &mut Runtime, what: &str, values: &[Value], span: Span) -> Eval<Value> {
        self.request(rt, what, values, false, span)
    }

    fn held(&self) -> Vec<Value> {
        let lent = self.lent.borrow();
        lent.values.values().map(|(v, _)| *v).collect()
    }

    fn close(&self, rt: &mut Runtime) {
        // بلا إدخال تنتهي بايثون وحدها، وقد تطبع شيئاً في طريقها.
        self.out.take();
        if self.child.borrow().is_none() {
            return;
        }
        let nowhere = Span::new(dad_span::FileId(0), 0, 0);
        let mut last = Instant::now();
        loop {
            match self.get.recv_timeout(STEP) {
                Ok(body) => {
                    last = Instant::now();
                    if let [b'O', text @ ..] = &body[..] {
                        let _ = rt.write(&String::from_utf8_lossy(text), nowhere);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if rt.interrupted() || last.elapsed() > FAREWELL {
                        self.kill();
                        break;
                    }
                }
            }
        }
        self.ended();
        rt.flush();
    }
}

fn field(rt: &Runtime, i: &Instance, name: &str) -> Option<Value> {
    let name = rt.names.find(&dad_lexer::normalize_ident(name))?;
    i.fields.borrow().get(name).copied()
}

fn unknown(at: Span) -> Box<Raise> {
    error(ErrorCode::BAD_ARGUMENT, "طلبت بايثون ما لا تفهمه ضاد هنا")
        .label(at, "أثناء هذا الاستدعاء")
        .help("dad.import_module وdad.eval تعملان من برنامج بايثون، لا من داخل دالة تستدعيها ضاد")
        .into()
}

fn builtin(rt: &mut Runtime, name: &str, v: Value, at: Span) -> Eval<Value> {
    let found = described()
        .into_iter()
        .find(|(owner, f)| owner.is_none() && f.name == name);
    match found {
        Some((_, f)) => rt.call_native(f, &Args::inner(at, &[v])),
        None => Err(unknown(at)),
    }
}

fn binary(op: &str) -> Option<BinOp> {
    use BinOp::*;
    let all = [Add, Sub, Mul, Div, FloorDiv, Rem, Pow, Union, Intersect];
    all.into_iter().find(|b| b.text() == op)
}

fn comparison(op: &str) -> Option<CmpOp> {
    use CmpOp::*;
    let all = [Eq, NotEq, Lt, Gt, LtEq, GtEq];
    all.into_iter().find(|c| c.text() == op)
}

/// معنى أشهر أخطاء بايثون لمن لا يعرف أسماءها.
fn meaning(name: &str) -> &'static str {
    match name {
        "ModuleNotFoundError" => "هذه المكتبة غير موجودة في بايثون هذه",
        "ImportError" => "تعذر استيراد هذا من المكتبة",
        "ValueError" => "القيمة لا تصلح لهذه العملية",
        "TypeError" => "نوع القيمة، أو عدد المعاملات، لا يناسب هذه العملية",
        "ZeroDivisionError" => "قسمة على صفر",
        "KeyError" => "المفتاح غير موجود",
        "IndexError" => "لا يوجد عنصر بهذا الرقم",
        "AttributeError" => "الخاصية غير موجودة",
        "NameError" => "اسم غير معرّف في بايثون",
        "FileNotFoundError" => "الملف غير موجود",
        "PermissionError" => "لا صلاحية لهذا",
        "SyntaxError" | "IndentationError" => "شيفرة بايثون ليست مكتوبة بشكل صحيح",
        "RecursionError" => "تجاوزت بايثون أقصى عمق للتكرار",
        "MemoryError" => "لا تكفي الذاكرة",
        "EOFError" => "لا إدخال في بايثون. اقرأ بـ «اقرأ» في ضاد، وأعطها النص",
        "SystemExit" => "طلبت شيفرة بايثون الخروج",
        _ => "رفعته بايثون أثناء هذه العملية",
    }
}

#[cfg(test)]
#[path = "../../dad_cli/tests/common/mutate.rs"]
mod mutate;

/// رسائل فاسدة: خطأ مفهوم أو قيمة، ولا انهيار. `DAD_FUZZ` و`DAD_SEED` كما في `dad_cli/tests/fuzz.rs`.
#[cfg(test)]
mod tests {
    use super::mutate::{self, Dice};
    use super::*;
    use std::io::Cursor;

    fn runtime() -> Runtime {
        Runtime::new(
            Box::new(std::io::sink()),
            Box::new(|_| Ok(0)),
            Default::default(),
            vec![],
            &dad_interp::TreeEngine,
        )
    }

    fn number(name: &str, default: u64) -> u64 {
        let v = std::env::var(name).ok();
        v.and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    fn framed(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        frame(&mut out, kind, body).expect("رسالة");
        out
    }

    /// أول ما ترسله بايثون بعد سؤال، وفيه كل نوع من القيم.
    fn messages(link: &Link, at: Span) -> Vec<Vec<u8>> {
        let list = |n: i64| Value::list((0..n).map(Value::Int).collect());
        let mut map = Map::default();
        let mut rt = runtime();
        map.insert(
            rt.key(&Value::text("مفتاح"), at).ok().expect("مفتاح"),
            list(3),
        );
        let all = [
            Value::Null,
            Value::Bool(true),
            Value::Int(-7),
            from_big(BigInt::from(1) << 200),
            Value::Float(1.5),
            Value::text("سارة"),
            list(40),
            Value::tuple(vec![list(2), Value::text("")]),
            Value::Dict(Shared::new(map)),
        ];
        let body = link.packed(&all, false, at).ok().expect("رسالة");
        let told = [Value::text("ValueError"), Value::text("م"), Value::Null];
        let told = [&told[..], &[Value::text("ملف"), Value::Int(3), Value::Null]].concat();
        let error = link.packed(&told, false, at).ok().expect("رسالة");
        let mut ask = vec![];
        put_text(&mut ask, "attr");
        ask.extend(&body);
        let gone = [1u64.to_le_bytes(), 1u64.to_le_bytes()].concat();
        let text = framed(b'O', "مرحبا\n".as_bytes());
        vec![
            framed(b'V', &body),
            framed(b'E', &error),
            [text, framed(b'X', &gone), framed(b'V', &body)].concat(),
            [framed(b'Q', &ask), framed(b'V', &body)].concat(),
        ]
    }

    #[test]
    fn damaged_messages() {
        let usual = if cfg!(debug_assertions) { 500 } else { 5_000 };
        let (count, first) = (number("DAD_FUZZ", usual), number("DAD_SEED", 1));
        let mut rt = runtime();
        let file = rt.sm.add("اختبار", "بايثون");
        let at = Span::new(file, 0, 2);
        let link = |from: Vec<u8>| Link::new(std::io::sink(), Cursor::new(from), None, None);
        let all = messages(&link(vec![]), at);
        for whole in &all {
            // قبل الإفساد كلها مفهومة. الثانية خطأ من بايثون نفسها.
            let got = link(whole.clone()).request(&mut rt, "eval", &[], false, at);
            let failed = got.is_err();
            assert_eq!(failed, whole[4] == b'E');
        }
        for seed in first..first + count {
            let input = mutate::bytes(&mut Dice(seed), &all);
            println!("البذرة {seed}: {input:?}");
            let l = link(input);
            let given = [Value::Int(1), Value::list(vec![])];
            let _ = l.request(&mut rt, "eval", &given, true, at);
        }
    }

    #[test]
    fn odd_lengths_and_depth() {
        // بمكدس dad نفسه، لا مكدس خيط الاختبار الصغير.
        let worker = std::thread::Builder::new().stack_size(dad_runtime::STACK_SIZE);
        let worker = worker.spawn(odd_messages).expect("خيط");
        worker.join().expect("انهار");
    }

    fn odd_messages() {
        let mut rt = runtime();
        let file = rt.sm.add("اختبار", "بايثون");
        let at = Span::new(file, 0, 2);
        let deep = [b'l', 1, 0, 0, 0].repeat(1_000_000);
        let long = [b'l', 0xFF, 0xFF, 0xFF, 0xFF, b'N'];
        for body in [
            &deep[..],
            &long,
            b"s\xFF\xFF\xFF\x7Fab",
            b"I\xFF\xFF\xFF\xFF",
            b"",
        ] {
            let l = Link::new(std::io::sink(), Cursor::new(framed(b'V', body)), None, None);
            assert!(l.request(&mut rt, "eval", &[], false, at).is_err());
        }
        // طول يَعِد بأربعة جيجابايت، ولا يصل منها شيء.
        let l = Link::new(std::io::sink(), Cursor::new(vec![0xFF; 8]), None, None);
        assert!(l.request(&mut rt, "eval", &[], false, at).is_err());
    }
}
