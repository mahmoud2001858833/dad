//! ما تعطيه الصفحة للبرنامج.

use std::cell::RefCell;
use std::ops::{Add, Sub};
use std::rc::Rc;
use std::time::Duration;

pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub wait: Duration,
}

pub struct Reply {
    pub status: u16,
    /// أسماؤها بحروف صغيرة.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// لماذا فشل الطلب. المتصفح لا يقول أكثر من ذلك.
pub enum Trouble {
    BadUrl,
    Late,
    Failed(String),
}

pub trait Web {
    /// ساعة لا ترجع إلى الوراء.
    fn clock(&self) -> Duration;
    /// الثواني منذ بداية عام ١٩٧٠.
    fn wall(&self) -> f64;
    fn sleep(&self, d: Duration);
    fn seed(&self) -> u64;
    /// مخرج الأخطاء.
    fn error(&self, text: &str);
    fn fetch(&self, r: Request) -> Result<Reply, Trouble>;
}

/// بلا صفحة: ساعة واقفة، ولا شبكة. يكفي للتحليل بلا تشغيل.
pub struct Clock;

impl Web for Clock {
    fn clock(&self) -> Duration {
        Duration::ZERO
    }
    fn wall(&self) -> f64 {
        0.0
    }
    fn sleep(&self, _: Duration) {}
    fn seed(&self) -> u64 {
        1
    }
    fn error(&self, _: &str) {}
    fn fetch(&self, _: Request) -> Result<Reply, Trouble> {
        Err(Trouble::Failed(String::new()))
    }
}

thread_local! {
    static WEB: RefCell<Rc<dyn Web>> = RefCell::new(Rc::new(Clock));
}

pub fn install(web: Rc<dyn Web>) {
    WEB.set(web);
}

pub fn with<T>(f: impl FnOnce(&dyn Web) -> T) -> T {
    let web = WEB.with_borrow(Rc::clone);
    f(&*web)
}

/// مثل `std::time::Instant`، وتلك تنهار في wasm32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Instant(Duration);

impl Instant {
    pub fn now() -> Self {
        Instant(with(|w| w.clock()))
    }

    pub fn elapsed(&self) -> Duration {
        Self::now().saturating_duration_since(*self)
    }

    pub fn saturating_duration_since(&self, other: Self) -> Duration {
        self.0.saturating_sub(other.0)
    }

    pub fn checked_add(&self, d: Duration) -> Option<Self> {
        self.0.checked_add(d).map(Instant)
    }
}

impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, d: Duration) -> Self {
        Instant(self.0.saturating_add(d))
    }
}

impl Sub for Instant {
    type Output = Duration;
    fn sub(self, other: Self) -> Duration {
        self.saturating_duration_since(other)
    }
}
