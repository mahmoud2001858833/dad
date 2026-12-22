/// يحوّل الأرقام الغربية في النص إلى مشرقية، ويترك الباقي كما هو.
pub fn to_eastern(s: &str) -> String {
    s.chars()
        .map(|c| match c.to_digit(10) {
            Some(d) => char::from_u32(0x0660 + d).unwrap_or(c),
            None => c,
        })
        .collect()
}

/// يكتب عدداً بالأرقام المشرقية.
pub fn eastern(n: usize) -> String {
    to_eastern(&n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_digits_only() {
        assert_eq!(to_eastern("س2 = 10"), "س٢ = ١٠");
        assert_eq!(eastern(1907), "١٩٠٧");
    }
}
