use dad_span::eastern;

fn count(n: usize, one: &str, two: &str, few: &str, many: &str, base: &str) -> String {
    match (n, n % 100) {
        (1, _) => one.into(),
        (2, _) => two.into(),
        (_, 3..=10) => format!("{} {few}", eastern(n)),
        (_, 11..=99) => format!("{} {many}", eastern(n)),
        _ => format!("{} {base}", eastern(n)),
    }
}

/// «خطأ واحد»، «خطآن»، «٥ أخطاء»، «٣٠ خطأً»...
pub fn count_errors(n: usize) -> String {
    count(n, "خطأ واحد", "خطآن", "أخطاء", "خطأً", "خطأ")
}

pub fn count_warnings(n: usize) -> String {
    count(n, "تحذير واحد", "تحذيران", "تحذيرات", "تحذيراً", "تحذير")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_plurals() {
        assert_eq!(count_errors(1), "خطأ واحد");
        assert_eq!(count_errors(2), "خطآن");
        assert_eq!(count_errors(5), "٥ أخطاء");
        assert_eq!(count_errors(30), "٣٠ خطأً");
        assert_eq!(count_errors(100), "١٠٠ خطأ");
        assert_eq!(count_errors(103), "١٠٣ أخطاء");
        assert_eq!(count_warnings(11), "١١ تحذيراً");
    }
}
