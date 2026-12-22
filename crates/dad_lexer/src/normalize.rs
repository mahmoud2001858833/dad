use unicode_normalization::UnicodeNormalization;

/// يوحّد شكل الاسم قبل المقارنة، بالترتيب المحدد في SPEC:
/// NFC، ثم حذف التشكيل، ثم حذف التطويل، ثم توحيد الألف، ثم توحيد الياء.
/// التاء المربوطة لا تُوحَّد مع الهاء.
///
/// للمقارنة فقط: رسائل الأخطاء تعرض الاسم كما كتبه المستخدم.
pub fn normalize_ident(s: &str) -> String {
    marks_removed(s)
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ى' => 'ي',
            c => c,
        })
        .collect()
}

fn marks_removed(s: &str) -> impl Iterator<Item = char> + '_ {
    s.nfc().filter(|c| {
        !is_diacritic(*c) && *c != '\u{0640}' && !is_zero_width(*c) && !is_direction_control(*c)
    })
}

/// الاسم بلا زخرفة: يحذف التشكيل والتطويل، ويبقي الهمزات كما كُتبت.
pub fn strip_marks(s: &str) -> String {
    marks_removed(s).collect()
}

/// يحذف التشكيل وحده، ويبقي كل شيء آخر.
pub fn strip_diacritics(s: &str) -> String {
    s.chars().filter(|c| !is_diacritic(*c)).collect()
}

pub(crate) fn is_diacritic(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}')
}

/// محارف تغيّر اتجاه العرض دون أن تُرى.
pub(crate) fn is_direction_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// محارف لا عرض لها: ZWSP وZWNJ وZWJ وWJ وBOM في غير أول الملف.
pub(crate) fn is_zero_width(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::normalize_ident as n;

    #[test]
    fn hamza_and_alef_forms() {
        for s in ["أطبع", "اطبع", "إطبع", "آطبع", "ٱطبع"] {
            assert_eq!(n(s), "اطبع", "{s}");
        }
    }

    #[test]
    fn diacritics_and_tatweel() {
        assert_eq!(n("مُتَغَيِّر"), "متغير");
        assert_eq!(n("اطبـــع"), "اطبع");
        assert_eq!(n("اِطْبَعْ"), "اطبع");
        assert_eq!(n("أخيراً"), "اخيرا");
        assert_eq!(n("هٰذا"), "هذا");
    }

    #[test]
    fn yeh_unified_but_teh_marbuta_kept() {
        assert_eq!(n("انتهى"), n("انتهي"));
        assert_ne!(n("مدرسة"), n("مدرسه"));
    }

    #[test]
    fn decomposed_hamza_composes_first() {
        // ألف ثم همزة مركبة فوقها، كما تكتبها بعض الأنظمة.
        assert_eq!(n("ا\u{0654}رجع"), "ارجع");
        assert_eq!(n("ي\u{0654}س"), "ئس");
    }

    #[test]
    fn hamza_on_waw_and_yeh_kept() {
        assert_eq!(n("مؤمن"), "مؤمن");
        assert_eq!(n("قائمة"), "قائمة");
    }

    #[test]
    fn latin_untouched() {
        assert_eq!(n("total_1"), "total_1");
    }
}
