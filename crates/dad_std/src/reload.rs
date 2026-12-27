//! تحديث الصفحة تلقائياً أثناء التطوير، مع `dad run --watch`.
//!
//! من شغّل البرنامج يضع في البيئة مجلد المشروع. عندها يضيف الخادم إلى كل صفحة سطراً يبقيها متصلة
//! بنا، وتُعاد حين يتغير ملف تعرضه، أو حين يعود الخادم بعد أن أعاد `dad` تشغيله.

use crate::http::Headers;
use crate::server::Body;
use dad_host::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

/// متغير البيئة الذي يضعه `dad run --watch`.
pub const LIVE_ENV: &str = "DAD_LIVE";

pub const SCRIPT_AT: &str = "/_dad/live.js";
pub const EVENTS_AT: &str = "/_dad/live";
pub const SCRIPT: &str = r#"(() => {
  let seen;
  const listen = () => {
    const events = new EventSource("/_dad/live");
    events.onmessage = (e) => {
      if (seen && seen !== e.data) location.reload();
      seen = e.data;
    };
    events.onerror = () => {
      if (events.readyState === EventSource.CLOSED) setTimeout(listen, 500);
    };
  };
  listen();
})();
"#;
const TAG: &str = "\n<script src=\"/_dad/live.js\"></script>\n";

/// ما تعرضه الصفحات. ليس فيها ما يكتبه البرنامج عادة، مثل json وقواعد البيانات، فلا تدور الصفحة.
const SHOWN: &[&str] = &[
    "html", "htm", "css", "js", "mjs", "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "ico",
    "woff", "woff2",
];
/// أكثر ما ننظر فيه كل مرة.
const MOST: usize = 20_000;

pub struct Live {
    folder: PathBuf,
    /// يختلف في كل تشغيل.
    boot: u128,
}

/// هل يعمل البرنامج تحت `dad run --watch`؟
pub fn on() -> Option<&'static Live> {
    static ON: OnceLock<Option<Live>> = OnceLock::new();
    ON.get_or_init(|| {
        let folder = std::env::var_os(LIVE_ENV)?;
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        Some(Live {
            folder: folder.into(),
            boot: now.unwrap_or_default().as_nanos(),
        })
    })
    .as_ref()
}

impl Live {
    /// يتغير إن تغير ملف تعرضه الصفحات، أو أُعيد التشغيل.
    pub fn stamp(&self) -> String {
        let mut h = DefaultHasher::new();
        let mut left = MOST;
        walk(&self.folder, &mut h, &mut left);
        format!("{:x}-{:x}", self.boot, h.finish())
    }

    /// يضيف السطر إلى صفحة كاملة يفتحها المتصفح.
    pub fn add_to(&self, asked: &Headers, status: u16, headers: &Headers, body: &mut Body) {
        let find = |all: &Headers, name: &str| -> String {
            let found = all.iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
            found.map_or(String::new(), |(_, v)| v.to_ascii_lowercase())
        };
        let to = find(asked, "sec-fetch-dest");
        let plain = find(headers, "content-encoding").is_empty();
        if status == 206 || !plain || !find(headers, "content-type").starts_with("text/html") {
            return;
        }
        if !matches!(to.as_str(), "document" | "") {
            return;
        }
        if let Body::File(file, len) = body {
            let mut all = vec![];
            if file.take(*len).read_to_end(&mut all).is_err() {
                return;
            }
            *body = Body::Bytes(all);
        }
        if let Body::Bytes(page) = body {
            // متصفح قديم لا يقول ماذا يطلب: صفحة كاملة لا جزء منها.
            let whole = || {
                let start = String::from_utf8_lossy(&page[..page.len().min(512)]);
                start.to_ascii_lowercase().contains("<html")
            };
            if !page.is_empty() && (to == "document" || whole()) {
                page.extend_from_slice(TAG.as_bytes());
            }
        }
    }
}

fn walk(folder: &Path, h: &mut DefaultHasher, left: &mut usize) {
    let Ok(all) = fs::read_dir(folder) else {
        return;
    };
    let mut all: Vec<_> = all.flatten().map(|e| e.path()).collect();
    all.sort();
    for path in all {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || matches!(&*name, "node_modules" | "target") {
            continue;
        }
        let Ok(info) = fs::symlink_metadata(&path) else {
            continue;
        };
        if info.is_dir() {
            walk(&path, h, left);
            continue;
        }
        let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        if end.is_some_and(|e| SHOWN.contains(&e.as_str())) {
            (&path, info.len(), info.modified().ok()).hash(h);
        }
    }
}
