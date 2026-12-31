//! الأنواع التي تعرفها اللوحة. كل قيمة لها نوع واحد نعرفه قبل التشغيل.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    List(Box<Ty>),
    /// دالة لا ترجع شيئاً.
    Void,
    Output,
    Switch,
    Sensor,
    Stepper,
    /// سُجّل له خطأ، فلا نشتكي منه مرة أخرى.
    Bad,
}

impl Ty {
    /// قطعة موصولة باللوحة: تُعرَّف مرة، ولا تُنسخ.
    pub fn is_device(&self) -> bool {
        matches!(self, Ty::Output | Ty::Switch | Ty::Sensor | Ty::Stepper)
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    pub fn cpp(&self) -> String {
        match self {
            Ty::Int => "dad::Int".into(),
            Ty::Float => "dad::Float".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "dad::Str".into(),
            Ty::List(t) => format!("dad::List<{} >", t.cpp()),
            Ty::Void | Ty::Bad => "void".into(),
            Ty::Output => "dad::Output".into(),
            Ty::Switch => "dad::Switch".into(),
            Ty::Sensor => "dad::Sensor".into(),
            Ty::Stepper => "dad::Stepper".into(),
        }
    }

    /// كما يُمرَّر إلى دالة، أو يُحفظ حتى تُحسب بقية المعاملات.
    pub fn passed(&self) -> String {
        if self.is_device() {
            self.cpp() + "&"
        } else {
            self.cpp()
        }
    }

    pub fn device(plain: &str) -> Option<Ty> {
        Some(match plain {
            "مخرج" => Ty::Output,
            "مفتاح" => Ty::Switch,
            "حساس" => Ty::Sensor,
            "محرك_خطوة" => Ty::Stepper,
            _ => return None,
        })
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => f.write_str("صحيح"),
            Ty::Float => f.write_str("عشري"),
            Ty::Bool => f.write_str("منطقي"),
            Ty::Str => f.write_str("نص"),
            Ty::List(t) => write!(f, "قائمة[{t}]"),
            Ty::Void | Ty::Bad => f.write_str("عدم"),
            Ty::Output => f.write_str("مخرج"),
            Ty::Switch => f.write_str("مفتاح"),
            Ty::Sensor => f.write_str("حساس"),
            Ty::Stepper => f.write_str("محرك_خطوة"),
        }
    }
}
