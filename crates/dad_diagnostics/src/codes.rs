use std::fmt;

/// رمز خطأ فريد مثل ض٠١٠٢. نخزن الرقم، ونعرضه دائماً بحرف الضاد والأرقام المشرقية.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ErrorCode(pub u16);

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // رموز المدقق مخزنة من ٩٠٠١، وتُعرض ق٠٠١.
        if self.0 > 9000 {
            write!(
                f,
                "ق{}",
                dad_span::to_eastern(&format!("{:03}", self.0 - 9000))
            )
        } else {
            write!(f, "ض{}", dad_span::to_eastern(&format!("{:04}", self.0)))
        }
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
    BEYOND_CORE = 215, "0215.md";
    EMPTY_INTERP = 216, "0216.md";
    NO_INITIAL_VALUE = 217, "0217.md";
    TRY_ALONE = 218, "0218.md";
    EXTRA_BRACKET = 219, "0219.md";
    RAISE_ALONE = 220, "0220.md";
    MISSING_SELF = 221, "0221.md";
    BAD_OPERATOR = 222, "0222.md";
    CATCH_ALL = 223, "0223.md";
    IMPORT_ALL = 224, "0224.md";
    BAD_CASE = 225, "0225.md";
    // الأسماء
    UNDEFINED = 301, "0301.md";
    REDEFINED = 302, "0302.md";
    CONST_ASSIGN = 303, "0303.md";
    USED_EARLY = 304, "0304.md";
    OUTER_ASSIGN = 305, "0305.md";
    BAD_SCOPE_DECL = 306, "0306.md";
    SUPER_OUTSIDE = 307, "0307.md";
    YIELD_OUTSIDE = 308, "0308.md";
    AWAIT_OUTSIDE = 309, "0309.md";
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
    TOO_DEEP = 411, "0411.md";
    INPUT_ENDED = 412, "0412.md";
    BAD_INDEX = 413, "0413.md";
    MISSING_KEY = 414, "0414.md";
    BAD_KEY = 415, "0415.md";
    UNPACK_COUNT = 416, "0416.md";
    NO_ATTRIBUTE = 417, "0417.md";
    CHANGED_IN_LOOP = 418, "0418.md";
    ASSERT_FAILED = 419, "0419.md";
    BAD_RAISE = 420, "0420.md";
    USER_ERROR = 421, "0421.md";
    BAD_PARENT = 422, "0422.md";
    INTERRUPTED = 423, "0423.md";
    STOP_ITERATION = 424, "0424.md";
    NOT_MANAGED = 425, "0425.md";
    GENERATOR_STATE = 426, "0426.md";
    WRITTEN_TYPE = 427, "0427.md";
    NEW_FIELD = 428, "0428.md";
    NO_CASE = 429, "0429.md";
    // الملفات
    FILE_READ = 501, "0501.md";
    FILE_ENCODING = 502, "0502.md";
    FILE_ACTION = 503, "0503.md";
    NETWORK = 504, "0504.md";
    BAD_FORMAT = 505, "0505.md";
    NOT_IN_BROWSER = 506, "0506.md";
    // الجسر إلى بايثون
    PYTHON = 507, "0507.md";
    NO_PYTHON = 508, "0508.md";
    SANDBOX = 509, "0509.md";
    STEP_LIMIT = 510, "0510.md";
    DATABASE = 511, "0511.md";
    TEMPLATE = 512, "0512.md";
    // الوحدات
    MODULE_NOT_FOUND = 601, "0601.md";
    AMBIGUOUS_MODULE = 602, "0602.md";
    CIRCULAR_IMPORT = 603, "0603.md";
    NAME_NOT_EXPORTED = 604, "0604.md";
    RELATIVE_OUTSIDE = 605, "0605.md";
    SHADOWS_STD = 606, "0606.md";
    // المشروع والحزم
    MANIFEST_SYNTAX = 801, "0801.md";
    MANIFEST_VALUE = 802, "0802.md";
    VERSION_CONFLICT = 803, "0803.md";
    PACKAGE_NOT_FOUND = 804, "0804.md";
    FETCH_FAILED = 805, "0805.md";
    PACKAGE_REFUSED = 806, "0806.md";
    HASH_MISMATCH = 807, "0807.md";
    NOT_INSTALLED = 808, "0808.md";
    PROJECT_STATE = 809, "0809.md";
    // dad board
    BOARD_UNSUPPORTED = 901, "0901.md";
    BOARD_TYPE = 902, "0902.md";
    BOARD_PIN = 903, "0903.md";
    BOARD_ORDER = 904, "0904.md";
    // مدقق الأنواع
    WRONG_TYPE = 701, "0701.md";
    UNKNOWN_TYPE = 702, "0702.md";
    BAD_OPERANDS = 703, "0703.md";
    BAD_CALL = 704, "0704.md";
    NO_MEMBER = 705, "0705.md";
    // المدقق
    UNUSED_VARIABLE = 9001, "9001.md";
    UNUSED_IMPORT = 9002, "9002.md";
    COMPARE_NULL = 9003, "9003.md";
    CONSTANT_CONDITION = 9004, "9004.md";
    UNREACHABLE = 9005, "9005.md";
    SHADOWS_BUILTIN = 9006, "9006.md";
    STUCK_WAW = 9007, "9007.md";
    BROAD_CATCH = 9008, "9008.md";
    NAMING = 9009, "9009.md";
    MISSING_SUPER = 9010, "9010.md";
    PRIVATE_ACCESS = 9011, "9011.md";
    SHADOWS_OUTER = 9012, "9012.md";
    NOT_AWAITED = 9013, "9013.md";
    BLOCKING_CALL = 9014, "9014.md";
    UNUSED_RESULT = 9015, "9015.md";
    VALUE_IN_SQL = 9016, "9016.md";
    FRACTION_EQUALITY = 9017, "9017.md";
    SILENT_CATCH = 9018, "9018.md";
}

/// يفهم «ض٠٣٠١» و«ض0301» و«0301» و«301».
pub fn find_code(text: &str) -> Option<ErrorCode> {
    let text = text.trim();
    let lint = text.starts_with('ق');
    let digits: String = text
        .trim_start_matches(['ض', 'ق'])
        .chars()
        .map(|c| match c {
            '٠'..='٩' => char::from_digit(c as u32 - 0x0660, 10).unwrap_or(c),
            _ => c,
        })
        .collect();
    let number: u16 = digits.parse().ok()?;
    let code = ErrorCode(if lint {
        number.checked_add(9000)?
    } else {
        number
    });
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
