//! ملفات ثابتة يرسلها الخادم: أين هي على القرص، وما نوعها، وأي جزء منها طُلب.

use dad_host::fs;
use std::path::{Path, PathBuf};

/// ما في المجلد لهذا الجزء من الرابط.
pub enum Found {
    File(PathBuf),
    /// مجلد فيه index.html، والرابط بلا «/» في آخره: الروابط النسبية في الصفحة ستُفهم خطأ.
    NeedsSlash,
    None,
}

/// يبحث عن الملف ولا يخرج من المجلد، لا بـ «..» ولا برابط رمزي. وما يبدأ بنقطة مخفي.
pub fn find(root: &Path, rest: &str) -> Found {
    let slash = rest.is_empty() || rest.ends_with('/');
    let mut path = root.to_owned();
    for part in rest.split('/').filter(|p| !p.is_empty()) {
        let hidden = part.starts_with('.') && part != ".well-known";
        // على ويندوز «\» فاصل، و«ملف.txt:سر» محتوى آخر، والنقطة والفراغ في الآخر يُحذفان.
        let odd = part.contains(['\\', ':', '\0']) || part.ends_with(['.', ' ']);
        if hidden || odd {
            return Found::None;
        }
        path.push(part);
    }
    let (Ok(root), Ok(mut path)) = (fs::canonicalize(root), fs::canonicalize(&path)) else {
        return Found::None;
    };
    if !path.starts_with(&root) {
        return Found::None;
    }
    if fs::is_dir(&path) {
        let Ok(index) = fs::canonicalize(path.join("index.html")) else {
            return Found::None;
        };
        if !index.starts_with(&root) {
            return Found::None;
        }
        if !slash {
            return Found::NeedsSlash;
        }
        path = index;
    } else if slash {
        return Found::None;
    }
    match fs::is_file(&path) {
        true => Found::File(path),
        false => Found::None,
    }
}

/// نوع المحتوى من امتداد الاسم.
pub fn kind(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str());
    match ext.unwrap_or_default().to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "txt" | "md" | "dad" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" | "oga" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// هل النسخة التي عند الزائر هي هذه؟
pub fn fresh(sent: &str, tag: &str) -> bool {
    let plain = |t: &str| t.trim().trim_start_matches("W/").to_owned();
    sent.split(',').any(|t| t.trim() == "*" || plain(t) == tag)
}

#[derive(Debug, PartialEq)]
pub enum Slice {
    Whole,
    /// من أين، وكم.
    Part(u64, u64),
    /// يبدأ بعد نهاية الملف.
    Outside,
}

/// ما طلبته ترويسة Range. مشغّل الفيديو يطلب أجزاء. ما لا نفهمه نرسل له الملف كله، كما تسمح المواصفة.
pub fn slice(range: &str, len: u64) -> Slice {
    let read = || {
        let (from, to) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
        let number = |s: &str| match s.bytes().all(|b| b.is_ascii_digit()) {
            true => s.parse::<u64>().ok(),
            false => None,
        };
        Some(match (from, to) {
            ("", last) => {
                let last = number(last)?.min(len);
                match last {
                    0 => Slice::Outside,
                    n => Slice::Part(len - n, n),
                }
            }
            (from, to) => {
                let from = number(from)?;
                let to = match to {
                    "" => u64::MAX,
                    to => number(to)?,
                };
                if to < from {
                    return None;
                }
                if from >= len {
                    return Some(Slice::Outside);
                }
                Slice::Part(from, to.min(len - 1) - from + 1)
            }
        })
    };
    read().unwrap_or(Slice::Whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        use Slice::*;
        for (range, want) in [
            ("bytes=0-3", Part(0, 4)),
            ("bytes=4-", Part(4, 6)),
            ("bytes=0-99", Part(0, 10)),
            ("bytes=-3", Part(7, 3)),
            ("bytes=-99", Part(0, 10)),
            ("bytes=9-9", Part(9, 1)),
            ("bytes=10-", Outside),
            ("bytes=-0", Outside),
            ("bytes=3-1", Whole),
            ("bytes=-", Whole),
            ("bytes=0-1,3-4", Whole),
            ("bytes=+1-2", Whole),
            ("items=0-1", Whole),
            ("", Whole),
        ] {
            assert_eq!(slice(range, 10), want, "{range}");
        }
        assert_eq!(slice("bytes=0-", 0), Outside);
    }

    #[test]
    fn tags() {
        assert!(fresh("\"a\", W/\"b\"", "\"b\"") && fresh("*", "\"b\""));
        assert!(!fresh("\"a\"", "\"b\"") && !fresh("", "\"b\""));
    }
}
