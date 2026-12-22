//! ترميزات النصوص. UTF-8 هو الافتراضي على كل الأنظمة، والباقي لقراءة الملفات القديمة.

use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// ترميز ويندوز العربي القديم.
    Windows1256,
}

pub const NAMES: &str = "utf-8 أو utf-16 أو windows-1256";

impl Encoding {
    pub fn named(name: &str) -> Option<Encoding> {
        Some(match name.to_ascii_lowercase().replace('_', "-").as_str() {
            "utf-8" | "utf8" => Encoding::Utf8,
            "utf-16" | "utf16" | "utf-16le" | "utf-16-le" => Encoding::Utf16Le,
            "utf-16be" | "utf-16-be" => Encoding::Utf16Be,
            "windows-1256" | "cp1256" => Encoding::Windows1256,
            _ => return None,
        })
    }

    /// علامة BOM في أول الملف تُحذف. الخطأ: رقم أول بايت لا يصلح.
    pub fn decode(self, bytes: &[u8]) -> Result<String, usize> {
        match self {
            Encoding::Utf8 => {
                let skipped = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
                let text = std::str::from_utf8(skipped);
                text.map(str::to_owned)
                    .map_err(|e| e.valid_up_to() + bytes.len() - skipped.len())
            }
            Encoding::Windows1256 => Ok(bytes.iter().map(|b| char_1256(*b)).collect()),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let (big, rest) = match bytes {
                    [0xFF, 0xFE, rest @ ..] => (false, rest),
                    [0xFE, 0xFF, rest @ ..] => (true, rest),
                    all => (self == Encoding::Utf16Be, all),
                };
                let (pairs, odd) = rest.as_chunks::<2>();
                if !odd.is_empty() {
                    return Err(bytes.len() - 1);
                }
                let units = pairs.iter().map(|p| match big {
                    true => u16::from_be_bytes(*p),
                    false => u16::from_le_bytes(*p),
                });
                let mut out = String::new();
                for c in char::decode_utf16(units) {
                    out.push(c.map_err(|_| bytes.len() - rest.len() + out.len())?);
                }
                Ok(out)
            }
        }
    }

    /// الخطأ: أول محرف لا يوجد في هذا الترميز. `start` بداية الملف، فتُكتب فيها علامة UTF-16.
    pub fn encode(self, text: &str, start: bool) -> Result<Cow<'_, [u8]>, char> {
        let units = |big: bool| {
            let mark = start.then_some(0xFEFF);
            let all = mark.into_iter().chain(text.encode_utf16());
            all.flat_map(|u| match big {
                true => u.to_be_bytes(),
                false => u.to_le_bytes(),
            })
            .collect::<Vec<u8>>()
        };
        Ok(match self {
            Encoding::Utf8 => Cow::Borrowed(text.as_bytes()),
            Encoding::Utf16Le => units(false).into(),
            Encoding::Utf16Be => units(true).into(),
            Encoding::Windows1256 => {
                let all: Result<Vec<u8>, char> = text.chars().map(byte_1256).collect();
                all?.into()
            }
        })
    }
}

fn char_1256(b: u8) -> char {
    match b {
        0..128 => b as char,
        _ => HIGH_1256[b as usize - 128],
    }
}

fn byte_1256(c: char) -> Result<u8, char> {
    if c.is_ascii() {
        return Ok(c as u8);
    }
    let at = HIGH_1256.iter().position(|x| *x == c).ok_or(c)?;
    Ok(at as u8 + 128)
}

#[rustfmt::skip]
const HIGH_1256: [char; 128] = [
    '\u{20AC}', '\u{067E}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0679}', '\u{2039}', '\u{0152}', '\u{0686}', '\u{0698}', '\u{0688}',
    '\u{06AF}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{06A9}', '\u{2122}', '\u{0691}', '\u{203A}', '\u{0153}', '\u{200C}', '\u{200D}', '\u{06BA}',
    '\u{00A0}', '\u{060C}', '\u{00A2}', '\u{00A3}', '\u{00A4}', '\u{00A5}', '\u{00A6}', '\u{00A7}',
    '\u{00A8}', '\u{00A9}', '\u{06BE}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{00AF}',
    '\u{00B0}', '\u{00B1}', '\u{00B2}', '\u{00B3}', '\u{00B4}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
    '\u{00B8}', '\u{00B9}', '\u{061B}', '\u{00BB}', '\u{00BC}', '\u{00BD}', '\u{00BE}', '\u{061F}',
    '\u{06C1}', '\u{0621}', '\u{0622}', '\u{0623}', '\u{0624}', '\u{0625}', '\u{0626}', '\u{0627}',
    '\u{0628}', '\u{0629}', '\u{062A}', '\u{062B}', '\u{062C}', '\u{062D}', '\u{062E}', '\u{062F}',
    '\u{0630}', '\u{0631}', '\u{0632}', '\u{0633}', '\u{0634}', '\u{0635}', '\u{0636}', '\u{00D7}',
    '\u{0637}', '\u{0638}', '\u{0639}', '\u{063A}', '\u{0640}', '\u{0641}', '\u{0642}', '\u{0643}',
    '\u{00E0}', '\u{0644}', '\u{00E2}', '\u{0645}', '\u{0646}', '\u{0647}', '\u{0648}', '\u{00E7}',
    '\u{00E8}', '\u{00E9}', '\u{00EA}', '\u{00EB}', '\u{0649}', '\u{064A}', '\u{00EE}', '\u{00EF}',
    '\u{064B}', '\u{064C}', '\u{064D}', '\u{064E}', '\u{00F4}', '\u{064F}', '\u{0650}', '\u{00F7}',
    '\u{0651}', '\u{00F9}', '\u{0652}', '\u{00FB}', '\u{00FC}', '\u{200E}', '\u{200F}', '\u{06D2}',
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for e in [
            Encoding::Utf8,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Windows1256,
        ] {
            let bytes = e.encode("مرحباً، ضاد!", true).unwrap();
            assert_eq!(e.decode(&bytes).unwrap(), "مرحباً، ضاد!", "{e:?}");
        }
        assert_eq!(Encoding::Windows1256.encode("🙂", true), Err('🙂'));
    }

    #[test]
    fn marks_and_bad_bytes() {
        assert_eq!(Encoding::Utf8.decode(b"\xEF\xBB\xBFa").unwrap(), "a");
        assert_eq!(Encoding::Utf8.decode(b"ab\xFF"), Err(2));
        assert_eq!(Encoding::Utf16Le.decode(b"\xFE\xFF\0a").unwrap(), "a");
        assert_eq!(Encoding::Utf16Le.decode(b"a"), Err(0));
    }
}
