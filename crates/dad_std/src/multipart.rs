//! نموذج فيه ملفات: multipart/form-data. كل جزء ترويسات قليلة ثم محتوى خام، وبينها فاصل يختاره المتصفح.

use dad_runtime::find_bytes as find;

/// أكثر عدد أجزاء في نموذج واحد.
const PARTS: usize = 1000;
/// أطول ترويسات لجزء واحد.
const HEAD: usize = 16 << 10;

#[derive(Debug, PartialEq)]
pub struct Part<'a> {
    pub name: String,
    /// غائب إن كان حقلاً عادياً.
    pub file: Option<String>,
    pub kind: String,
    pub body: &'a [u8],
}

/// أجزاء النموذج. None إن لم يكن المحتوى كما تقول المواصفة.
pub fn parts<'a>(content_type: &str, body: &'a [u8]) -> Option<Vec<Part<'a>>> {
    let mark = param(content_type, "boundary").filter(|b| (1..=70).contains(&b.len()))?;
    let mark = format!("\r\n--{mark}");
    let mark = mark.as_bytes();
    // الفاصل الأول قد لا يسبقه سطر.
    let mut rest = match body.strip_prefix(&mark[2..]) {
        Some(rest) => rest,
        None => &body[find(body, mark)? + mark.len()..],
    };
    let mut all = vec![];
    loop {
        if rest.starts_with(b"--") {
            return Some(all);
        }
        let blank = rest.iter().take_while(|b| b" \t".contains(b)).count();
        rest = rest[blank..].strip_prefix(b"\r\n")?;
        let near = &rest[..rest.len().min(HEAD)];
        let (head, start) = match rest.strip_prefix(b"\r\n") {
            Some(_) => (&b""[..], 2),
            None => {
                let at = find(near, b"\r\n\r\n")?;
                (&rest[..at], at + 4)
            }
        };
        rest = &rest[start..];
        // محتوى فارغ قد يأتي بلا سطره: الفاصل مباشرة بعد الترويسات.
        let end = find(rest, mark)?;
        let (name, file, kind) = described(&String::from_utf8_lossy(head))?;
        all.push(Part {
            name,
            file,
            kind,
            body: &rest[..end],
        });
        if all.len() > PARTS {
            return None;
        }
        rest = &rest[end + mark.len()..];
    }
}

/// (الاسم، اسم الملف، النوع).
fn described(head: &str) -> Option<(String, Option<String>, String)> {
    let mut named = None;
    let mut kind = None;
    for line in head.split("\r\n") {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.eq_ignore_ascii_case("content-disposition") {
            let first = value.split(';').next().unwrap_or_default().trim();
            if !first.eq_ignore_ascii_case("form-data") {
                return None;
            }
            named = Some((param(value, "name")?, param(value, "filename")));
        } else if key.eq_ignore_ascii_case("content-type") {
            kind = Some(value.trim().to_owned());
        }
    }
    let (name, file) = named?;
    let usual = match file {
        Some(_) => "application/octet-stream",
        None => "text/plain",
    };
    // المتصفحات تكتب هذه المحارف الثلاثة هكذا داخل الاسم، ولا ترمّز غيرها.
    let plain = |s: String| {
        s.replace("%22", "\"")
            .replace("%0D", "\r")
            .replace("%0A", "\n")
    };
    Some((
        plain(name),
        file.map(|f| base(&plain(f))),
        kind.unwrap_or_else(|| usual.to_owned()),
    ))
}

/// آخر جزء من الاسم: بعض العملاء يرسل المسار كله، والمهاجم يرسل «../..».
fn base(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).collect();
    match clean.trim() {
        "." | ".." => String::new(),
        s => s.to_owned(),
    }
}

/// قيمة معامل بعد `;` في ترويسة، بعلامتي تنصيص أو بدونهما.
fn param(value: &str, wanted: &str) -> Option<String> {
    let mut rest = value.split_once(';')?.1;
    loop {
        rest = rest.trim_start_matches([' ', '\t', ';']);
        let (key, after) = rest.split_once('=')?;
        let (text, next) = match after.strip_prefix('"') {
            Some(quoted) => quoted_text(quoted)?,
            None => {
                let end = after.find(';').unwrap_or(after.len());
                (after[..end].trim().to_owned(), &after[end..])
            }
        };
        if key.trim().eq_ignore_ascii_case(wanted) {
            return Some(text);
        }
        rest = next;
    }
}

fn quoted_text(s: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[at + 1..])),
            '\\' if matches!(chars.peek(), Some((_, '"' | '\\'))) => {
                out.extend(chars.next().map(|(_, c)| c));
            }
            c => out.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: &str = "multipart/form-data; boundary=XX";

    fn shown(body: &str) -> Option<Vec<String>> {
        let all = parts(KIND, body.as_bytes())?;
        let one = |p: &Part| {
            let body = String::from_utf8_lossy(p.body);
            format!("{}|{:?}|{}|{body}", p.name, p.file, p.kind)
        };
        Some(all.iter().map(one).collect())
    }

    #[test]
    fn fields_and_files() {
        let body = "--XX\r\nContent-Disposition: form-data; name=\"الاسم\"\r\n\r\nسلمى\r\n--XX\r\ncontent-disposition: form-data; name=\"a%22b\"; filename=\"C:\\x\\صورة.png\"\r\nContent-Type: image/png\r\n\r\n\r\n--X\r\n\r\n--XX--\r\nخاتمة";
        let want = [
            "الاسم|None|text/plain|سلمى",
            "a\"b|Some(\"صورة.png\")|image/png|\r\n--X\r\n",
        ];
        assert_eq!(shown(body).unwrap(), want);
        assert_eq!(shown(&format!("مقدمة\r\n{body}")).unwrap(), want);
        let quoted = "multipart/form-data; charset=utf-8; Boundary=\"XX\"";
        assert_eq!(parts(quoted, body.as_bytes()).unwrap().len(), 2);
        assert_eq!(shown("--XX--").unwrap().len(), 0);
    }

    #[test]
    fn names_never_carry_a_path() {
        for (sent, got) in [
            ("../../etc/passwd", "passwd"),
            ("..", ""),
            ("a\\\\..\\\\b.txt", "b.txt"),
            ("/", ""),
            ("س.png", "س.png"),
            ("a\u{0}b", "ab"),
        ] {
            let body = format!("--XX\r\nContent-Disposition: form-data; name=f; filename=\"{sent}\"\r\n\r\nx\r\n--XX--");
            let all = parts(KIND, body.as_bytes()).unwrap();
            assert_eq!(all[0].file.as_deref(), Some(got), "{sent}");
        }
    }

    #[test]
    fn malformed() {
        for body in [
            "",
            "--XX",
            "--XX\r\n",
            "--XX\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nبلا نهاية",
            "--XX\r\nContent-Disposition: form-data\r\n\r\nx\r\n--XX--",
            "--XX\r\nContent-Disposition: attachment; name=a\r\n\r\nx\r\n--XX--",
            "--XX\r\nX: y\r\n\r\nx\r\n--XX--",
            "--YY\r\nContent-Disposition: form-data; name=a\r\n\r\nx\r\n--YY--",
        ] {
            assert_eq!(shown(body), None, "{body}");
        }
        for kind in [
            "multipart/form-data",
            "multipart/form-data; boundary=",
            "x; boundary=\"X",
        ] {
            assert_eq!(parts(kind, b"--XX--"), None);
        }
        let one = "--XX\r\nContent-Disposition: form-data; name=a\r\n\r\nx\r\n";
        assert_eq!(shown(&format!("{}--XX--", one.repeat(PARTS + 1))), None);
    }

    /// لا انهيار مهما كان المدخل.
    #[test]
    fn damaged() {
        let count = dad_host::env::var("DAD_FUZZ").and_then(|n| n.parse().ok());
        let whole = "--XX\r\nContent-Disposition: form-data; name=\"a\\\"b\"; filename=\"س\"\r\nContent-Type: x\r\n\r\nabc\r\n--XX\r\nContent-Disposition: form-data; name=c\r\n\r\n\r\n--XX--".as_bytes();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..count.unwrap_or(5000) {
            let mut dice = |n: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed % n as u64) as usize
            };
            let mut text = whole.to_vec();
            for _ in 0..=dice(4) {
                let at = dice(text.len().max(1));
                if at == text.len() {
                    break;
                }
                match dice(4) {
                    0 => text[at] = dice(256) as u8,
                    1 => drop(text.remove(at)),
                    2 => text.insert(at, b"\r\n:;-X\"\\="[dice(9)]),
                    _ => text.truncate(at + 1),
                }
            }
            let _ = parts(KIND, &text);
            let _ = parts(&String::from_utf8_lossy(&text), whole);
        }
    }
}
