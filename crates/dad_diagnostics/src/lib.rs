//! نظام التشخيص: بنية رسائل الأخطاء، وعرضها، واقتراحات «هل تقصد؟»، وشروح الأخطاء.

mod codes;
mod phrases;
mod render;
mod suggest;

pub use codes::{explain, find_code, ErrorCode, ALL_CODES};
pub use phrases::{count_errors, count_warnings};
pub use render::{render_all, FullRenderer, JsonRenderer, Renderer, SimpleRenderer, MAX_SHOWN};
pub use suggest::{
    closest, distance, foreign_word, method_synonym, synonym, FOREIGN, IN_LIBRARY, LIBRARY,
    TAKES_VALUE,
};

use dad_span::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub text: String,
    pub primary: bool,
}

/// تعديل نصي جاهز يستطيع المحرر تطبيقه بضغطة زر.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<(Span, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: ErrorCode,
    pub message: String,
    pub labels: Vec<Label>,
    pub help: Vec<String>,
    pub notes: Vec<String>,
    pub fixes: Vec<Fix>,
    /// خطأ حدث أثناء التشغيل، فيُعنوَن «خطأ تشغيل».
    pub runtime: bool,
    /// نوع الخطأ مثل «خطأ_قيمة»، يظهر مكان الرمز في الأخطاء التي يرفعها البرنامج نفسه.
    pub kind: Option<String>,
    /// سلسلة الاستدعاء، الأحدث أولاً: اسم الدالة، والسطر الذي كانت تنفذه.
    pub trace: Vec<(String, Span)>,
    /// الأخطاء التي أدت إلى هذا الخطأ: عنوان العلاقة، والخطأ السابق.
    pub causes: Vec<(String, Diagnostic)>,
}

impl Diagnostic {
    fn new(severity: Severity, code: ErrorCode, message: impl Into<String>) -> Self {
        Diagnostic {
            severity,
            code,
            message: message.into(),
            labels: vec![],
            help: vec![],
            notes: vec![],
            fixes: vec![],
            runtime: false,
            kind: None,
            trace: vec![],
            causes: vec![],
        }
    }

    pub fn error(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    pub fn warning(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(Severity::Warning, code, message)
    }

    pub fn at_runtime(mut self) -> Self {
        self.runtime = true;
        self
    }

    /// موضع الخطأ نفسه.
    pub fn label(mut self, span: Span, text: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            text: text.into(),
            primary: true,
        });
        self
    }

    /// مكان ذو علاقة بالخطأ.
    pub fn secondary(mut self, span: Span, text: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            text: text.into(),
            primary: false,
        });
        self
    }

    pub fn help(mut self, text: impl Into<String>) -> Self {
        self.help.push(text.into());
        self
    }

    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.notes.push(text.into());
        self
    }

    pub fn fix(mut self, title: impl Into<String>, span: Span, text: impl Into<String>) -> Self {
        self.fixes.push(Fix {
            title: title.into(),
            edits: vec![(span, text.into())],
        });
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    pub fn primary_span(&self) -> Option<Span> {
        self.labels
            .iter()
            .find(|l| l.primary)
            .or(self.labels.first())
            .map(|l| l.span)
    }
}
