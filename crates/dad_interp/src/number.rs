//! تحويل الأعداد من النص وإليه.

use dad_lexer::{digit_value, DigitSystem};
use num_bigint::BigInt;

/// أقصر تمثيل يعطي القيمة نفسها، بأرقام غربية ونقطة.
pub fn format_float(v: f64) -> String {
    let a = v.abs();
    if a != 0.0 && !(1e-4..1e16).contains(&a) {
        return format!("{v:e}");
    }
    let s = v.to_string();
    if s.contains('.') {
        s
    } else {
        s + ".0"
    }
}

/// `s` مكتوب بأرقام غربية ونقطة عشرية.
pub fn western_to(s: String, western: bool) -> String {
    if western {
        s
    } else {
        dad_span::to_eastern(&s).replace('.', "٫")
    }
}

/// يحوّل نصاً كتبه المستخدم إلى أرقام غربية ونقطة. يقبل النظامين، ويرفض الخلط بينهما.
fn clean(text: &str) -> Option<String> {
    let mut system: Option<DigitSystem> = None;
    let mut out = String::new();
    let mut last_digit = false;
    let mut chars = text.trim().chars().peekable();
    while let Some(c) = chars.next() {
        if let Some((d, s)) = digit_value(c) {
            if *system.get_or_insert(s) != s {
                return None;
            }
            out.push((b'0' + d) as char);
            last_digit = true;
            continue;
        }
        match c {
            '+' | '-' | 'e' | 'E' => out.push(c),
            '٫' | '.' => out.push('.'),
            '_' if last_digit && chars.peek().is_some_and(|c| digit_value(*c).is_some()) => {}
            _ => return None,
        }
        last_digit = false;
    }
    Some(out)
}

pub fn parse_int(text: &str) -> Option<BigInt> {
    clean(text)?.parse().ok()
}

pub fn parse_float(text: &str) -> Option<f64> {
    let s = clean(text)?;
    s.contains(|c: char| c.is_ascii_digit())
        .then(|| s.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_print_shortest() {
        for (v, want) in [
            (2.5, "2.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (4.0, "4.0"),
            (-0.5, "-0.5"),
            (1e16, "1e16"),
            (1.5e-7, "1.5e-7"),
            (123456789.25, "123456789.25"),
        ] {
            assert_eq!(format_float(v), want);
        }
    }

    #[test]
    fn parses_both_systems() {
        assert_eq!(parse_int(" ٤٢ "), Some(42.into()));
        assert_eq!(parse_int("-1_000"), Some((-1000).into()));
        assert_eq!(parse_int("١2"), None);
        assert_eq!(parse_int("٣٫٥"), None);
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("سلام"), None);
        assert_eq!(parse_float("٣٫٥"), Some(3.5));
        assert_eq!(parse_float("7"), Some(7.0));
        assert_eq!(parse_float("e"), None);
        assert_eq!(parse_float("."), None);
    }
}
