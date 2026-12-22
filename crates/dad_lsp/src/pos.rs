//! التحويل بين مواقعنا (بايتات) ومواقع البروتوكول (سطر وعمود)، وبين المسارات وعناوين file://.
//!
//! العمود في البروتوكول بوحدات UTF-16 ما لم يتفق الطرفان على UTF-8. الحرف العربي وحدة واحدة
//! في UTF-16 وبايتان في UTF-8، والرمز التعبيري وحدتان وأربعة بايتات.

use dad_span::Span;
use lsp_types::{Position, Range, Uri};
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16,
}

/// سطور نص واحد.
pub struct Lines<'a> {
    src: &'a str,
    starts: Vec<usize>,
    enc: Encoding,
}

impl<'a> Lines<'a> {
    pub fn new(src: &'a str, enc: Encoding) -> Self {
        // المحرر لا يرى علامة BOM في أول الملف.
        let first = if src.starts_with('\u{FEFF}') { 3 } else { 0 };
        let mut starts = vec![first];
        let bytes = src.as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            // البروتوكول يعد \r وحدها نهاية سطر أيضاً.
            if *b == b'\n' || *b == b'\r' && bytes.get(i + 1) != Some(&b'\n') {
                starts.push(i + 1);
            }
        }
        Lines { src, starts, enc }
    }

    fn width(&self, c: char) -> usize {
        match self.enc {
            Encoding::Utf8 => c.len_utf8(),
            Encoding::Utf16 => c.len_utf16(),
        }
    }

    pub fn position(&self, byte: usize) -> Position {
        let mut byte = byte.min(self.src.len());
        while !self.src.is_char_boundary(byte) {
            byte -= 1;
        }
        let line = self.starts.partition_point(|s| *s <= byte).max(1) - 1;
        let start = self.starts[line].min(byte);
        let units: usize = self.src[start..byte].chars().map(|c| self.width(c)).sum();
        Position::new(line as u32, units as u32)
    }

    /// موقع خارج السطر يصبح آخره، وموقع خارج الملف يصبح آخره.
    pub fn offset(&self, p: Position) -> usize {
        let Some(&start) = self.starts.get(p.line as usize) else {
            return self.src.len();
        };
        let next = self.starts.get(p.line as usize + 1);
        let end = next.copied().unwrap_or(self.src.len());
        let line = self.src[start..end].trim_end_matches(['\n', '\r']);
        let mut left = p.character as usize;
        for (i, c) in line.char_indices() {
            let w = self.width(c);
            if left < w {
                return start + i;
            }
            left -= w;
        }
        start + line.len()
    }

    pub fn range(&self, s: Span) -> Range {
        Range::new(
            self.position(s.start as usize),
            self.position(s.end as usize),
        )
    }

    /// أجزاء المدى، كل سطر وحده: (الموقع، والطول بوحدات البروتوكول).
    pub fn pieces(&self, s: Span) -> Vec<(Position, u32)> {
        let (from, to) = (s.start as usize, (s.end as usize).min(self.src.len()));
        let mut out = vec![];
        let mut at = from;
        while at < to {
            let line = self.starts.partition_point(|s| *s <= at);
            let end = self.starts.get(line).copied().unwrap_or(to).min(to);
            let text = self.src.get(at..end).unwrap_or("");
            let text = text.trim_end_matches(['\n', '\r']);
            let units: usize = text.chars().map(|c| self.width(c)).sum();
            if units > 0 {
                out.push((self.position(at), units as u32));
            }
            at = end.max(at + 1);
        }
        out
    }
}

pub fn to_path(uri: &Uri) -> Option<PathBuf> {
    let rest = uri.as_str().strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let rest = rest.split(['?', '#']).next()?;
    let (mut bytes, mut i) = (vec![], 0);
    let raw = rest.as_bytes();
    while i < raw.len() {
        let hex = raw.get(i + 1..i + 3).filter(|_| raw[i] == b'%');
        let hex = hex.and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                bytes.push(b);
                i += 3;
            }
            None => {
                bytes.push(raw[i]);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // ‏/C:/مجلد على ويندوز
    let drive = path.as_bytes().get(2) == Some(&b':');
    Some(PathBuf::from(if cfg!(windows) && drive {
        &path[1..]
    } else {
        &path
    }))
}

pub fn to_uri(path: &Path) -> Option<Uri> {
    let mut text = path.to_str()?.to_owned();
    if cfg!(windows) {
        text = text.replace('\\', "/");
    }
    let mut out = String::from("file://");
    if !text.starts_with('/') {
        out.push('/');
    }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Uri::from_str(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dad_span::FileId;

    /// أ وحدة، والرمز التعبيري وحدتان في UTF-16.
    const TEXT: &str = "متغير س = \"😀أ\"\r\nاطبع(س)\n";

    #[test]
    fn arabic_and_emoji_in_utf16() {
        let l = Lines::new(TEXT, Encoding::Utf16);
        let emoji = TEXT.find('😀').unwrap();
        assert_eq!(l.position(emoji), Position::new(0, 11));
        assert_eq!(l.position(emoji + 4), Position::new(0, 13));
        assert_eq!(l.position(emoji + 6), Position::new(0, 14));
        // داخل الرمز التعبيري نرجع إلى أوله.
        assert_eq!(l.offset(Position::new(0, 12)), emoji);
        assert_eq!(l.offset(Position::new(1, 4)), TEXT.find('(').unwrap());
    }

    #[test]
    fn arabic_and_emoji_in_utf8() {
        let l = Lines::new(TEXT, Encoding::Utf8);
        let emoji = TEXT.find('😀').unwrap();
        assert_eq!(l.position(emoji), Position::new(0, emoji as u32));
        assert_eq!(l.offset(Position::new(0, emoji as u32 + 4)), emoji + 4);
    }

    #[test]
    fn every_place_goes_and_comes_back() {
        for enc in [Encoding::Utf8, Encoding::Utf16] {
            let l = Lines::new(TEXT, enc);
            for (i, c) in TEXT.char_indices() {
                if c != '\n' {
                    assert_eq!(l.offset(l.position(i)), i, "{enc:?} {i}");
                }
            }
        }
    }

    #[test]
    fn outside_the_text_is_its_end() {
        let l = Lines::new(TEXT, Encoding::Utf16);
        assert_eq!(l.offset(Position::new(0, 999)), TEXT.find('\r').unwrap());
        assert_eq!(l.offset(Position::new(99, 0)), TEXT.len());
        assert_eq!(l.position(9999), Position::new(2, 0));
    }

    #[test]
    fn a_bom_takes_no_column() {
        let l = Lines::new("\u{FEFF}س", Encoding::Utf16);
        assert_eq!(l.position(3), Position::new(0, 0));
        assert_eq!(l.offset(Position::new(0, 0)), 3);
    }

    #[test]
    fn long_strings_split_by_line() {
        let src = "أب\r\nجدس\n";
        let l = Lines::new(src, Encoding::Utf16);
        let all = l.pieces(Span::new(FileId(0), 2, src.len()));
        assert_eq!(all, [(Position::new(0, 1), 1), (Position::new(1, 0), 3)]);
    }

    #[test]
    fn paths_and_uris() {
        let p = Path::new("/tmp/مجلد لي/أ.dad");
        let uri = to_uri(p).unwrap();
        assert!(uri.as_str().is_ascii());
        assert_eq!(to_path(&uri).unwrap(), p);
        let other = Uri::from_str("untitled:Untitled-1").unwrap();
        assert_eq!(to_path(&other), None);
    }
}
