//! ضاد في المتصفح: التحليل والتشغيل بلا نظام تشغيل.
//!
//! هذا الملف Rust عادي ويُختبر على الجهاز. و`js` غلاف رقيق فوقه يراه JavaScript.
//! كل تشغيل في Worker جديد، فإيقاف البرنامج هو إنهاء الـ Worker، ولا يبقى منه شيء.

mod js;

use dad_diagnostics::{render_all, Diagnostic, FullRenderer, JsonRenderer, Renderer};
use dad_host::fs;
use dad_loader::{read_source, Loader, Shared};
use dad_lsp::db::Db;
use dad_lsp::{complete, hover, view};
use dad_runtime::{ReadLine, Runtime, Stop};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

pub use dad_lsp::Talk;

const NAME: &str = "برنامج.dad";

fn show(sm: &dad_span::SourceMap, all: &[Diagnostic]) {
    if !all.is_empty() {
        let full = FullRenderer { color: false };
        dad_host::error(&render_all(all, sm, &full, false));
    }
}

/// يضع ملفات المشروع في الذاكرة، وينشئ مجلداتها.
pub fn put(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = Path::new(name).parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(name, bytes)
}

/// يشغّل ملفاً من الذاكرة، ويرجع رمز الخروج كما يفعل الأمر `dad run`.
pub fn run(file: &str, args: Vec<String>, out: Box<dyn Write>, input: ReadLine) -> i32 {
    let mut rt = Runtime::new(out, input, Default::default(), args, &dad_vm::VmEngine);
    // ذاكرة الصفحة أصغر من ذاكرة الجهاز. ومن وصل إلى هنا نسي الحالة الأساسية غالباً.
    rt.max_calls = 10_000;
    rt.show_error = |sm, d| show(sm, std::slice::from_ref(d));
    let mut loader = Loader::new(rt.builtin_ids(), rt.install(dad_std::MODULES));
    let path = Path::new(file);
    let id = match read_source(path) {
        Ok(src) => rt.sm.add(file.to_owned(), src),
        Err(d) => {
            show(&rt.sm, &[*d]);
            return 1;
        }
    };
    let mut shared = Shared {
        sm: &mut rt.sm,
        names: &mut rt.names,
    };
    let loaded = loader.load(&mut shared, id, Some(path));
    show(&rt.sm, &loaded.diags);
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return 1;
    }
    rt.take_modules(&loader.modules);
    match rt.run(loaded.id) {
        Ok(()) => 0,
        Err(Stop::Exit(code)) => i32::from(code as u8),
        Err(Stop::Interrupted) => 130,
        Err(Stop::Error(d)) => {
            show(&rt.sm, &[*d]);
            1
        }
    }
}

// ───── أسئلة عن شيفرة واحدة، بلا بروتوكول ─────

fn asked(code: &str) -> (Db, dad_ast::ModuleId) {
    let mut db = Db::new();
    let id = db.set(Some(Path::new(NAME)), None, code.to_owned());
    (db, id)
}

/// الأخطاء والنصائح، بصيغة `dad check --format=json`.
pub fn check(code: &str) -> String {
    let (mut db, id) = asked(code);
    let all = db.diagnostics(id);
    let json: &dyn Renderer = &JsonRenderer;
    match all.is_empty() {
        true => "[]".into(),
        false => render_all(&all, &db.sm, json, true),
    }
}

/// الشيفرة منسقة. None إن كان فيها خطأ نحوي.
pub fn format(code: &str) -> Option<String> {
    let (mut db, id) = asked(code);
    db.refresh();
    if db.module(id).broken {
        return None;
    }
    let mut out = code.to_owned();
    if let Some((at, new)) = view::format(&mut db, id, dad_lexer::DigitSystem::Eastern) {
        out.replace_range(at.start as usize..at.end as usize, &new);
    }
    Some(out)
}

/// مكان في نص JavaScript (وحدات UTF-16) إلى بايت.
fn byte(code: &str, at: usize) -> usize {
    let mut left = at;
    for (i, c) in code.char_indices() {
        if left < c.len_utf16() {
            return i;
        }
        left -= c.len_utf16();
    }
    code.len()
}

fn units(code: &str, at: usize) -> usize {
    code[..at].encode_utf16().count()
}

/// اقتراحات الإكمال عند هذا المكان. الأماكن كلها بوحدات UTF-16.
pub fn completions(code: &str, at: usize) -> Value {
    let (mut db, id) = asked(code);
    let Some(found) = complete::complete(&mut db, id, byte(code, at)) else {
        return json!({ "from": at, "to": at, "items": [] });
    };
    let items: Vec<_> = found
        .items
        .iter()
        .map(|i| json!({ "label": i.label, "detail": i.detail, "note": i.note }))
        .collect();
    json!({ "from": units(code, found.start), "to": units(code, found.end), "items": items })
}

/// شرح ما تحت هذا المكان، بصيغة Markdown.
pub fn about(code: &str, at: usize) -> Option<String> {
    let (mut db, id) = asked(code);
    hover::hover(&mut db, id, byte(code, at)).map(|(_, text)| text)
}
