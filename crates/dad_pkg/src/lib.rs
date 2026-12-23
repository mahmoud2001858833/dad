//! مدير الحزم: ما وراء `dad new` و`add` و`install` وأخواتها. القرار: docs/DECISIONS/0022-packages.md.
//!
//! ثلاث قواعد لا يخرج عنها شيء هنا: لا تعمل أي شيفرة من حزمة وقت التثبيت، ولا يُكتب إلا في مجلد
//! المشروع والذاكرة المؤقتة، ولا يصل إلى القرص محتوى قبل فحصه كله ومطابقة بصمته ([`tree`]).

mod edit;
mod git;
mod install;
mod pip;
mod project;
mod publish;
mod registry;
mod solve;
mod tree;

pub use edit::{add, create, remove, Add};
pub use install::{install, print_tree, Change, Mode, Report};
pub use project::Project;
pub use publish::{publish, search};
pub use tree::Tree;

use dad_diagnostics::{Diagnostic, ErrorCode};

pub type Res<T> = Result<T, Box<Diagnostic>>;

fn error(code: ErrorCode, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, message)
}

/// نص من خارج الجهاز قبل عرضه: لا أوامر للطرفية فيه، ولا محارف اتجاه، ولا طول بلا حد.
fn clean(text: &str) -> String {
    let safe = |c: &char| {
        !c.is_control()
            && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut out: String = text
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .filter(safe)
        .take(300)
        .collect();
    out.truncate(out.trim_end().len());
    out
}
