//! ما يعرضه المحرر عن ملف كامل: أخطاؤه، وألوانه، ورموزه، وتلميحاته، وتنسيقه.

use crate::db::Db;
use crate::index::{To, What};
use crate::pos::{Encoding, Lines};
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::{FuncDecl, ModuleId, Stmt, StmtKind};
use dad_diagnostics::{Diagnostic, ErrorCode, Severity};
use dad_lexer::{DigitSystem, TokenKind};
use dad_span::Span;
use lsp_types as lsp;
use std::collections::{HashMap, HashSet};

// ───── الأخطاء ─────

/// `place` يحول مكاناً في أي ملف إلى عنوانه، إن كان له عنوان. `related` هل يعرض المحرر الأماكن الأخرى؟
pub fn diagnostic(
    d: &Diagnostic,
    file: dad_span::FileId,
    lines: &Lines<'_>,
    place: &dyn Fn(Span) -> Option<lsp::Location>,
    related: bool,
) -> lsp::Diagnostic {
    let main = d.labels.iter().find(|l| l.primary && l.span.file == file);
    let main = main.or_else(|| d.labels.iter().find(|l| l.span.file == file));
    let mut message = d.message.clone();
    if let Some(l) = main.filter(|l| !l.text.is_empty()) {
        message.push_str(&format!("\n{}", l.text));
    }
    let mut others = vec![];
    for l in &d.labels {
        if main.is_some_and(|m| std::ptr::eq(m, l)) {
            continue;
        }
        match place(l.span).filter(|_| related) {
            Some(location) => others.push(lsp::DiagnosticRelatedInformation {
                location,
                message: l.text.clone(),
            }),
            None => message.push_str(&format!("\n{}", l.text)),
        }
    }
    d.help
        .iter()
        .for_each(|h| message.push_str(&format!("\nمساعدة: {h}")));
    d.notes
        .iter()
        .for_each(|n| message.push_str(&format!("\nملاحظة: {n}")));
    let unused = [ErrorCode::UNUSED_IMPORT, ErrorCode::UNUSED_VARIABLE].contains(&d.code);
    // أخطاء الأنواع لا تمنع التشغيل، فلا تظهر بلون ما يمنعه.
    let typing = (700..800).contains(&d.code.0);
    lsp::Diagnostic {
        range: main.map_or_else(Default::default, |l| lines.range(l.span)),
        severity: Some(match d.severity {
            Severity::Error if !typing => lsp::DiagnosticSeverity::ERROR,
            Severity::Error | Severity::Warning => lsp::DiagnosticSeverity::WARNING,
            Severity::Note => lsp::DiagnosticSeverity::INFORMATION,
        }),
        code: Some(lsp::NumberOrString::String(d.code.to_string())),
        source: Some("ضاد".into()),
        message,
        related_information: (!others.is_empty()).then_some(others),
        tags: unused.then(|| vec![lsp::DiagnosticTag::UNNECESSARY]),
        ..Default::default()
    }
}

// ───── التلوين الدلالي ─────

pub const TOKEN_TYPES: &[&str] = &[
    "namespace",
    "class",
    "function",
    "method",
    "property",
    "parameter",
    "variable",
    "keyword",
    "comment",
    "string",
    "number",
];
/// بت لكل واحد، بالترتيب.
pub const TOKEN_MODIFIERS: &[&str] = &["declaration", "readonly", "defaultLibrary"];

fn color(w: What) -> (u32, u32) {
    match w {
        What::Module => (0, 0),
        What::Class => (1, 0),
        What::Func => (2, 0),
        What::Method => (3, 0),
        What::Field => (4, 0),
        What::Param => (5, 0),
        What::Var => (6, 0),
        What::Const => (6, 2),
    }
}

pub fn semantic_tokens(db: &mut Db, id: ModuleId, enc: Encoding) -> Vec<lsp::SemanticToken> {
    let index = db.index(id);
    let mut known: HashMap<Span, (u32, u32)> = HashMap::new();
    for (_, at) in &index.unknown {
        known.insert(*at, (4, 0));
    }
    for o in &index.occs {
        let (ty, mut bits) = color(o.what);
        bits |= u32::from(o.def);
        let std = match o.near {
            To::Builtin(_) | To::Method(..) | To::Native(..) => true,
            To::At(at) => dad_loader::is_std(&db.sm.file(at.file).name),
            To::Module(m) => db.source(m).is_none_or(|s| dad_loader::is_std(&s.name)),
        };
        if std {
            bits |= 4;
        }
        known.insert(o.span, (ty, bits));
    }
    let lines = Lines::new(db.text(id), enc);
    let mut out = vec![];
    let mut last = lsp::Position::default();
    for t in db.tokens(id).iter() {
        let kind = match &t.kind {
            TokenKind::Comment | TokenKind::DocComment => Some((8, 0)),
            TokenKind::StrStart | TokenKind::StrPart(_) | TokenKind::StrEnd => Some((9, 0)),
            TokenKind::Int(_) | TokenKind::Float(_) => Some((10, 0)),
            // بعد النقطة قد تكون الكلمة المفتاحية اسماً.
            k => known.get(&t.span).copied().or_else(|| {
                let word = dad_lexer::keyword_text(k)?;
                (!word.is_empty()).then_some((7, 0))
            }),
        };
        let Some((ty, bits)) = kind else { continue };
        for (at, length) in lines.pieces(t.span) {
            let delta_line = at.line - last.line;
            let same = if delta_line == 0 { last.character } else { 0 };
            out.push(lsp::SemanticToken {
                delta_line,
                delta_start: at.character - same,
                length,
                token_type: ty,
                token_modifiers_bitset: bits,
            });
            last = at;
        }
    }
    out
}

// ───── رموز المستند ─────

struct Symbols<'a> {
    db: &'a Db,
    lines: &'a Lines<'a>,
}

impl Symbols<'_> {
    fn one(
        &self,
        name: Span,
        whole: Span,
        kind: lsp::SymbolKind,
        detail: Option<String>,
        children: Vec<lsp::DocumentSymbol>,
    ) -> lsp::DocumentSymbol {
        #[allow(deprecated)]
        lsp::DocumentSymbol {
            name: self.db.sm.text(name).to_owned(),
            detail,
            kind,
            tags: None,
            deprecated: None,
            range: self.lines.range(whole.to(name)),
            selection_range: self.lines.range(name),
            children: (!children.is_empty()).then_some(children),
        }
    }

    fn all(&self, stmts: &[Stmt], in_class: bool) -> Vec<lsp::DocumentSymbol> {
        let mut out = vec![];
        for s in stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) => out.extend(self.func(f, s.span, in_class)),
                StmtKind::ClassDecl(c) => {
                    let inside = self.all(&c.body.stmts, true);
                    let kind = lsp::SymbolKind::CLASS;
                    out.push(self.one(c.name.span, s.span, kind, None, inside));
                }
                StmtKind::VarDecl { name, is_const, .. } => {
                    let kind = match (in_class, is_const) {
                        (true, _) => lsp::SymbolKind::FIELD,
                        (_, true) => lsp::SymbolKind::CONSTANT,
                        _ => lsp::SymbolKind::VARIABLE,
                    };
                    out.push(self.one(name.span, s.span, kind, None, vec![]));
                }
                _ => {}
            }
        }
        out
    }

    fn func(&self, f: &FuncDecl, whole: Span, method: bool) -> Option<lsp::DocumentSymbol> {
        let kind = match method {
            true => lsp::SymbolKind::METHOD,
            false => lsp::SymbolKind::FUNCTION,
        };
        let params: Vec<_> = f
            .params
            .iter()
            .map(|p| self.db.sm.text(p.name.span))
            .collect();
        let detail = format!("({})", params.join("، "));
        let inside = f.body.stmts.iter().filter(|s| {
            // المتغيرات المحلية كثيرة ولا يبحث عنها أحد في القائمة.
            matches!(s.kind, StmtKind::FuncDecl(_) | StmtKind::ClassDecl(_))
        });
        let inside: Vec<Stmt> = inside.cloned().collect();
        Some(self.one(
            f.name?.span,
            whole,
            kind,
            Some(detail),
            self.all(&inside, false),
        ))
    }
}

pub fn symbols(db: &mut Db, id: ModuleId, enc: Encoding) -> Vec<lsp::DocumentSymbol> {
    db.refresh();
    let lines = Lines::new(db.text(id), enc);
    let s = Symbols { db, lines: &lines };
    s.all(&db.program(id).stmts, false)
}

// ───── التلميحات ─────

/// ما لا يحتاج تلميحاً: كُتب نوعه، أو قيمته تقوله.
#[derive(Default)]
struct Plain(HashSet<Span>);

impl Visitor for Plain {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl {
                name, ty, value, ..
            } => {
                use dad_ast::ExprKind::*;
                let clear = matches!(value.kind, Int(_) | Float(_) | Str(_) | Bool(_));
                if ty.is_some() || clear {
                    self.0.insert(name.span);
                }
            }
            StmtKind::FuncDecl(f) => {
                self.0.extend(f.params.iter().map(|p| p.name.span));
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}

pub fn hints(db: &mut Db, id: ModuleId, within: Span) -> Vec<(usize, String, bool)> {
    let index = db.index(id);
    let mut plain = Plain::default();
    db.program(id).stmts.iter().for_each(|s| plain.stmt(s));
    let (vars, given) = db.inspect(id, |i| (i.vars(), i.given().to_vec()));
    let shown = |at: Span| within.start <= at.end && at.start <= within.end;
    let mut out = vec![];
    for (at, ty) in vars {
        // المستورد يظهر نوعه في ملفه.
        let ours = index.occs.iter().any(|o| {
            o.span == at
                && o.def
                && o.near == To::At(at)
                && matches!(o.what, What::Var | What::Const)
        });
        if ours && at.file == within.file && shown(at) && !plain.0.contains(&at) {
            out.push((at.end as usize, format!(": {ty}"), true));
        }
    }
    let tokens = db.tokens(id);
    let literal = |at: Span| {
        let t = tokens.iter().find(|t| t.span.start == at.start);
        t.is_some_and(|t| {
            matches!(
                t.kind,
                TokenKind::Int(_)
                    | TokenKind::Float(_)
                    | TokenKind::StrStart
                    | TokenKind::Minus
                    | TokenKind::KwTrue
                    | TokenKind::KwFalse
                    | TokenKind::KwNull
                    | TokenKind::LBracket
                    | TokenKind::LBrace
            )
        })
    };
    for (at, name) in given {
        if shown(at) && literal(at) {
            out.push((at.start as usize, format!("{name}:"), false));
        }
    }
    out.sort();
    out.dedup();
    out
}

// ───── التنسيق ─────

/// النص منسقاً: الجزء الذي تغير فقط، حتى لا يقفز المؤشر. None إن لم يتغير شيء أو كان فيه خطأ.
pub fn format(db: &mut Db, id: ModuleId, digits: DigitSystem) -> Option<(Span, String)> {
    db.refresh();
    let file = db.module(id).file?;
    if db.module(id).broken {
        return None;
    }
    let src = db.text(id);
    let new = dad_fmt::format(src, dad_fmt::Options { digits }, &db.builtins).ok()?;
    if new == src || dad_fmt::tree(src) != dad_fmt::tree(&new) {
        return None;
    }
    let same = |a: &str, b: &str| -> usize {
        let pairs = a.split_inclusive('\n').zip(b.split_inclusive('\n'));
        pairs
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len())
            .sum()
    };
    let start = same(src, &new);
    let (old_rest, new_rest) = (&src[start..], &new[start..]);
    let back = |a: &str, b: &str| -> usize {
        let pairs = a
            .split_inclusive('\n')
            .rev()
            .zip(b.split_inclusive('\n').rev());
        pairs
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len())
            .sum()
    };
    let end = back(old_rest, new_rest);
    let at = Span::new(file, start, src.len() - end);
    Some((at, new_rest[..new_rest.len() - end].to_owned()))
}
