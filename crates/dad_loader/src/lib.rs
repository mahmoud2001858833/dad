//! محمّل الوحدات: يجد ملف كل وحدة مستوردة، ويحلله، ويربط الأسماء، قبل أن يُنفَّذ أي سطر.
//!
//! لذلك تظهر أخطاء كل الملفات معاً: الوحدة المفقودة، والاسم غير الموجود فيها، والاستيراد الدائري.

mod find;

pub use find::{file_in, modules_in, project_root, real};

use dad_ast::*;
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_lexer::{normalize_ident, tokenize, Token};
use dad_project::{Answer, Env};
use dad_resolver::{resolve, top_level_names, Context, Facts, ModuleScope};
use dad_span::{FileId, Interner, SourceMap, Span, Symbol};
use find::Found;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const STD_DIR: &str = "<المكتبة القياسية>";

/// اسم وحدة قياسية كما يُستورد: «طابعات/بامبو_A1_mini» هو طابعات.بامبو_A1_mini، وملف الحزمة هو الحزمة نفسها.
pub fn std_name(file: &str) -> String {
    let name = file.strip_suffix(PACKAGE).unwrap_or(file);
    name.replace('/', ".")
}

const PACKAGE: &str = "/__وحدة__";

/// رقم وحدة قياسية باسمها المطبّع. `inside` مجلد حزمة قياسية، أو لا شيء لما يُستورد وحده.
fn standard(wanted: &str, inside: Option<&Path>) -> Option<usize> {
    let package = match inside {
        Some(dir) => Some(dir.strip_prefix(STD_DIR).ok()?.to_str()?),
        None => None,
    };
    STD.iter().position(|(file, _)| {
        let name = file.strip_suffix(PACKAGE).unwrap_or(file);
        let name = match package {
            Some(p) => name.strip_prefix(p).and_then(|n| n.strip_prefix('/')),
            None => Some(name),
        };
        name.is_some_and(|n| !n.contains('/') && normalize_ident(n) == wanted)
    })
}

/// أسماء ما في حزمة قياسية.
fn std_inside(package: &str) -> Vec<String> {
    let package = normalize_ident(package);
    let inner = |(file, _): &(&str, &str)| {
        let (p, name) = file.split_once('/')?;
        let shown = normalize_ident(p) == package && !file.ends_with(PACKAGE);
        (shown && !name.starts_with('_')).then(|| name.to_owned())
    };
    STD.iter().filter_map(inner).collect()
}

/// وحدة داخل حزمة: من القرص، أو من المكتبة القياسية إن كانت الحزمة منها.
fn within(dir: &Path, wanted: &str) -> Found {
    match dir.starts_with(STD_DIR) {
        true => standard(wanted, Some(dir)).map_or(Found::Nothing, Found::Std),
        false => find::in_dir(dir, wanted),
    }
}

/// هل هذا الملف من المكتبة القياسية؟
pub fn is_std(name: &str) -> bool {
    name.starts_with(STD_DIR)
}

/// المكتبة القياسية المكتوبة بضاد، مضمّنة داخل البرنامج نفسه.
pub const STD: &[(&str, &str)] = &[
    ("بايثون", include_str!("../../../std/بايثون.dad")),
    ("رياضيات", include_str!("../../../std/رياضيات.dad")),
    ("اختبار", include_str!("../../../std/اختبار.dad")),
    ("إعادة", include_str!("../../../std/إعادة.dad")),
    ("ملفات", include_str!("../../../std/ملفات.dad")),
    ("مسار", include_str!("../../../std/مسار.dad")),
    ("عشوائي", include_str!("../../../std/عشوائي.dad")),
    ("وقت", include_str!("../../../std/وقت.dad")),
    ("json", include_str!("../../../std/json.dad")),
    ("بتات", include_str!("../../../std/بتات.dad")),
    ("تاريخ", include_str!("../../../std/تاريخ.dad")),
    ("نصوص", include_str!("../../../std/نصوص.dad")),
    ("تعابير", include_str!("../../../std/تعابير.dad")),
    ("csv", include_str!("../../../std/csv.dad")),
    ("إحصاء", include_str!("../../../std/إحصاء.dad")),
    ("ألوان", include_str!("../../../std/ألوان.dad")),
    ("تحقق", include_str!("../../../std/تحقق.dad")),
    ("جداول", include_str!("../../../std/جداول.dad")),
    ("حالات", include_str!("../../../std/حالات.dad")),
    ("خوارزميات", include_str!("../../../std/خوارزميات.dad")),
    ("رسوم", include_str!("../../../std/رسوم.dad")),
    ("طرفية", include_str!("../../../std/طرفية.dad")),
    ("كسور", include_str!("../../../std/كسور.dad")),
    ("مالية", include_str!("../../../std/مالية.dad")),
    ("مخطط", include_str!("../../../std/مخطط.dad")),
    ("مصفوفات", include_str!("../../../std/مصفوفات.dad")),
    ("معرف", include_str!("../../../std/معرف.dad")),
    ("وحدات", include_str!("../../../std/وحدات.dad")),
    ("هندسة", include_str!("../../../std/هندسة.dad")),
    ("عربية", include_str!("../../../std/عربية.dad")),
    ("مجموعات", include_str!("../../../std/مجموعات.dad")),
    ("مكررات", include_str!("../../../std/مكررات.dad")),
    ("http", include_str!("../../../std/http.dad")),
    ("شبكة", include_str!("../../../std/شبكة.dad")),
    ("تسلسلي", include_str!("../../../std/تسلسلي.dad")),
    ("متحكم", include_str!("../../../std/متحكم.dad")),
    ("كاميرا", include_str!("../../../std/كاميرا.dad")),
    ("تجزئة", include_str!("../../../std/تجزئة.dad")),
    (
        "قاعدة_بيانات",
        include_str!("../../../std/قاعدة_بيانات.dad"),
    ),
    ("قوالب", include_str!("../../../std/قوالب.dad")),
    ("أمان", include_str!("../../../std/أمان.dad")),
    ("ضغط", include_str!("../../../std/ضغط.dad")),
    ("سجل", include_str!("../../../std/سجل.dad")),
    ("أدوات_دوال", include_str!("../../../std/أدوات_دوال.dad")),
    ("_أحداث", include_str!("../../../std/_أحداث.dad")),
    ("متزامن", include_str!("../../../std/متزامن.dad")),
    ("توازي", include_str!("../../../std/توازي.dad")),
    (
        "تحليل_معاملات",
        include_str!("../../../std/تحليل_معاملات.dad"),
    ),
    ("svg", include_str!("../../../std/svg.dad")),
    ("toml", include_str!("../../../std/toml.dad")),
    ("أعداد", include_str!("../../../std/أعداد.dad")),
    ("ألعاب", include_str!("../../../std/ألعاب.dad")),
    ("بنى", include_str!("../../../std/بنى.dad")),
    ("تحليل_عددي", include_str!("../../../std/تحليل_عددي.dad")),
    ("ترميز", include_str!("../../../std/ترميز.dad")),
    ("تشابه", include_str!("../../../std/تشابه.dad")),
    ("تعمية", include_str!("../../../std/تعمية.dad")),
    ("ذكاء", include_str!("../../../std/ذكاء.dad")),
    ("ذكاء_محلي", include_str!("../../../std/ذكاء_محلي.dad")),
    ("ذكي", include_str!("../../../std/ذكي.dad")),
    ("موترات", include_str!("../../../std/موترات.dad")),
    ("شبكات_عصبية", include_str!("../../../std/شبكات_عصبية.dad")),
    ("نماذج_لغة", include_str!("../../../std/نماذج_لغة.dad")),
    ("تعلم_آلي", include_str!("../../../std/تعلم_آلي.dad")),
    ("لغة_طبيعية", include_str!("../../../std/لغة_طبيعية.dad")),
    ("بحث_دلالي", include_str!("../../../std/بحث_دلالي.dad")),
    ("توزيعات", include_str!("../../../std/توزيعات.dad")),
    ("فرضيات", include_str!("../../../std/فرضيات.dad")),
    ("فيزياء", include_str!("../../../std/فيزياء.dad")),
    ("كثيرات_حدود", include_str!("../../../std/كثيرات_حدود.dad")),
    ("محاكاة", include_str!("../../../std/محاكاة.dad")),
    ("مخططات", include_str!("../../../std/مخططات.dad")),
    ("مركبة", include_str!("../../../std/مركبة.dad")),
    ("تحسين", include_str!("../../../std/تحسين.dad")),
    ("إشارات", include_str!("../../../std/إشارات.dad")),
    ("سلاسل_زمنية", include_str!("../../../std/سلاسل_زمنية.dad")),
    ("تعلم_معزز", include_str!("../../../std/تعلم_معزز.dad")),
    ("منطق", include_str!("../../../std/منطق.dad")),
    ("كيمياء", include_str!("../../../std/كيمياء.dad")),
    ("فلك", include_str!("../../../std/فلك.dad")),
    ("جغرافيا", include_str!("../../../std/جغرافيا.dad")),
    ("xml", include_str!("../../../std/xml.dad")),
    ("صور", include_str!("../../../std/صور.dad")),
    ("ini", include_str!("../../../std/ini.dad")),
    ("صوت", include_str!("../../../std/صوت.dad")),
    ("فضاء", include_str!("../../../std/فضاء.dad")),
    ("مشهد", include_str!("../../../std/مشهد.dad")),
    ("رسم_مسطح", include_str!("../../../std/رسم_مسطح.dad")),
    ("مجسمات", include_str!("../../../std/مجسمات.dad")),
    ("منحنيات", include_str!("../../../std/منحنيات.dad")),
    ("بثق", include_str!("../../../std/بثق.dad")),
    (
        "متعددات_وجوه",
        include_str!("../../../std/متعددات_وجوه.dad"),
    ),
    ("سماحات", include_str!("../../../std/سماحات.dad")),
    ("نقش", include_str!("../../../std/نقش.dad")),
    ("فحص_الطباعة", include_str!("../../../std/فحص_الطباعة.dad")),
    ("صينية", include_str!("../../../std/صينية.dad")),
    ("تروس", include_str!("../../../std/تروس.dad")),
    ("لوالب", include_str!("../../../std/لوالب.dad")),
    ("نوابض", include_str!("../../../std/نوابض.dad")),
    ("محامل", include_str!("../../../std/محامل.dad")),
    ("مفاصل", include_str!("../../../std/مفاصل.dad")),
    ("مشابك", include_str!("../../../std/مشابك.dad")),
    ("سلاسل", include_str!("../../../std/سلاسل.dad")),
    ("علب", include_str!("../../../std/علب.dad")),
    ("منظمات", include_str!("../../../std/منظمات.dad")),
    ("حوامل", include_str!("../../../std/حوامل.dad")),
    (
        "تعليم_رياضيات",
        include_str!("../../../std/تعليم_رياضيات.dad"),
    ),
    ("تعليم_علوم", include_str!("../../../std/تعليم_علوم.dad")),
    ("معالم_الأردن", include_str!("../../../std/معالم_الأردن.dad")),
    ("تصاميم", include_str!("../../../std/تصاميم.dad")),
    ("مصمم_ذكي", include_str!("../../../std/مصمم_ذكي.dad")),
    (
        "خامات_الطباعة",
        include_str!("../../../std/خامات_الطباعة.dad"),
    ),
    (
        "طابعات/__وحدة__",
        include_str!("../../../std/طابعات/__وحدة__.dad"),
    ),
    (
        "طابعات/الفهرس",
        include_str!("../../../std/طابعات/الفهرس.dad"),
    ),
    (
        "طابعات/أنكر_M5",
        include_str!("../../../std/طابعات/أنكر_M5.dad"),
    ),
    (
        "طابعات/أنكر_M5C",
        include_str!("../../../std/طابعات/أنكر_M5C.dad"),
    ),
    (
        "طابعات/أني_كيوبك_4Max_Pro",
        include_str!("../../../std/طابعات/أني_كيوبك_4Max_Pro.dad"),
    ),
    (
        "طابعات/أني_كيوبك_4Max_Pro_2",
        include_str!("../../../std/طابعات/أني_كيوبك_4Max_Pro_2.dad"),
    ),
    (
        "طابعات/أني_كيوبك_Chiron",
        include_str!("../../../std/طابعات/أني_كيوبك_Chiron.dad"),
    ),
    (
        "طابعات/أني_كيوبك_Kobra_2",
        include_str!("../../../std/طابعات/أني_كيوبك_Kobra_2.dad"),
    ),
    (
        "طابعات/أني_كيوبك_Kobra_Max",
        include_str!("../../../std/طابعات/أني_كيوبك_Kobra_Max.dad"),
    ),
    (
        "طابعات/أني_كيوبك_Kobra_Plus",
        include_str!("../../../std/طابعات/أني_كيوبك_Kobra_Plus.dad"),
    ),
    (
        "طابعات/أني_كيوبك_Vyper",
        include_str!("../../../std/طابعات/أني_كيوبك_Vyper.dad"),
    ),
    (
        "طابعات/أني_كيوبك_i3_Mega_S",
        include_str!("../../../std/طابعات/أني_كيوبك_i3_Mega_S.dad"),
    ),
    (
        "طابعات/إليغو_Neptune",
        include_str!("../../../std/طابعات/إليغو_Neptune.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_2",
        include_str!("../../../std/طابعات/إليغو_Neptune_2.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_2D",
        include_str!("../../../std/طابعات/إليغو_Neptune_2D.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_2S",
        include_str!("../../../std/طابعات/إليغو_Neptune_2S.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_3",
        include_str!("../../../std/طابعات/إليغو_Neptune_3.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_3_Max",
        include_str!("../../../std/طابعات/إليغو_Neptune_3_Max.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_3_Plus",
        include_str!("../../../std/طابعات/إليغو_Neptune_3_Plus.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_3_Pro",
        include_str!("../../../std/طابعات/إليغو_Neptune_3_Pro.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_4",
        include_str!("../../../std/طابعات/إليغو_Neptune_4.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_4_Max",
        include_str!("../../../std/طابعات/إليغو_Neptune_4_Max.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_4_Plus",
        include_str!("../../../std/طابعات/إليغو_Neptune_4_Plus.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_4_Pro",
        include_str!("../../../std/طابعات/إليغو_Neptune_4_Pro.dad"),
    ),
    (
        "طابعات/إليغو_Neptune_X",
        include_str!("../../../std/طابعات/إليغو_Neptune_X.dad"),
    ),
    (
        "طابعات/بامبو_A1",
        include_str!("../../../std/طابعات/بامبو_A1.dad"),
    ),
    (
        "طابعات/بامبو_A1_mini",
        include_str!("../../../std/طابعات/بامبو_A1_mini.dad"),
    ),
    (
        "طابعات/بامبو_A2L",
        include_str!("../../../std/طابعات/بامبو_A2L.dad"),
    ),
    (
        "طابعات/بامبو_H2C",
        include_str!("../../../std/طابعات/بامبو_H2C.dad"),
    ),
    (
        "طابعات/بامبو_H2D",
        include_str!("../../../std/طابعات/بامبو_H2D.dad"),
    ),
    (
        "طابعات/بامبو_H2D_Pro",
        include_str!("../../../std/طابعات/بامبو_H2D_Pro.dad"),
    ),
    (
        "طابعات/بامبو_H2S",
        include_str!("../../../std/طابعات/بامبو_H2S.dad"),
    ),
    (
        "طابعات/بامبو_P1P",
        include_str!("../../../std/طابعات/بامبو_P1P.dad"),
    ),
    (
        "طابعات/بامبو_P1S",
        include_str!("../../../std/طابعات/بامبو_P1S.dad"),
    ),
    (
        "طابعات/بامبو_P2S",
        include_str!("../../../std/طابعات/بامبو_P2S.dad"),
    ),
    (
        "طابعات/بامبو_X1",
        include_str!("../../../std/طابعات/بامبو_X1.dad"),
    ),
    (
        "طابعات/بامبو_X1E",
        include_str!("../../../std/طابعات/بامبو_X1E.dad"),
    ),
    (
        "طابعات/بامبو_X1_Carbon",
        include_str!("../../../std/طابعات/بامبو_X1_Carbon.dad"),
    ),
    (
        "طابعات/بامبو_X2D",
        include_str!("../../../std/طابعات/بامبو_X2D.dad"),
    ),
    (
        "طابعات/بروسا_MINI",
        include_str!("../../../std/طابعات/بروسا_MINI.dad"),
    ),
    (
        "طابعات/بروسا_MK3S",
        include_str!("../../../std/طابعات/بروسا_MK3S.dad"),
    ),
    (
        "طابعات/ترونكسي_X5SA_400",
        include_str!("../../../std/طابعات/ترونكسي_X5SA_400.dad"),
    ),
    (
        "طابعات/جيتك_A10_M",
        include_str!("../../../std/طابعات/جيتك_A10_M.dad"),
    ),
    (
        "طابعات/جيتك_A10_Pro",
        include_str!("../../../std/طابعات/جيتك_A10_Pro.dad"),
    ),
    (
        "طابعات/جيتك_A10_T",
        include_str!("../../../std/طابعات/جيتك_A10_T.dad"),
    ),
    (
        "طابعات/جيتك_A20",
        include_str!("../../../std/طابعات/جيتك_A20.dad"),
    ),
    (
        "طابعات/جيتك_A20_M",
        include_str!("../../../std/طابعات/جيتك_A20_M.dad"),
    ),
    (
        "طابعات/جيتك_A20_T",
        include_str!("../../../std/طابعات/جيتك_A20_T.dad"),
    ),
    (
        "طابعات/جيتك_A30_M",
        include_str!("../../../std/طابعات/جيتك_A30_M.dad"),
    ),
    (
        "طابعات/جيتك_A30_Pro",
        include_str!("../../../std/طابعات/جيتك_A30_Pro.dad"),
    ),
    (
        "طابعات/جيتك_A30_T",
        include_str!("../../../std/طابعات/جيتك_A30_T.dad"),
    ),
    (
        "طابعات/جيتك_M1",
        include_str!("../../../std/طابعات/جيتك_M1.dad"),
    ),
    (
        "طابعات/جيتك_Mizar",
        include_str!("../../../std/طابعات/جيتك_Mizar.dad"),
    ),
    (
        "طابعات/جيتك_Mizar_M",
        include_str!("../../../std/طابعات/جيتك_Mizar_M.dad"),
    ),
    (
        "طابعات/جيتك_Mizar_Max",
        include_str!("../../../std/طابعات/جيتك_Mizar_Max.dad"),
    ),
    (
        "طابعات/جيتك_Mizar_Pro",
        include_str!("../../../std/طابعات/جيتك_Mizar_Pro.dad"),
    ),
    (
        "طابعات/جيتك_Mizar_S",
        include_str!("../../../std/طابعات/جيتك_Mizar_S.dad"),
    ),
    (
        "طابعات/جيتك_Thunder",
        include_str!("../../../std/طابعات/جيتك_Thunder.dad"),
    ),
    (
        "طابعات/فورون_0_1",
        include_str!("../../../std/طابعات/فورون_0_1.dad"),
    ),
    (
        "طابعات/فورون_2_4_250",
        include_str!("../../../std/طابعات/فورون_2_4_250.dad"),
    ),
    (
        "طابعات/فورون_2_4_300",
        include_str!("../../../std/طابعات/فورون_2_4_300.dad"),
    ),
    (
        "طابعات/فورون_2_4_350",
        include_str!("../../../std/طابعات/فورون_2_4_350.dad"),
    ),
    (
        "طابعات/فورون_Trident_250",
        include_str!("../../../std/طابعات/فورون_Trident_250.dad"),
    ),
    (
        "طابعات/فورون_Trident_300",
        include_str!("../../../std/طابعات/فورون_Trident_300.dad"),
    ),
    (
        "طابعات/فورون_Trident_350",
        include_str!("../../../std/طابعات/فورون_Trident_350.dad"),
    ),
    (
        "طابعات/فوكسلاب_Aquila_X2",
        include_str!("../../../std/طابعات/فوكسلاب_Aquila_X2.dad"),
    ),
    (
        "طابعات/فيفيدينو_Troodon_2_0_Klipper",
        include_str!("../../../std/طابعات/فيفيدينو_Troodon_2_0_Klipper.dad"),
    ),
    (
        "طابعات/فيفيدينو_Troodon_2_0_RRF",
        include_str!("../../../std/طابعات/فيفيدينو_Troodon_2_0_RRF.dad"),
    ),
    (
        "طابعات/كريلتي_CR_10_Max",
        include_str!("../../../std/طابعات/كريلتي_CR_10_Max.dad"),
    ),
    (
        "طابعات/كريلتي_CR_10_V2",
        include_str!("../../../std/طابعات/كريلتي_CR_10_V2.dad"),
    ),
    (
        "طابعات/كريلتي_CR_6_Max",
        include_str!("../../../std/طابعات/كريلتي_CR_6_Max.dad"),
    ),
    (
        "طابعات/كريلتي_CR_6_SE",
        include_str!("../../../std/طابعات/كريلتي_CR_6_SE.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_S1",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_S1.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_S1_Pro",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_S1_Pro.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_V2",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_V2.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_V3",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_V3.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_V3_KE",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_V3_KE.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_3_V3_Plus",
        include_str!("../../../std/طابعات/كريلتي_Ender_3_V3_Plus.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_5",
        include_str!("../../../std/طابعات/كريلتي_Ender_5.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_5S",
        include_str!("../../../std/طابعات/كريلتي_Ender_5S.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_5_Plus",
        include_str!("../../../std/طابعات/كريلتي_Ender_5_Plus.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_5_S1",
        include_str!("../../../std/طابعات/كريلتي_Ender_5_S1.dad"),
    ),
    (
        "طابعات/كريلتي_Ender_6",
        include_str!("../../../std/طابعات/كريلتي_Ender_6.dad"),
    ),
    (
        "طابعات/كريلتي_K1",
        include_str!("../../../std/طابعات/كريلتي_K1.dad"),
    ),
    (
        "طابعات/كريلتي_K1C",
        include_str!("../../../std/طابعات/كريلتي_K1C.dad"),
    ),
    (
        "طابعات/كريلتي_K1_Max",
        include_str!("../../../std/طابعات/كريلتي_K1_Max.dad"),
    ),
    (
        "طابعات/كيدي_Q1_Pro",
        include_str!("../../../std/طابعات/كيدي_Q1_Pro.dad"),
    ),
    (
        "طابعات/كيدي_X_CF_Pro",
        include_str!("../../../std/طابعات/كيدي_X_CF_Pro.dad"),
    ),
    (
        "طابعات/كيدي_X_Max",
        include_str!("../../../std/طابعات/كيدي_X_Max.dad"),
    ),
    (
        "طابعات/كيدي_X_Max_3",
        include_str!("../../../std/طابعات/كيدي_X_Max_3.dad"),
    ),
    (
        "طابعات/كيدي_X_Plus",
        include_str!("../../../std/طابعات/كيدي_X_Plus.dad"),
    ),
    (
        "طابعات/كيدي_X_Plus_3",
        include_str!("../../../std/طابعات/كيدي_X_Plus_3.dad"),
    ),
    (
        "طابعات/كيدي_X_Plus_4",
        include_str!("../../../std/طابعات/كيدي_X_Plus_4.dad"),
    ),
    (
        "طابعات/كيدي_X_Smart_3",
        include_str!("../../../std/طابعات/كيدي_X_Smart_3.dad"),
    ),
    ("مواعيد", include_str!("../../../std/مواعيد.dad")),
    ("markdown", include_str!("../../../std/markdown.dad")),
    ("yaml", include_str!("../../../std/yaml.dad")),
    ("إكسل", include_str!("../../../std/إكسل.dad")),
    ("html", include_str!("../../../std/html.dad")),
    ("باركود", include_str!("../../../std/باركود.dad")),
    ("جبر", include_str!("../../../std/جبر.dad")),
    ("أحياء", include_str!("../../../std/أحياء.dad")),
    ("توطين", include_str!("../../../std/توطين.dad")),
    ("إنشاءات", include_str!("../../../std/إنشاءات.dad")),
    ("محللات", include_str!("../../../std/محللات.dad")),
    ("توصيات", include_str!("../../../std/توصيات.dad")),
    ("وكلاء", include_str!("../../../std/وكلاء.dad")),
    ("رؤية", include_str!("../../../std/رؤية.dad")),
    (
        "دوائر_كهربائية",
        include_str!("../../../std/دوائر_كهربائية.dad"),
    ),
    (
        "بريد_إلكتروني",
        include_str!("../../../std/بريد_إلكتروني.dad"),
    ),
    ("تحكم", include_str!("../../../std/تحكم.dad")),
    ("تنقيب", include_str!("../../../std/تنقيب.dad")),
];

/// وحدة مكتوبة بـ Rust: اسمها، وأسماء ما فيها.
#[derive(Clone, Copy)]
pub struct NativeModule {
    pub name: &'static str,
    pub names: &'static [&'static str],
}

pub struct Module {
    /// الاسم كما يُكتب بعد «استورد».
    pub name: String,
    pub program: Rc<Program>,
    pub scope: ModuleScope,
    /// ما يراه من يستورد الوحدة.
    pub exports: Vec<Symbol>,
    pub native: bool,
    /// من المكتبة المضمّنة في ضاد.
    pub standard: bool,
    /// مصدرها. None لوحدات Rust.
    pub file: Option<FileId>,
    /// ما استوردته، وهل كان داخل دالة فلا يُنفَّذ عند التحميل.
    pub deps: Vec<(ModuleId, bool)>,
    /// استورد وحدة لم نجدها.
    pub missing: bool,
    /// فيها خطأ نحوي، فقد يغيب عنا بعض ما تعرّفه.
    pub broken: bool,
    /// مجلد الحزمة، إن كانت الوحدة ملف `__وحدة__.dad`.
    package: Option<PathBuf>,
    /// مجلد الملف، وفيه نبحث عن الوحدات المجاورة.
    dir: PathBuf,
    /// ما زلنا نحمّل ما يستورده هذا الملف.
    loading: bool,
    /// حزم المشروع الذي يعمل، والحزمة التي منها هذا الملف إن كان من حزمة.
    env: Option<Rc<Env>>,
    owner: Option<usize>,
}

impl Module {
    /// من شيفرة صاحب المشروع: لا مكتبة، ولا حزمة نزّلها، ولا ملف مكسور لا نعرف ما فيه.
    pub fn is_own(&self) -> bool {
        !self.native && !self.broken && self.owner.is_none() && !self.standard
    }

    /// كل ما يصل إليه `الوحدة.اسم`. غائب إن كان ناقصاً عندنا: ملف مكسور، أو حزمة تضاف إليها
    /// وحداتها الفرعية حين تُستورد.
    pub fn known_exports(&self) -> Option<Vec<Symbol>> {
        let sure = !self.broken && !self.loading && self.package.is_none();
        sure.then(|| self.exports.clone())
    }

    fn package(&self, wanted: &str) -> Option<Answer> {
        Some(self.env.as_ref()?.find(self.owner, wanted))
    }
}

pub struct Loaded {
    pub id: ModuleId,
    pub tokens: Vec<Token>,
    pub diags: Vec<Diagnostic>,
    pub facts: Facts,
}

pub struct Loader {
    pub modules: Vec<Module>,
    natives: Vec<NativeModule>,
    builtins: HashMap<Symbol, u32>,
    by_path: HashMap<PathBuf, ModuleId>,
    /// سلسلة الاستيراد الحالية، ومكان جملة الاستيراد التي أدخلتنا إلى كل وحدة.
    chain: Vec<(ModuleId, Option<Span>)>,
    /// مجلدات إضافية من DAD_PATH.
    extra: Vec<PathBuf>,
    /// ما قرأناه من ملفات المشاريع، بمجلد كل منها.
    envs: HashMap<PathBuf, Option<Rc<Env>>>,
    /// لخادم اللغة: نحلل ما نستطيع رغم الأخطاء، ونسجل كل اسم، ويتغير الملف بعد تحميله.
    pub index: bool,
    /// ما في المحرر ولم يُحفظ بعد، بالمسار الحقيقي.
    pub unsaved: HashMap<PathBuf, String>,
    /// مع `index`: ما حُمّل لأن ملفاً آخر استورده. أخطاؤه تبقى معه ولا تُنسب إلى من استورده.
    pub fresh: Vec<Loaded>,
}

/// ما تحتاجه كل خطوة من حالة مشتركة.
pub struct Shared<'a> {
    pub sm: &'a mut SourceMap,
    pub names: &'a mut Interner,
}

impl Loader {
    pub fn new(builtins: HashMap<Symbol, u32>, natives: Vec<NativeModule>) -> Self {
        let extra = dad_host::env::var("DAD_PATH")
            .map(|v| std::env::split_paths(&v).collect())
            .unwrap_or_default();
        Loader {
            modules: vec![],
            natives,
            builtins,
            by_path: HashMap::new(),
            chain: vec![],
            extra,
            envs: HashMap::new(),
            index: false,
            unsaved: HashMap::new(),
            fresh: vec![],
        }
    }

    /// يحمّل ملفاً وكل ما يستورده. `path` غائب للشيفرة المكتوبة في سطر الأوامر.
    pub fn load(&mut self, cx: &mut Shared<'_>, file: FileId, path: Option<&Path>) -> Loaded {
        let dir = path.map_or_else(PathBuf::new, find::parent);
        let name = path.map_or("__رئيسي__".to_owned(), find::stem);
        self.load_file(cx, file, name, path, dir, None)
    }

    /// رقم هذا الملف إن حُمّل من قبل.
    pub fn id(&self, path: &Path) -> Option<ModuleId> {
        self.by_path.get(&find::real(path)).copied()
    }

    /// هل حُمّل هذا الملف من قبل، لأن ملفاً آخر استورده؟
    pub fn has(&self, path: &Path) -> bool {
        self.by_path.contains_key(&find::real(path))
    }

    /// يضيف مدخلاً جديداً إلى وحدة الطرفية التفاعلية، مع بقاء أسمائها السابقة.
    pub fn load_more(&mut self, cx: &mut Shared<'_>, file: FileId, id: ModuleId) -> Loaded {
        let (tokens, mut diags) = tokenize(&cx.sm.file(file).src, file, cx.names);
        let src = cx.sm.file(file).src.clone();
        let (mut program, more) = dad_parser::parse(tokens.clone(), &src, cx.names);
        diags.extend(more);
        let mut facts = Facts::default();
        if !diags.iter().any(Diagnostic::is_error) {
            self.chain.push((id, None));
            self.imports(cx, &mut program.stmts, id, false, &mut diags);
            self.chain.pop();
            let mut scope = self.modules[id.0 as usize].scope.clone();
            let context = Context {
                sm: cx.sm,
                names: cx.names,
                builtins: &self.builtins,
                interactive: true,
                index: false,
            };
            let (more, f) = resolve(&mut program, &mut scope, &context);
            diags.extend(more);
            facts = f;
            // مدخل فيه خطأ لا يترك أثراً.
            if !diags.iter().any(Diagnostic::is_error) {
                self.modules[id.0 as usize].scope = scope;
            }
        }
        self.modules[id.0 as usize].program = Rc::new(program);
        Loaded {
            id,
            tokens,
            diags,
            facts,
        }
    }

    fn load_file(
        &mut self,
        cx: &mut Shared<'_>,
        file: FileId,
        name: String,
        path: Option<&Path>,
        dir: PathBuf,
        from: Option<Span>,
    ) -> Loaded {
        let id = ModuleId(self.modules.len() as u32);
        if let Some(p) = path {
            self.by_path.insert(find::real(p), id);
        }
        let is_package = path.is_some_and(find::is_package_file);
        let (env, owner) = self.owner_of(&dir, path);
        self.modules.push(Module {
            name,
            program: empty(),
            scope: ModuleScope::default(),
            exports: vec![],
            native: false,
            standard: path.is_some_and(|p| p.starts_with(STD_DIR)),
            file: Some(file),
            deps: vec![],
            missing: false,
            broken: false,
            package: match path {
                // مجلد الوحدة القياسية فارغ، فلا تبحث بجانبها على القرص. وحزمتها تُعرف بمسارها.
                Some(p) if is_package && p.starts_with(STD_DIR) => Some(find::parent(p)),
                _ => is_package.then(|| dir.clone()),
            },
            dir,
            loading: true,
            env,
            owner,
        });
        self.analyze(cx, id, file, from)
    }

    /// ملف من حزمة يبقى في بيئة من استوردها، لا في بيئة تخصه: لكل برنامج قفل واحد.
    fn owner_of(&mut self, dir: &Path, path: Option<&Path>) -> (Option<Rc<Env>>, Option<usize>) {
        if path.is_some_and(|p| p.starts_with(STD_DIR)) {
            return (None, None);
        }
        let importer = self.chain.last().map(|(id, _)| id.0 as usize);
        if let Some(env) = importer.and_then(|i| self.modules[i].env.clone()) {
            if let Some(owner) = env.owner(dir) {
                return (Some(env), Some(owner));
            }
        }
        (self.env(dir), None)
    }

    /// بيئة المشروع الذي فيه هذا المجلد. في المحرر قد يتغير ملفاه في أي وقت فنقرؤهما كل مرة.
    fn env(&mut self, dir: &Path) -> Option<Rc<Env>> {
        let root = find::project_root(dir)?;
        if let (Some(env), false) = (self.envs.get(&root), self.index) {
            return env.clone();
        }
        let env = Env::read(&root).map(Rc::new);
        self.envs.insert(root, env.clone());
        env
    }

    /// يحلل ملفاً محمّلاً من جديد، بعد أن تغير نصه أو ما يستورده. ما لم يتغير من غيره لا يُحلَّل.
    pub fn update(&mut self, cx: &mut Shared<'_>, id: ModuleId) -> Option<Loaded> {
        let file = self.modules[id.0 as usize].file?;
        let me = &self.modules[id.0 as usize];
        if me.owner.is_none() && me.dir != Path::new("") {
            let dir = me.dir.clone();
            self.modules[id.0 as usize].env = self.env(&dir);
        }
        Some(self.analyze(cx, id, file, None))
    }

    /// أسماء الوحدات التي يستطيع هذا الملف استيرادها بعد `path`، للإكمال. `level` عدد النقاط قبله.
    pub fn importable(&self, me: ModuleId, level: usize, path: &[String]) -> Vec<String> {
        let me = &self.modules[me.0 as usize];
        let here = &me.dir;
        let mut dirs = vec![here.clone()];
        if level == 0 {
            dirs.extend(find::project_root(here));
            dirs.extend(self.extra.iter().cloned());
        }
        for _ in 1..level {
            dirs = dirs.iter().map(|d| find::parent(&find::real(d))).collect();
        }
        for part in path {
            let inside = |d: &PathBuf| match find::in_dir(d, &normalize_ident(part)) {
                Found::File(f) if find::is_package_file(&f) => Some(find::parent(&f)),
                _ => None,
            };
            dirs = dirs.iter().filter_map(inside).collect();
        }
        let mut out: Vec<String> = dirs.iter().flat_map(|d| modules_in(d)).collect();
        if level == 0 && path.is_empty() {
            if let (Some(env), None) = (&me.env, me.owner) {
                out.extend(env.names().map(str::to_owned));
            }
            let std = STD
                .iter()
                .map(|(n, _)| std_name(n))
                .filter(|n| !n.contains('.'));
            let all = std.chain(self.natives.iter().map(|n| n.name.to_owned()));
            out.extend(all.filter(|n| !n.starts_with('_')));
        }
        if let (0, [package]) = (level, path) {
            out.extend(std_inside(package));
        }
        out.sort();
        out.dedup();
        out
    }

    /// ينسى ملفاً حُذف. رقمه يبقى محجوزاً، ومن يستورده يبحث عنه من جديد.
    pub fn forget(&mut self, path: &Path, id: ModuleId) {
        self.by_path.retain(|p, i| p != path && *i != id);
        let m = &mut self.modules[id.0 as usize];
        m.program = empty();
        m.exports.clear();
        m.deps.clear();
        m.scope = ModuleScope::default();
        m.missing = false;
    }

    fn analyze(
        &mut self,
        cx: &mut Shared<'_>,
        id: ModuleId,
        file: FileId,
        from: Option<Span>,
    ) -> Loaded {
        let src = cx.sm.file(file).src.clone();
        let (tokens, mut diags) = tokenize(&src, file, cx.names);
        let (mut program, more) = dad_parser::parse(tokens.clone(), &src, cx.names);
        diags.extend(more);
        let broken = diags.iter().any(Diagnostic::is_error);
        let m = &mut self.modules[id.0 as usize];
        m.exports = exports(&program, cx.names);
        m.loading = true;
        m.broken = broken;
        m.missing = false;
        m.deps.clear();
        let mut facts = Facts::default();
        if !broken || self.index {
            // أخطاء الأسماء في ملف مكسور نحوياً أكثرها نتيجة لكسره.
            let syntax = broken.then(|| std::mem::take(&mut diags));
            self.chain.push((id, from));
            self.imports(cx, &mut program.stmts, id, false, &mut diags);
            self.chain.pop();
            let mut scope = ModuleScope::default();
            let context = Context {
                sm: cx.sm,
                names: cx.names,
                builtins: &self.builtins,
                interactive: false,
                index: self.index,
            };
            let (more, f) = resolve(&mut program, &mut scope, &context);
            diags.extend(more);
            facts = f;
            if let Some(syntax) = syntax {
                diags = syntax;
            }
            self.modules[id.0 as usize].scope = scope;
        }
        let m = &mut self.modules[id.0 as usize];
        m.program = Rc::new(program);
        m.loading = false;
        Loaded {
            id,
            tokens,
            diags,
            facts,
        }
    }

    // ───── جمل الاستيراد ─────

    /// يمر على كل جملة استيراد. ما كان داخل دالة لا يُنفَّذ الآن، فلا يصنع دائرة.
    fn imports(
        &mut self,
        cx: &mut Shared<'_>,
        stmts: &mut [Stmt],
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) {
        for s in stmts {
            let span = s.span;
            match &mut s.kind {
                StmtKind::Import(i) => self.import(cx, i, span, me, later, out),
                StmtKind::If {
                    branches,
                    else_block,
                } => {
                    for (_, b) in branches {
                        self.imports(cx, &mut b.stmts, me, later, out);
                    }
                    if let Some(b) = else_block {
                        self.imports(cx, &mut b.stmts, me, later, out);
                    }
                }
                StmtKind::While { body, .. }
                | StmtKind::For { body, .. }
                | StmtKind::With { body, .. } => {
                    self.imports(cx, &mut body.stmts, me, later, out);
                }
                StmtKind::Try {
                    body,
                    handlers,
                    finally,
                } => {
                    self.imports(cx, &mut body.stmts, me, later, out);
                    for h in handlers {
                        self.imports(cx, &mut h.body.stmts, me, later, out);
                    }
                    if let Some(b) = finally {
                        self.imports(cx, &mut b.stmts, me, later, out);
                    }
                }
                StmtKind::FuncDecl(f) => {
                    if let Some(f) = Rc::get_mut(f) {
                        self.imports(cx, &mut f.body.stmts, me, true, out);
                    }
                }
                StmtKind::ClassDecl(c) => {
                    self.imports(cx, &mut c.body.stmts, me, later, out);
                }
                _ => {}
            }
        }
    }

    fn import(
        &mut self,
        cx: &mut Shared<'_>,
        stmt: &mut ImportStmt,
        span: Span,
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) {
        match stmt {
            ImportStmt::Module { path, targets, .. } => {
                if let Some(found) = self.path(cx, None, path, span, me, later, out) {
                    *targets = found;
                }
            }
            ImportStmt::Names {
                level,
                path,
                names,
                targets,
            } => {
                let base = match *level {
                    0 => None,
                    n => match self.relative(cx, n, span, me) {
                        Ok(dir) => Some(dir),
                        Err(d) => return out.push(*d),
                    },
                };
                let Some(found) = self.path(cx, base.clone(), path, span, me, later, out) else {
                    return;
                };
                *targets = found;
                let last = targets.last().copied();
                for n in names {
                    self.imported_name(cx, n, last, base.as_deref(), span, me, later, out);
                }
            }
        }
    }

    /// مجلد الحزمة التي تشير إليها النقاط في أول المسار.
    fn relative(
        &self,
        cx: &Shared<'_>,
        level: usize,
        span: Span,
        me: ModuleId,
    ) -> Result<PathBuf, Box<Diagnostic>> {
        let mut dir = self.modules[me.0 as usize].dir.clone();
        for up in 0..level {
            if up > 0 {
                dir = find::parent(&find::real(&dir));
            }
            if !find::is_package(&dir) {
                let shown = cx.sm.file(span.file).name.clone();
                return Err(Box::new(
                    Diagnostic::error(
                        ErrorCode::RELATIVE_OUTSIDE,
                        "الاستيراد النسبي يعمل داخل الحزم فقط",
                    )
                    .label(span, "النقطة في أول المسار تعني «من حزمتي نفسها»")
                    .help("إن كانت الوحدة بجانب ملفك، فاكتب اسمها بلا نقطة: من أدوات استورد ...")
                    .note(format!(
                        "الحزمة مجلد فيه ملف __وحدة__.dad، و{shown} ليس في حزمة كهذه"
                    )),
                ));
            }
        }
        Ok(dir)
    }

    /// يحمّل كل جزء من المسار بالترتيب، ويرجع أرقام الوحدات.
    #[allow(clippy::too_many_arguments)]
    fn path(
        &mut self,
        cx: &mut Shared<'_>,
        base: Option<PathBuf>,
        path: &[Ident],
        span: Span,
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) -> Option<Vec<ModuleId>> {
        let mut found = vec![];
        let mut inside = base;
        let mut full = String::new();
        for name in path {
            if !full.is_empty() {
                full.push('.');
            }
            full.push_str(cx.names.shown(name.sym));
            let id = self.one(cx, inside.as_deref(), *name, &full, me, later, out)?;
            found.push(id);
            inside = self.modules[id.0 as usize].package.clone();
            if inside.is_none() && found.len() < path.len() {
                let next = path[found.len()];
                out.push(
                    Diagnostic::error(
                        ErrorCode::MODULE_NOT_FOUND,
                        format!("«{full}» وحدة عادية، وليست حزمة فيها وحدات"),
                    )
                    .label(
                        next.span,
                        format!("لا توجد وحدة «{}» داخلها", cx.sm.text(next.span)),
                    )
                    .help(match cx.sm.text(next.span) {
                        "dad" => format!("اكتب اسم الملف بلا .dad في آخره: استورد {full}"),
                        inner => {
                            format!("إن كنت تقصد اسماً معرّفاً فيها، فاكتب: من {full} استورد {inner}")
                        }
                    }),
                );
                return None;
            }
        }
        let _ = span;
        Some(found)
    }

    #[allow(clippy::too_many_arguments)]
    fn one(
        &mut self,
        cx: &mut Shared<'_>,
        inside: Option<&Path>,
        name: Ident,
        full: &str,
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) -> Option<ModuleId> {
        let found = self.find(cx, inside, name, full, me, later, out);
        let m = &mut self.modules[me.0 as usize];
        match found {
            Some(id) => m.deps.push((id, later)),
            None => m.missing = true,
        }
        found
    }

    /// الطريق من وحدة إلى أخرى عبر ما يُنفَّذ عند التحميل.
    fn route(&self, from: ModuleId, to: ModuleId) -> Option<Vec<ModuleId>> {
        let mut paths = vec![vec![from]];
        let mut seen = vec![from];
        while let Some(path) = paths.pop() {
            let last = path[path.len() - 1];
            if last == to {
                return Some(path);
            }
            for (next, later) in &self.modules[last.0 as usize].deps {
                if !later && !seen.contains(next) {
                    seen.push(*next);
                    paths.push(path.iter().copied().chain([*next]).collect());
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn find(
        &mut self,
        cx: &mut Shared<'_>,
        inside: Option<&Path>,
        name: Ident,
        full: &str,
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) -> Option<ModuleId> {
        let wanted = cx.names.resolve(name.sym).to_owned();
        let found = match inside {
            Some(dir) => within(dir, &wanted),
            None => self.search(&wanted, me, name, cx, out),
        };
        match found {
            Found::Nothing => {
                out.push(self.missing(cx, name, inside, me, &wanted));
                None
            }
            Found::Many(a, b) => {
                out.push(
                    Diagnostic::error(
                        ErrorCode::AMBIGUOUS_MODULE,
                        format!("أكثر من ملف يصلح للوحدة «{full}»"),
                    )
                    .label(name.span, "أيّهما نستورد؟")
                    .note(format!("الأول: {}", a.display()))
                    .note(format!("الثاني: {}", b.display()))
                    .help("غيّر اسم أحدهما. الهمزات والتشكيل لا تفرّق بين اسمين في ضاد"),
                );
                None
            }
            Found::Native(i) => Some(self.native(cx, i)),
            Found::Std(i) => {
                let (std_file, src) = STD[i];
                let path = PathBuf::from(format!("{STD_DIR}/{std_file}.dad"));
                if let Some(id) = self.by_path.get(&path) {
                    return Some(*id);
                }
                let file = cx.sm.add(path.display().to_string(), src);
                let loaded = self.load_file(
                    cx,
                    file,
                    std_name(std_file),
                    Some(&path),
                    PathBuf::new(),
                    Some(name.span),
                );
                let id = loaded.id;
                match self.index {
                    true => self.fresh.push(loaded),
                    false => out.extend(loaded.diags),
                }
                Some(id)
            }
            Found::File(path) => {
                if let Some(id) = self.by_path.get(&find::real(&path)).copied() {
                    if self.modules[id.0 as usize].loading && !later {
                        out.push(self.cycle(cx, id, name));
                        return None;
                    }
                    // بعد تعديل ملف لا تكون الوحدة الأخرى قيد التحميل، فنتبع ما تستورده.
                    if let (true, false, Some(route)) = (self.index, later, self.route(id, me)) {
                        let label =
                            |id: &ModuleId| format!("«{}»", self.modules[id.0 as usize].name);
                        let steps: Vec<_> = [me].iter().chain(&route).map(label).collect();
                        let d = Diagnostic::error(
                            ErrorCode::CIRCULAR_IMPORT,
                            "استيراد دائري بين الوحدات",
                        );
                        out.push(
                            d.label(name.span, "هذا الاستيراد يعيدنا إلى الوحدة نفسها")
                                .note(format!("السلسلة: {}", steps.join(" ← ")))
                                .help("انقل ما تحتاجه الوحدتان معاً إلى وحدة ثالثة، واستورده منها"),
                        );
                        return Some(id);
                    }
                    return Some(id);
                }
                self.file(cx, &path, name, full, out)
            }
        }
    }

    fn file(
        &mut self,
        cx: &mut Shared<'_>,
        path: &Path,
        name: Ident,
        full: &str,
        out: &mut Vec<Diagnostic>,
    ) -> Option<ModuleId> {
        let unsaved = match self.index {
            true => self.unsaved.get(&find::real(path)).cloned(),
            false => None,
        };
        let src = match unsaved.map_or_else(|| read_source(path), Ok) {
            Ok(src) => src,
            Err(d) => {
                out.push((*d).label(name.span, "أثناء هذا الاستيراد"));
                return None;
            }
        };
        let file = cx.sm.add(path.display().to_string(), src);
        let dir = find::parent(path);
        let mut loaded =
            self.load_file(cx, file, full.to_owned(), Some(path), dir, Some(name.span));
        if self.index {
            let id = loaded.id;
            self.fresh.push(loaded);
            return Some(id);
        }
        let failed = loaded.diags.iter().any(Diagnostic::is_error);
        let at = cx.sm.line_col(name.span.file, name.span.start as usize);
        // رسالة الاستيراد الدائري تعرض السلسلة كلها أصلاً.
        let told = |d: &&mut Diagnostic| d.is_error() && d.code != ErrorCode::CIRCULAR_IMPORT;
        for d in loaded.diags.iter_mut().filter(told) {
            d.notes.push(format!(
                "أثناء استيراد «{full}» من {}:{}",
                cx.sm.file(name.span.file).name,
                dad_span::eastern(at.line)
            ));
        }
        out.extend(loaded.diags);
        (!failed).then_some(loaded.id)
    }

    /// ترتيب البحث: الوحدات المدمجة، ثم مجلد الملف، ثم جذر المشروع، ثم المكتبة القياسية، ثم DAD_PATH.
    fn search(
        &self,
        wanted: &str,
        me: ModuleId,
        name: Ident,
        cx: &Shared<'_>,
        out: &mut Vec<Diagnostic>,
    ) -> Found {
        let native = self
            .natives
            .iter()
            .position(|n| normalize_ident(n.name) == wanted);
        let std = standard(wanted, None);
        let me = &self.modules[me.0 as usize];
        let is_std = cx.sm.file(name.span.file).name.starts_with('<') && me.dir == Path::new("");
        let mut local = Found::Nothing;
        if !is_std || cx.sm.file(name.span.file).name == "<سطر الأوامر>" {
            local = find::in_dir(&me.dir, wanted);
            if matches!(local, Found::Nothing) {
                if let Some(root) = find::project_root(&me.dir) {
                    local = find::in_dir(&root, wanted);
                }
            }
        }
        if let (Found::File(path), true) = (&local, native.is_some() || std.is_some()) {
            let shown = cx.sm.text(name.span);
            let winner = if native.is_some() {
                "ضاد تستخدم الوحدة المدمجة، لا ملفك"
            } else {
                "ضاد تستخدم ملفك، لا المكتبة القياسية"
            };
            out.push(
                Diagnostic::warning(
                    ErrorCode::SHADOWS_STD,
                    format!("في مجلدك ملف باسم الوحدة «{shown}» الموجودة في ضاد نفسها"),
                )
                .label(name.span, winner)
                .note(format!("الملف: {}", path.display()))
                .help("غيّر اسم ملفك حتى لا يختلط الاثنان"),
            );
        }
        if let Some(i) = native {
            return Found::Native(i);
        }
        if !matches!(local, Found::Nothing) {
            return local;
        }
        if let Some(Answer::Ready(dir)) = me.package(wanted) {
            return find::in_dir(&dir, wanted);
        }
        if let Some(i) = std {
            return Found::Std(i);
        }
        self.extra
            .iter()
            .map(|d| find::in_dir(d, wanted))
            .find(|f| !matches!(f, Found::Nothing))
            .unwrap_or(Found::Nothing)
    }

    fn native(&mut self, cx: &mut Shared<'_>, i: usize) -> ModuleId {
        let n = self.natives[i];
        let path = PathBuf::from(format!("<مدمجة>/{}", n.name));
        if let Some(id) = self.by_path.get(&path) {
            return *id;
        }
        let id = ModuleId(self.modules.len() as u32);
        self.by_path.insert(path, id);
        let exports = n
            .names
            .iter()
            .map(|x| cx.names.intern_as(&normalize_ident(x), x))
            .collect();
        self.modules.push(Module {
            name: n.name.to_owned(),
            program: Rc::new(Program {
                stmts: vec![],
                beyond_core: None,
            }),
            scope: ModuleScope::default(),
            exports,
            native: true,
            standard: true,
            file: None,
            deps: vec![],
            missing: false,
            broken: false,
            package: None,
            dir: PathBuf::new(),
            loading: false,
            env: None,
            owner: None,
        });
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn imported_name(
        &mut self,
        cx: &mut Shared<'_>,
        n: &mut ImportName,
        from: Option<ModuleId>,
        base: Option<&Path>,
        span: Span,
        me: ModuleId,
        later: bool,
        out: &mut Vec<Diagnostic>,
    ) {
        let _ = span;
        let wanted = cx.names.resolve(n.name.sym).to_owned();
        let package = match from {
            Some(id) => {
                if self.modules[id.0 as usize].exports.contains(&n.name.sym) {
                    return;
                }
                self.modules[id.0 as usize].package.clone()
            }
            // من . استورد س: وحدة مجاورة في الحزمة نفسها.
            None => base.map(Path::to_owned),
        };
        if let Some(dir) = &package {
            if !matches!(within(dir, &wanted), Found::Nothing) {
                let full = cx.names.shown(n.name.sym).to_owned();
                n.module = self.one(cx, Some(dir), n.name, &full, me, later, out);
                return;
            }
        }
        if from.is_some_and(|id| self.index && self.modules[id.0 as usize].broken) {
            return;
        }
        self.modules[me.0 as usize].missing = true;
        let shown = cx.sm.text(n.name.span).to_owned();
        let Some(id) = from else {
            out.push(
                Diagnostic::error(
                    ErrorCode::MODULE_NOT_FOUND,
                    format!("لا توجد وحدة «{shown}» في هذه الحزمة"),
                )
                .label(n.name.span, "لم أجد ملفاً بهذا الاسم")
                .help("تأكد من اسم الملف"),
            );
            return;
        };
        let m = &self.modules[id.0 as usize];
        let mut d = Diagnostic::error(
            ErrorCode::NAME_NOT_EXPORTED,
            format!("الوحدة «{}» ليس فيها «{shown}»", m.name),
        )
        .label(n.name.span, "اسم غير موجود فيها");
        if m.scope.names.contains_key(&n.name.sym) || wanted.starts_with('_') {
            d = d.note(format!(
                "«{shown}» اسم داخلي في الوحدة: يبدأ بشرطة سفلية، أو ليس في قائمة __يصدّر__"
            ));
        }
        let options: Vec<&str> = m.exports.iter().map(|s| cx.names.resolve(*s)).collect();
        d = match closest(&wanted, options.iter().copied()) {
            Some(best) => {
                let best = cx.names.find(best).map_or(best, |s| cx.names.shown(s));
                d.help(format!("هل تقصد «{best}»؟")).fix(
                    format!("استبدل بـ «{best}»"),
                    n.name.span,
                    best,
                )
            }
            None if !m.exports.is_empty() => {
                let all: Vec<&str> = m
                    .exports
                    .iter()
                    .take(8)
                    .map(|s| cx.names.shown(*s))
                    .collect();
                d.help(format!("فيها: {}", all.join("، ")))
            }
            None => d,
        };
        out.push(d);
    }

    // ───── الرسائل ─────

    fn missing(
        &self,
        cx: &Shared<'_>,
        name: Ident,
        inside: Option<&Path>,
        me: ModuleId,
        wanted: &str,
    ) -> Diagnostic {
        let shown = cx.sm.text(name.span);
        if inside.is_none() {
            if let Some(d) = self.not_ready(name, me, wanted) {
                return d;
            }
        }
        let mut d = Diagnostic::error(
            ErrorCode::MODULE_NOT_FOUND,
            format!("لم أجد الوحدة «{shown}»"),
        )
        .label(name.span, "لا يوجد ملف بهذا الاسم");
        let dir = inside.unwrap_or(&self.modules[me.0 as usize].dir);
        let mut near = match dir.strip_prefix(STD_DIR) {
            Ok(package) => std_inside(&package.display().to_string()),
            Err(_) => find::modules_in(dir),
        };
        if inside.is_none() {
            near.extend(
                STD.iter()
                    .map(|(n, _)| std_name(n))
                    .filter(|n| !n.starts_with('_') && !n.contains('.')),
            );
            let open = self.natives.iter().filter(|n| !n.name.starts_with('_'));
            near.extend(open.map(|n| n.name.to_owned()));
        }
        let normal: Vec<String> = near.iter().map(|n| normalize_ident(n)).collect();
        if let Some(best) = closest(wanted, normal.iter().map(String::as_str)) {
            if let Some(i) = normal.iter().position(|n| n == best) {
                let best = &near[i];
                d = d.help(format!("هل تقصد «{best}»؟")).fix(
                    format!("استبدل بـ «{best}»"),
                    name.span,
                    best.as_str(),
                );
            }
        }
        if find::is_plain_dir(dir, wanted) {
            return d.help(format!(
                "يوجد مجلد «{shown}»، ولا يصبح حزمة إلا إذا كان فيه ملف __وحدة__.dad"
            ));
        }
        let place = if dir == Path::new("") {
            "المجلد الحالي".to_owned()
        } else {
            format!("المجلد {}", dir.display())
        };
        d.note(format!("بحثت عن {shown}.dad في {place}"))
    }

    /// الاسم اسم حزمة، لكن شيئاً ينقص قبل أن تُستورد.
    fn not_ready(&self, name: Ident, me: ModuleId, wanted: &str) -> Option<Diagnostic> {
        let me = &self.modules[me.0 as usize];
        let error = |m: String| Diagnostic::error(ErrorCode::NOT_INSTALLED, m);
        Some(match me.package(wanted)? {
            Answer::Nothing => return None,
            Answer::Ready(dir) => error(format!("الحزمة «{wanted}» ليس فيها وحدة باسمها"))
                .label(name.span, "لا يوجد فيها ما يُستورد بهذا الاسم")
                .note(format!("مجلد الحزمة: {}", dir.display()))
                .help(format!(
                    "في الحزمة ملف {wanted}.dad، أو مجلد {wanted} فيه __وحدة__.dad"
                )),
            Answer::Missing(p) => error(format!("الحزمة «{p}» لم تُثبَّت بعد"))
                .label(name.span, "مذكورة في ضاد.toml، وليست على هذا الجهاز")
                .help("ثبّت كل ما يحتاجه المشروع: dad install"),
            Answer::Undeclared(p) => match me.owner {
                None => error(format!("الحزمة «{p}» ليست في اعتماديات المشروع"))
                    .label(name.span, "ثُبّتت لأن حزمة أخرى تحتاجها")
                    .help(format!("أضفها إلى المشروع: dad add {p}")),
                Some(_) => error(format!("الحزمة «{p}» ليست في اعتماديات هذه الحزمة"))
                    .label(name.span, "لم تذكرها في ضاد.toml")
                    .help(format!("أضفها هناك في قسم [اعتماديات]: {p} = \"*\"")),
            },
            Answer::Trouble(why) => error("لا أستطيع قراءة حزم المشروع".to_owned())
                .label(name.span, "ربما هذه حزمة")
                .note(why)
                .help("للخطأ كاملاً: dad install"),
        })
    }

    fn cycle(&self, cx: &Shared<'_>, back: ModuleId, name: Ident) -> Diagnostic {
        let start = self.chain.iter().position(|(id, _)| *id == back);
        let chain = &self.chain[start.unwrap_or(0)..];
        let label = |id: ModuleId| format!("«{}»", self.modules[id.0 as usize].name);
        let mut steps: Vec<String> = chain.iter().map(|(id, _)| label(*id)).collect();
        steps.push(label(back));
        let mut d = Diagnostic::error(ErrorCode::CIRCULAR_IMPORT, "استيراد دائري بين الوحدات")
            .label(name.span, "هذا الاستيراد يعيدنا إلى وحدة لم يكتمل تحميلها")
            .note(format!("السلسلة: {}", steps.join(" ← ")));
        for (id, from) in &chain[1..] {
            if let Some(at) = from {
                let place = cx.sm.line_col(at.file, at.start as usize);
                d = d.note(format!(
                    "{} مستوردة في {}:{}",
                    label(*id),
                    cx.sm.file(at.file).name,
                    dad_span::eastern(place.line)
                ));
            }
        }
        d.help("انقل ما تحتاجه الوحدتان معاً إلى وحدة ثالثة، واستورده منها")
            .help("أو انقل سطر الاستيراد إلى داخل الدالة التي تحتاجه")
    }
}

fn empty() -> Rc<Program> {
    Rc::new(Program {
        stmts: vec![],
        beyond_core: None,
    })
}

/// ما تصدّره الوحدة: كل أسمائها العليا التي لا تبدأ بشرطة، أو ما في قائمة `__يصدّر__`.
fn exports(p: &Program, names: &mut Interner) -> Vec<Symbol> {
    for s in &p.stmts {
        let StmtKind::VarDecl { name, value, .. } = &s.kind else {
            continue;
        };
        if names.resolve(name.sym) != normalize_ident("__يصدّر__") {
            continue;
        }
        if let ExprKind::List(items) = &value.kind {
            return items
                .iter()
                .filter_map(|e| match &e.kind {
                    ExprKind::Str(parts) => match &parts[..] {
                        [StrPart::Text(t)] => Some(names.intern_as(&normalize_ident(t), t)),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
        }
    }
    top_level_names(p)
        .into_iter()
        .map(|(n, _)| n.sym)
        .filter(|s| !names.resolve(*s).starts_with('_'))
        .collect()
}

/// يقرأ ملف برنامج. الأخطاء بلا مكان، لأن الملف نفسه هو المشكلة.
pub fn read_source(path: &Path) -> Result<String, Box<Diagnostic>> {
    use std::io::ErrorKind;
    let shown = path.display();
    let bytes = dad_host::fs::read(path).map_err(|e| {
        let d = |m: String| Diagnostic::error(ErrorCode::FILE_READ, m);
        Box::new(match e.kind() {
            ErrorKind::NotFound => {
                let d = d(format!("لم أجد الملف «{shown}»"));
                let with_ext = path.with_extension("dad");
                if path.extension().is_none() && dad_host::fs::present(&with_ext) {
                    d.help(format!("هل تقصد «{}»؟", with_ext.display()))
                } else {
                    d.help("تأكد من اسم الملف، ومن أنك في المجلد الصحيح")
                }
            }
            _ if dad_host::fs::is_dir(path) => {
                d(format!("«{shown}» مجلد وليس ملفاً")).help("اكتب اسم ملف داخله، مثل: برنامج.dad")
            }
            _ => d(format!("تعذرت قراءة الملف «{shown}»"))
                .note(format!("السبب من نظام التشغيل: {e}")),
        })
    })?;
    String::from_utf8(bytes).map_err(|_| {
        let d = Diagnostic::error(
            ErrorCode::FILE_ENCODING,
            format!("الملف «{shown}» ليس نصاً بترميز UTF-8"),
        );
        Box::new(d.help("افتحه في محررك واحفظه من جديد بترميز UTF-8"))
    })
}
