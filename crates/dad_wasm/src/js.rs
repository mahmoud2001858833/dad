//! ما يراه JavaScript. لا منطق هنا: كل دالة تمرر إلى مثيلتها في `lib.rs`.

use dad_host::{Reply, Request, Trouble, Web};
use std::io::Write;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// كائن من الصفحة فيه هذه الدوال.
    pub type Page;

    #[wasm_bindgen(method)]
    fn out(this: &Page, text: &str);
    #[wasm_bindgen(method)]
    fn error(this: &Page, text: &str);
    /// سطر من المستخدم بلا نهايته. undefined إن انتهى الإدخال.
    #[wasm_bindgen(method)]
    fn read(this: &Page) -> Option<String>;
    /// مللي ثانية، لا ترجع إلى الوراء.
    #[wasm_bindgen(method)]
    fn clock(this: &Page) -> f64;
    /// الثواني منذ ١٩٧٠.
    #[wasm_bindgen(method)]
    fn wall(this: &Page) -> f64;
    #[wasm_bindgen(method)]
    fn sleep(this: &Page, ms: f64);
    #[wasm_bindgen(method)]
    fn seed(this: &Page) -> f64;
    /// طلب متزامن. الترويسات أزواج متتالية: اسم، قيمة، اسم، قيمة.
    #[wasm_bindgen(method)]
    fn fetch(
        this: &Page,
        method: &str,
        url: &str,
        headers: Vec<String>,
        body: Option<Vec<u8>>,
        ms: f64,
    ) -> Answer;

    pub type Answer;
    /// ٠ إن لم يصل رد، وعندها `why`: "url" أو "late" أو نص السبب.
    #[wasm_bindgen(method, getter)]
    fn status(this: &Answer) -> u16;
    #[wasm_bindgen(method, getter)]
    fn why(this: &Answer) -> String;
    #[wasm_bindgen(method, getter)]
    fn headers(this: &Answer) -> Vec<String>;
    #[wasm_bindgen(method, getter)]
    fn body(this: &Answer) -> Vec<u8>;
}

struct Host(Rc<Page>);

impl Web for Host {
    fn clock(&self) -> Duration {
        Duration::from_secs_f64(self.0.clock().max(0.0) / 1000.0)
    }
    fn wall(&self) -> f64 {
        self.0.wall()
    }
    fn sleep(&self, d: Duration) {
        self.0.sleep(d.as_secs_f64() * 1000.0);
    }
    fn seed(&self) -> u64 {
        self.0.seed().to_bits()
    }
    fn error(&self, text: &str) {
        self.0.error(text);
    }
    fn fetch(&self, r: Request) -> Result<Reply, Trouble> {
        let headers = r.headers.into_iter().flat_map(|(k, v)| [k, v]).collect();
        let ms = r.wait.as_secs_f64() * 1000.0;
        let a = self.0.fetch(&r.method, &r.url, headers, r.body, ms);
        match (a.status(), a.why().as_str()) {
            (0, "url") => Err(Trouble::BadUrl),
            (0, "late") => Err(Trouble::Late),
            (0, why) => Err(Trouble::Failed(why.to_owned())),
            (status, _) => Ok(Reply {
                status,
                headers: a
                    .headers()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[k, v]| (k.to_lowercase(), v.clone()))
                    .collect(),
                body: a.body(),
            }),
        }
    }
}

/// يجمع المطبوع، فلا نعبر إلى JavaScript مع كل كلمة.
struct Out {
    page: Rc<Page>,
    text: Vec<u8>,
    sent: f64,
}

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.text.extend_from_slice(bytes);
        // قطعة كبيرة، أو مر وقت يلاحظه من ينظر إلى الشاشة.
        if self.text.len() > 16 << 10 || self.page.clock() - self.sent > 50.0 {
            self.flush()?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        // الحرف العربي بايتان، وقد تنتهي القطعة بينهما.
        let whole = match std::str::from_utf8(&self.text) {
            Ok(s) => s.len(),
            Err(e) => e.valid_up_to(),
        };
        if whole > 0 {
            self.page.out(&String::from_utf8_lossy(&self.text[..whole]));
            self.text.drain(..whole);
        }
        self.sent = self.page.clock();
        Ok(())
    }
}

/// يضع ملفاً في الذاكرة قبل التشغيل.
#[wasm_bindgen]
pub fn put(name: &str, bytes: &[u8]) -> Result<(), String> {
    crate::put(name, bytes).map_err(|e| e.to_string())
}

/// يشغّل ملفاً، ويرجع رمز الخروج.
#[wasm_bindgen]
pub fn run(file: &str, page: Page) -> i32 {
    let page = Rc::new(page);
    dad_host::install(Rc::new(Host(page.clone())));
    let from = page.clone();
    let out = Out {
        page,
        text: vec![],
        sent: 0.0,
    };
    let input = Box::new(move |line: &mut String| {
        let Some(text) = from.read() else {
            return Ok(0);
        };
        line.push_str(&text);
        line.push('\n');
        Ok(line.len())
    });
    crate::run(file, vec![], Box::new(out), input)
}

#[wasm_bindgen]
pub fn check(code: &str) -> String {
    crate::check(code)
}

#[wasm_bindgen]
pub fn format(code: &str) -> Option<String> {
    crate::format(code)
}

#[wasm_bindgen]
pub fn complete(code: &str, offset: usize) -> String {
    crate::completions(code, offset).to_string()
}

#[wasm_bindgen]
pub fn hover(code: &str, offset: usize) -> Option<String> {
    crate::about(code, offset)
}

/// خادم اللغة نفسه: رسائل JSON-RPC كما يرسلها أي محرر.
#[wasm_bindgen]
#[derive(Default)]
pub struct Server(crate::Talk);

#[wasm_bindgen]
impl Server {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Server {
        Server::default()
    }

    pub fn message(&mut self, text: &str) -> Vec<String> {
        self.0.message(text)
    }

    /// يُستدعى حين لا تنتظر رسالة أخرى، ليرسل الأخطاء التي تغيرت.
    pub fn settle(&mut self) -> Vec<String> {
        self.0.settle()
    }
}
