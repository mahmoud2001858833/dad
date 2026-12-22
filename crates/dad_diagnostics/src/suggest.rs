/// مسافة Damerau-Levenshtein: تبديل حرفين متجاورين يُحسب خطأً واحداً.
pub fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

/// أقرب مرشح للاسم، إن كان قريباً بما يكفي. الأسماء يجب أن تكون مطبَّعة.
/// عند التعادل يفوز المرشح الأسبق، فرتّب المرشحين حسب الأهمية.
pub fn closest<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let len = name.chars().count();
    let max = match len {
        0..=2 => 0,
        3..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        if c.chars().count().abs_diff(len) > max {
            continue;
        }
        let d = distance(name, c);
        if d > 0 && d <= max && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

/// المقابل العربي لكلمة شائعة من Python أو لغات أخرى.
pub fn foreign_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "print" | "println" | "echo" | "printf" => "اطبع",
        "input" => "اقرأ",
        "len" => "طول",
        "range" => "مدى",
        "type" => "نوع",
        "str" => "نص",
        "int" => "عدد",
        "float" => "عشري",
        "if" => "إذا",
        "else" => "وإلا",
        "elif" => "وإلا إذا",
        "while" => "طالما",
        "for" => "لكل",
        "in" => "في",
        "break" => "توقف",
        "continue" => "تابع",
        "def" | "function" | "func" | "fn" | "lambda" => "دالة",
        "return" => "أرجع",
        "end" => "انتهى",
        "True" | "true" => "صح",
        "False" | "false" => "خطأ",
        "None" | "null" | "nil" => "عدم",
        "and" => "و",
        "or" => "أو",
        "not" => "ليس",
        "is" => "هو",
        "class" => "صنف",
        "self" | "this" => "ذات",
        "import" => "استورد",
        "from" => "من",
        "as" => "باسم",
        "try" => "حاول",
        "except" | "catch" => "التقط",
        "finally" => "أخيراً",
        "raise" | "throw" => "ارفع",
        "pass" => "تجاوز",
        "var" | "let" => "متغير",
        "const" => "ثابت",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        assert_eq!(distance("مجموع", "مجموع"), 0);
        assert_eq!(distance("مجمع", "مجموع"), 1);
        assert_eq!(distance("اطبع", "ابطع"), 1);
        assert_eq!(distance("", "سلام"), 4);
    }

    #[test]
    fn picks_the_nearest() {
        assert_eq!(closest("المجمع", ["العدد", "المجموع"]), Some("المجموع"));
        assert_eq!(closest("اطيع", ["اطبع", "اقرا"]), Some("اطبع"));
        assert_eq!(closest("شمس", ["قمر", "بحر"]), None);
    }

    #[test]
    fn short_names_get_no_guess() {
        assert_eq!(closest("س", ["ص"]), None);
    }

    #[test]
    fn python_words() {
        assert_eq!(foreign_word("print"), Some("اطبع"));
        assert_eq!(foreign_word("while"), Some("طالما"));
        assert_eq!(foreign_word("مرحبا"), None);
    }
}
