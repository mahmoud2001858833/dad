//! أسماء الحزم. اسمان يتشابهان في العين اسم واحد، حتى لا ينتحل أحد حزمة غيره.

use dad_lexer::normalize_ident;

/// هل يصلح اسماً لحزمة؟ يُكتب بعد «استورد»، ويصير جزءاً من مسار في الذاكرة المؤقتة.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("الاسم فارغ".into());
    }
    if name.chars().count() > 64 {
        return Err("الاسم أطول من ٦٤ حرفاً".into());
    }
    let starts = |c: char| unicode_ident::is_xid_start(c);
    let inside = |c: char| unicode_ident::is_xid_continue(c) || c == '_';
    if !name.chars().next().is_some_and(starts) {
        return Err("يبدأ الاسم بحرف".into());
    }
    if let Some(c) = name.chars().find(|c| !inside(*c)) {
        return Err(match c {
            ' ' | '-' => "ضع بين الكلمات شرطة سفلية «_»".into(),
            c if c.is_control() || !c.is_alphanumeric() && !c.is_ascii() => {
                format!("فيه محرف لا يُقبل ‹U+{:04X}›", c as u32)
            }
            c => format!("«{c}» لا تُقبل في الاسم"),
        });
    }
    let arabic = |c: char| ('\u{0600}'..='\u{06FF}').contains(&c) && c.is_alphabetic();
    let latin = |c: char| c.is_ascii_alphabetic();
    let digit_or_mark = |c: char| !c.is_alphabetic() || normalize_ident(&c.to_string()).is_empty();
    if let Some(c) = name
        .chars()
        .find(|c| !arabic(*c) && !latin(*c) && !digit_or_mark(*c))
    {
        return Err(format!("«{c}» ليس حرفاً عربياً ولا إنجليزياً"));
    }
    if name.chars().any(arabic) && name.chars().any(latin) {
        return Err("لا نخلط حروفاً عربية وإنجليزية في اسم واحد، فبعضها يتشابه".into());
    }
    if dad_lexer::keyword(&normalize_ident(name)).is_some() {
        return Err("كلمة من كلمات اللغة، فلا يمكن أن تُكتب بعد «استورد»".into());
    }
    Ok(())
}

/// ما تُقارن به الأسماء: أوسع من تطبيع المعرّفات، فـ «مكتبة» و«مكتبه» اسم واحد هنا.
pub fn name_key(name: &str) -> String {
    normalize_ident(name)
        .chars()
        .map(|c| match c {
            'ة' | 'ہ' | 'ھ' | 'ە' => 'ه',
            'ؤ' => 'و',
            'ئ' | 'ی' | 'ې' => 'ي',
            'ک' | 'ڪ' => 'ك',
            '٠'..='٩' => char::from(b'0' + (c as u32 - 0x0660) as u8),
            '۰'..='۹' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_alikes_share_a_key() {
        for (a, b) in [
            ("أدوات", "ادوات"),
            ("مكتبة", "مكتبه"),
            ("كتاب", "کتاب"),
            ("مُحَلِّل", "محلل"),
            ("محـــلل", "محلل"),
            ("نص٢", "نص2"),
            ("Json", "json"),
        ] {
            assert_eq!(name_key(a), name_key(b), "{a} {b}");
        }
        assert_ne!(name_key("عروض"), name_key("عرض"));
    }

    #[test]
    fn names() {
        for ok in ["تحليل_الشعر", "http2", "أدوات", "نص٢"] {
            assert_eq!(check_name(ok), Ok(()), "{ok}");
        }
        let long = "س".repeat(65);
        for bad in [
            "",
            "..",
            "أ/ب",
            "أ\\ب",
            "٢نص",
            "_س",
            "أ ب",
            "أ-ب",
            "إذا",
            "نصtext",
            "ا\u{202e}ب",
            "ا\u{200b}ب",
            "аdmin",
            "س.dad",
            "س\0",
            &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
