use std::fmt;

/// رمز خطأ فريد مثل ض٠١٠٢. نخزن الرقم، ونعرضه دائماً بحرف الضاد والأرقام المشرقية.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ErrorCode(pub u16);

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ض{}", dad_span::to_eastern(&format!("{:04}", self.0)))
    }
}

/// يعرّف الثوابت، والقائمة الكاملة، وملف الشرح لكل رمز. رمز بلا شرح لا يُترجَم أصلاً.
macro_rules! codes {
    ($($name:ident = $num:literal, $file:literal;)*) => {
        impl ErrorCode { $(pub const $name: ErrorCode = ErrorCode($num);)* }
        pub const ALL_CODES: &[ErrorCode] = &[$(ErrorCode::$name),*];
        /// الشرح الموسّع الذي يعرضه `dad explain`.
        pub fn explain(code: ErrorCode) -> Option<&'static str> {
            match code.0 {
                $($num => Some(include_str!(concat!("../../../docs/errors/", $file))),)*
                _ => None,
            }
        }
    };
}

codes! {
    // المحلل اللفظي
    UNKNOWN_CHAR = 101, "0101.md";
    UNCLOSED_STRING = 102, "0102.md";
    HIDDEN_DIRECTION = 103, "0103.md";
    MIXED_DIGITS = 104, "0104.md";
    BAD_NUMBER = 105, "0105.md";
    NAME_STARTS_WITH_DIGIT = 106, "0106.md";
    BAD_ESCAPE = 107, "0107.md";
    LONE_BRACE = 108, "0108.md";
    BAD_QUOTE = 109, "0109.md";
    SEMICOLON = 110, "0110.md";
    UNCLOSED_INTERP = 111, "0111.md";
    ZERO_WIDTH = 112, "0112.md";
    DIRECTION_IN_TEXT = 113, "0113.md";
    MIXED_SCRIPT = 114, "0114.md";
    UNCLOSED_COMMENT = 115, "0115.md";
    EMPTY_NAME = 116, "0116.md";
    // المحلل النحوي
    UNEXPECTED = 201, "0201.md";
    EXPECTED_VALUE = 202, "0202.md";
    KEYWORD_AS_NAME = 203, "0203.md";
    ASSIGN_IN_CONDITION = 204, "0204.md";
    UNCLOSED_BLOCK = 205, "0205.md";
    MISPLACED_BRANCH = 206, "0206.md";
    EXTRA_END = 207, "0207.md";
    BAD_TARGET = 208, "0208.md";
    UNCLOSED_BRACKET = 209, "0209.md";
    EXTRA_AFTER_STMT = 210, "0210.md";
    RETURN_OUTSIDE = 211, "0211.md";
    LOOP_CONTROL_OUTSIDE = 212, "0212.md";
    TOO_NESTED = 213, "0213.md";
    BAD_PARAMS = 214, "0214.md";
    SYNTAX_NOT_YET = 215, "0215.md";
    EMPTY_INTERP = 216, "0216.md";
    NO_INITIAL_VALUE = 217, "0217.md";
    TRY_ALONE = 218, "0218.md";
    EXTRA_BRACKET = 219, "0219.md";
    // الأسماء
    UNDEFINED = 301, "0301.md";
    REDEFINED = 302, "0302.md";
    CONST_ASSIGN = 303, "0303.md";
    // التشغيل
    TYPE_MISMATCH = 401, "0401.md";
    DIV_ZERO = 402, "0402.md";
    CONDITION_NOT_BOOL = 403, "0403.md";
    BAD_ARGUMENT = 404, "0404.md";
    BAD_ARITY = 405, "0405.md";
    BAD_CONVERSION = 406, "0406.md";
    NOT_CALLABLE = 407, "0407.md";
    NOT_ITERABLE = 408, "0408.md";
    NUMBER_RANGE = 409, "0409.md";
    NOT_YET = 410, "0410.md";
    TOO_DEEP = 411, "0411.md";
    INPUT_ENDED = 412, "0412.md";
    // الملفات
    FILE_READ = 501, "0501.md";
    FILE_ENCODING = 502, "0502.md";
}

/// يفهم «ض٠٣٠١» و«ض0301» و«0301» و«301».
pub fn find_code(text: &str) -> Option<ErrorCode> {
    let digits: String = text
        .trim()
        .trim_start_matches('ض')
        .chars()
        .map(|c| match c {
            '٠'..='٩' => char::from_digit(c as u32 - 0x0660, 10).unwrap_or(c),
            _ => c,
        })
        .collect();
    let code = ErrorCode(digits.parse().ok()?);
    ALL_CODES.contains(&code).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_lookup() {
        assert_eq!(ErrorCode::UNDEFINED.to_string(), "ض٠٣٠١");
        for s in ["ض٠٣٠١", "ض0301", "0301", "301"] {
            assert_eq!(find_code(s), Some(ErrorCode::UNDEFINED), "{s}");
        }
        assert_eq!(find_code("ض٩٩٩٩"), None);
        assert_eq!(find_code("كلام"), None);
    }

    #[test]
    fn every_code_is_unique_explained_and_indexed() {
        let index = include_str!("../../../docs/ERRORS.md");
        for (i, c) in ALL_CODES.iter().enumerate() {
            assert!(!ALL_CODES[..i].contains(c), "{c} مكرر");
            let text = explain(*c).unwrap_or("");
            assert!(
                text.starts_with(&format!("# {c}")),
                "شرح {c} يجب أن يبدأ برمزه"
            );
            assert!(index.contains(&c.to_string()), "{c} غير موجود في ERRORS.md");
        }
    }
}
