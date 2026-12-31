//! ما يقابل دوال `متحكم` و`رياضيات` والدوال الملحقة في dad_board.h.

use crate::ty::Ty;
use dad_lexer::normalize_ident;

/// ما يُقبل في معامل.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Take {
    Int,
    /// صحيح أو عشري، ويصل عشرياً.
    Number,
    Bool,
    Str,
    Switch,
    Stepper,
}

pub struct Param {
    pub name: &'static str,
    pub take: Take,
    /// بلغة C++.
    pub default: Option<&'static str>,
}

const fn p(name: &'static str, take: Take) -> Param {
    Param {
        name,
        take,
        default: None,
    }
}

pub struct Native {
    pub name: &'static str,
    pub params: &'static [Param],
    pub gives: Ty,
    /// `$0` ما قبل النقطة، أو أول معامل إن لم تكن نقطة. و`$L` رقم السطر.
    pub code: &'static str,
    /// ناتجه من معاملاته وحدها، فلا يهم متى يُحسب.
    pub pure: bool,
}

const fn n(
    name: &'static str,
    params: &'static [Param],
    gives: Ty,
    code: &'static str,
    pure: bool,
) -> Native {
    Native {
        name,
        params,
        gives,
        code,
        pure,
    }
}

pub fn find(all: &'static [Native], plain: &str) -> Option<&'static Native> {
    all.iter().find(|f| normalize_ident(f.name) == plain)
}

pub static BOARD: &[Native] = &[
    n(
        "حرّك_معا",
        &[
            p("الأول", Take::Stepper),
            p("خطوات_الأول", Take::Int),
            p("الثاني", Take::Stepper),
            p("خطوات_الثاني", Take::Int),
        ],
        Ty::Void,
        "dad::move_both($0, $1, $2, $3, $L)",
        false,
    ),
    n(
        "زر_طوارئ",
        &[p("المفتاح", Take::Switch)],
        Ty::Void,
        "dad::watch($0)",
        false,
    ),
    n(
        "انتظر_مللي",
        &[p("المدة", Take::Int)],
        Ty::Void,
        "dad::wait_ms($0, $L)",
        false,
    ),
    n("الزمن", &[], Ty::Int, "dad::now_ms()", false),
    n("هل_وصل_أمر", &[], Ty::Bool, "dad::has_command()", false),
    n("اقرأ_أمر", &[], Ty::Str, "dad::read_command($L)", false),
];

pub static MATHS: &[Native] = &[
    n(
        "جذر",
        &[p("س", Take::Number)],
        Ty::Float,
        "dad::root($0, $L)",
        true,
    ),
    n(
        "جيب",
        &[p("الزاوية", Take::Number)],
        Ty::Float,
        "sin($0)",
        true,
    ),
    n(
        "جتا",
        &[p("الزاوية", Take::Number)],
        Ty::Float,
        "cos($0)",
        true,
    ),
    n(
        "ظل",
        &[p("الزاوية", Take::Number)],
        Ty::Float,
        "tan($0)",
        true,
    ),
    n(
        "قرب",
        &[p("س", Take::Number)],
        Ty::Int,
        "dad::nearest($0, $L)",
        true,
    ),
    n(
        "سقف",
        &[p("س", Take::Number)],
        Ty::Int,
        "dad::to_int(ceil($0), $L)",
        true,
    ),
    n(
        "أرضية",
        &[p("س", Take::Number)],
        Ty::Int,
        "dad::to_int(floor($0), $L)",
        true,
    ),
];

static OUTPUT: &[Native] = &[
    n("شغّل", &[], Ty::Void, "$0.on()", false),
    n("أطفئ", &[], Ty::Void, "$0.off()", false),
    n("بدّل", &[], Ty::Void, "$0.toggle()", false),
    n(
        "شدة",
        &[p("النسبة", Take::Number)],
        Ty::Void,
        "$0.dim($1, $L)",
        false,
    ),
    n("هل_يعمل", &[], Ty::Bool, "$0.works()", false),
];

static SWITCH: &[Native] = &[n("هل_مضغوط", &[], Ty::Bool, "$0.pressed()", false)];

static SENSOR: &[Native] = &[
    n("اقرأ", &[], Ty::Int, "$0.read()", false),
    n("فولت", &[], Ty::Float, "$0.volts()", false),
];

static STEPPER: &[Native] = &[
    n(
        "اضبط_السرعة",
        &[p("السرعة", Take::Int), p("التسارع", Take::Int)],
        Ty::Void,
        "$0.set_speed($1, $2, $L)",
        false,
    ),
    n(
        "حرّك",
        &[p("الخطوات", Take::Int)],
        Ty::Void,
        "dad::move($0, $1, $L)",
        false,
    ),
    n(
        "حرّك_حتى",
        &[p("المفتاح", Take::Switch), p("الخطوات", Take::Int)],
        Ty::Bool,
        "dad::move_until($0, $1, $2, $L)",
        false,
    ),
    n(
        "اذهب_إلى",
        &[p("المكان", Take::Int)],
        Ty::Void,
        "dad::go_to($0, $1, $L)",
        false,
    ),
    n("المكان", &[], Ty::Int, "$0.place", false),
    n("صفّر", &[], Ty::Void, "$0.place = 0", false),
    n("فعّل", &[], Ty::Void, "$0.enable(true, $L)", false),
    n("عطّل", &[], Ty::Void, "$0.enable(false, $L)", false),
];

static TEXT: &[Native] = &[
    n("قصّ", &[], Ty::Str, "dad::trim($0)", true),
    n(
        "يبدأ_بـ",
        &[p("البداية", Take::Str)],
        Ty::Bool,
        "dad::starts_with($0, $1)",
        true,
    ),
    n(
        "ينتهي_بـ",
        &[p("النهاية", Take::Str)],
        Ty::Bool,
        "dad::ends_with($0, $1)",
        true,
    ),
    n("هل_عدد", &[], Ty::Bool, "dad::is_number($0)", true),
];

/// الدوال الملحقة بالنوع. وما يعتمد ناتجه على نوع عناصر القائمة في expr.rs.
pub fn methods(ty: &Ty) -> &'static [Native] {
    match ty {
        Ty::Output => OUTPUT,
        Ty::Switch => SWITCH,
        Ty::Sensor => SENSOR,
        Ty::Stepper => STEPPER,
        Ty::Str => TEXT,
        _ => &[],
    }
}

pub static NEW_OUTPUT: Native = n(
    "مخرج",
    &[p("الرجل", Take::Int)],
    Ty::Output,
    "$0.open($1, $L)",
    false,
);
pub static NEW_SWITCH: Native = n(
    "مفتاح",
    &[
        p("الرجل", Take::Int),
        Param {
            name: "مغلق_عادة",
            take: Take::Bool,
            default: Some("false"),
        },
    ],
    Ty::Switch,
    "$0.open($1, $2, $L)",
    false,
);
pub static NEW_SENSOR: Native = n(
    "حساس",
    &[p("الرجل", Take::Int)],
    Ty::Sensor,
    "$0.open($1, $L)",
    false,
);
pub static NEW_STEPPER: Native = n(
    "محرك_خطوة",
    &[
        p("رجل_الخطوة", Take::Int),
        p("رجل_الاتجاه", Take::Int),
        Param {
            name: "رجل_التفعيل",
            take: Take::Int,
            default: Some("-1LL"),
        },
    ],
    Ty::Stepper,
    "$0.open($1, $2, $3, $L)",
    false,
);

const PINS: [i64; 20] = [
    0, 2, 4, 5, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 25, 26, 27, 32, 33,
];
const SENSOR_PINS: [i64; 16] = [0, 2, 4, 12, 13, 14, 15, 25, 26, 27, 32, 33, 34, 35, 36, 39];

/// الأرجل التي تصلح لهذه القطعة. هي نفسها في متحكم.dad وdad_board.h.
pub fn pins(ty: &Ty) -> &'static [i64] {
    match ty {
        Ty::Sensor => &SENSOR_PINS,
        _ => &PINS,
    }
}
