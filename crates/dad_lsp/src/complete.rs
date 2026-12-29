//! الإكمال التلقائي.
//!
//! المطابقة على الشكل المطبَّع: «أطب» و«اطب» تعطيان «اطبع». والمحرر يصفّي بنفسه بما كُتب حرفياً،
//! فنرسل ما كتبه المستخدم على أنه نص التصفية، ونحسب نحن ما يطابق وترتيبه.

use crate::db::Db;
use crate::hover::closers;
use crate::index::{Index, What};
use crate::words;
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::{ImportStmt, ModuleId, Program, Stmt, StmtKind};
use dad_diagnostics::{distance, FOREIGN};
use dad_lexer::{normalize_ident, Token, TokenKind};
use dad_resolver::Kind;
use dad_types::EntryKind;
use std::collections::HashSet;

/// اسم مؤقت نضعه مكان المؤشر ليفهم المحلل الجملة الناقصة.
const HERE: &str = "موضع__المؤشر";

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub what: Shape,
    pub detail: String,
    /// قالب فيه أماكن للمؤشر، إن اختلف عن الاسم.
    pub snippet: Option<String>,
    /// ما نقوله معه، مثل «في Python: print».
    pub note: Option<String>,
    pub doc: Option<String>,
    /// الأصغر أولاً.
    pub rank: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Is(What),
    Keyword,
    Block,
}

pub struct Found {
    /// بداية الكلمة ونهايتها: ما يحل الإكمال محله.
    pub start: usize,
    pub end: usize,
    pub items: Vec<Item>,
}

fn in_word(c: char) -> bool {
    // التشكيل والتطويل جزء من الكلمة، ويحذفها التطبيع.
    c.is_alphanumeric()
        || c == '_'
        || matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}')
}

fn item(label: &str, what: Shape, rank: usize) -> Item {
    Item {
        label: label.to_owned(),
        what,
        detail: String::new(),
        snippet: None,
        note: None,
        doc: None,
        rank,
    }
}

/// كم يشبه الاسم ما كُتب. الأصغر أقرب، وNone لا يصلح.
fn score(typed: &str, name: &str) -> Option<usize> {
    let name = normalize_ident(name);
    if name.starts_with(typed) {
        return Some(0);
    }
    if typed.chars().count() < 2 {
        return None;
    }
    if name.contains(typed) {
        return Some(1);
    }
    let count = typed.chars().count();
    let head: String = name.chars().take(count).collect();
    (count >= 3 && distance(typed, &head) == 1).then_some(2)
}

pub fn complete(db: &mut Db, id: ModuleId, offset: usize) -> Option<Found> {
    db.refresh();
    let src = db.text(id).to_owned();
    let tokens = db.tokens(id);
    if in_text(&src, &tokens, offset) {
        return None;
    }
    let before = &src[..offset];
    let start = before.trim_end_matches(in_word).len();
    let rest = &src[offset..];
    let end = offset + rest.len() - rest.trim_start_matches(in_word).len();
    let typed = normalize_ident(&src[start..offset]);
    if typed.starts_with(|c: char| c.is_numeric()) {
        return None;
    }
    let at = At {
        id,
        start,
        end,
        src: &src,
        tokens: &tokens,
    };
    let mut items = at.items(db, &typed);
    items.retain_mut(|i| {
        // اقتراح كلمة أجنبية طابق ما كُتب من قبل.
        let score = match i.note {
            Some(_) => Some(0),
            None => score(&typed, &i.label),
        };
        i.rank += score.unwrap_or(0) * 100;
        score.is_some()
    });
    let mut seen = HashSet::new();
    items.sort_by_key(|i| i.rank);
    items.retain(|i| seen.insert((i.label.clone(), i.what == Shape::Block)));
    Some(Found { start, end, items })
}

/// داخل تعليق أو نص؟
fn in_text(src: &str, tokens: &[Token], offset: usize) -> bool {
    tokens.iter().any(|t| {
        let (from, to) = (t.span.start as usize, t.span.end as usize);
        match t.kind {
            _ if from >= offset || offset > to => false,
            TokenKind::Comment | TokenKind::DocComment | TokenKind::StrPart(_) => true,
            TokenKind::StrStart => true,
            TokenKind::Error => src[from..to].starts_with(['"', '\'', '«']),
            _ => false,
        }
    })
}

struct At<'a> {
    id: ModuleId,
    start: usize,
    end: usize,
    src: &'a str,
    tokens: &'a [Token],
}

impl At<'_> {
    fn items(&self, db: &mut Db, typed: &str) -> Vec<Item> {
        let done = self
            .tokens
            .partition_point(|t| (t.span.start as usize) < self.start);
        let before: Vec<&Token> = self.tokens[..done]
            .iter()
            .filter(|t| !t.kind.is_comment())
            .collect();
        let line = before
            .iter()
            .rposition(|t| t.kind == TokenKind::Newline)
            .map_or(0, |i| i + 1);
        let line = &before[line..];
        let is = |i: usize, k: TokenKind| line.get(i).is_some_and(|t| t.kind == k);
        if is(0, TokenKind::KwImport) {
            return self.modules(db, &line[1..]);
        }
        if is(0, TokenKind::KwFrom) {
            return match line.iter().any(|t| t.kind == TokenKind::KwImport) {
                true => self.imported(db),
                false => self.modules(db, &line[1..]),
            };
        }
        match line.last().map(|t| &t.kind) {
            Some(TokenKind::Dot | TokenKind::SafeDot) => self.members(db, line),
            // هنا يُكتب اسم جديد.
            Some(
                TokenKind::KwVar
                | TokenKind::KwConst
                | TokenKind::KwFunc
                | TokenKind::KwClass
                | TokenKind::KwAs
                | TokenKind::KwFor,
            ) => vec![],
            last => self.names(db, typed, last.is_none()),
        }
    }

    /// يجرب الملف وفيه اسم مؤقت مكان المؤشر: أولاً وحده، ثم مع إغلاق ما فُتح في السطر.
    fn suppose<T>(&self, db: &mut Db, ask: impl Fn(&mut Db) -> Option<T>) -> Option<T> {
        let (src, start) = (self.src, self.start);
        let plain = format!("{}{HERE}{}", &src[..start], &src[self.end..]);
        let line = src[self.end..]
            .find('\n')
            .map_or(src.len(), |i| self.end + i);
        let close = closers(src, self.tokens, start);
        let closed = format!("{}{HERE}{close}{}", &src[..start], &src[line..]);
        let first = db.suppose(vec![(self.id, plain)], &ask);
        first.or_else(|| db.suppose(vec![(self.id, closed)], &ask))
    }

    fn members(&self, db: &mut Db, line: &[&Token]) -> Vec<Item> {
        let Some(on) = line.len().checked_sub(2).map(|i| line[i].span.end) else {
            return vec![];
        };
        enum Of {
            Module(ModuleId),
            Type(Vec<dad_types::Entry>),
        }
        let id = self.id;
        let found = self.suppose(db, |db| {
            db.inspect(id, |i| match i.module_at(on) {
                Some(m) => Some(Of::Module(m)),
                None => i.members(on).map(|(_, all)| Of::Type(all)),
            })
        });
        let entries = match found {
            Some(Of::Module(m)) => return exported(db, m),
            Some(Of::Type(all)) => all,
            None => return vec![],
        };
        let usable = entries.into_iter().filter(|e| {
            // العوامل مثل «+» دوال في الصنف، لكنها لا تُكتب بعد نقطة.
            !e.name.is_empty() && e.name.chars().all(in_word)
        });
        usable
            .map(|e| {
                let (what, args) = match e.kind {
                    EntryKind::Method => (What::Method, !e.detail.ends_with("()")),
                    EntryKind::Field => (What::Field, false),
                };
                let hidden = usize::from(e.name.starts_with('_'));
                let mut i = item(&e.name, Shape::Is(what), 10 + hidden * 10);
                i.detail = match (e.at, e.kind) {
                    (None, EntryKind::Method) => {
                        // النوع المدمج: نعرض مثال الاستعمال.
                        let sym = db.names.find(&normalize_ident(&e.name));
                        let ty = db.natives.keys().filter_map(|k| k.0);
                        let ty = ty.into_iter().find(|t| **t == e.detail);
                        let f = sym.and_then(|s| db.natives.get(&(ty, s)));
                        f.map_or(e.detail.clone(), |f| f.example.to_owned())
                    }
                    _ => e.detail.clone(),
                };
                if e.kind == EntryKind::Method {
                    let args = args && !i.detail.ends_with(&format!("{}()", e.name));
                    i.snippet = Some(call(&e.name, args));
                }
                i
            })
            .collect()
    }

    fn modules(&self, db: &Db, path: &[&Token]) -> Vec<Item> {
        // في «استورد أ باسم ب» لا نقترح للاسم الجديد شيئاً.
        if path.iter().any(|t| t.kind == TokenKind::KwAs) {
            return vec![];
        }
        let dots = path.iter().take_while(|t| t.kind == TokenKind::Dot);
        let level = dots.count();
        let parts = path[level..].iter();
        let parts: Vec<String> = parts
            .filter(|t| matches!(t.kind, TokenKind::Ident(_)))
            .map(|t| db.sm.text(t.span).to_owned())
            .collect();
        if path.last().is_some_and(|t| t.kind != TokenKind::Dot) {
            return vec![item("استورد", Shape::Keyword, 0)];
        }
        let own = normalize_ident(&db.module(self.id).name);
        let all = db.loader.importable(self.id, level, &parts).into_iter();
        all.filter(|n| normalize_ident(n) != own)
            .map(|n| item(&n, Shape::Is(What::Module), 10))
            .collect()
    }

    /// بعد «من أ استورد».
    fn imported(&self, db: &mut Db) -> Vec<Item> {
        struct Import(usize, Option<ModuleId>);
        impl Visitor for Import {
            fn stmt(&mut self, s: &Stmt) {
                let inside = s.span.start as usize <= self.0 && self.0 <= s.span.end as usize;
                match &s.kind {
                    StmtKind::Import(ImportStmt::Names { targets, .. }) if inside => {
                        self.1 = targets.last().copied();
                    }
                    _ => walk_stmt(self, s),
                }
            }
        }
        let (id, start) = (self.id, self.start);
        let find = |p: &Program| {
            let mut i = Import(start, None);
            p.stmts.iter().for_each(|s| i.stmt(s));
            i.1
        };
        let from = self.suppose(db, |db| find(&db.program(id)));
        let mut all = from.map_or(vec![], |m| exported(db, m));
        // تُستورد بلا قوسين.
        all.iter_mut().for_each(|i| i.snippet = None);
        all
    }

    fn names(&self, db: &mut Db, typed: &str, line_start: bool) -> Vec<Item> {
        let mut out = vec![];
        let index = db.index(self.id);
        let shape = |span| {
            let o = index.occs.iter().find(|o| o.span == span);
            o.map_or(What::Var, |o| o.what)
        };
        for d in &db.facts(self.id).defs {
            let local = match d.scope {
                Some(s) if self.start < s.start as usize || self.start > s.end as usize => continue,
                // متغير محلي لم يُعرّف بعد.
                Some(_) if d.name.span.start as usize >= self.start => continue,
                Some(_) => true,
                None => false,
            };
            if d.name.span.start as usize <= self.start && self.start <= d.name.span.end as usize {
                continue;
            }
            let what = match d.kind {
                Kind::Import => shape(d.name.span),
                _ => index
                    .occs
                    .iter()
                    .find(|o| o.span == d.name.span)
                    .map_or(What::Var, |o| o.what),
            };
            let name = db.sm.text(d.name.span);
            if name.is_empty() {
                continue;
            }
            let mut i = item(name, Shape::Is(what), if local { 10 } else { 20 });
            if matches!(what, What::Func | What::Class) {
                i.snippet = Some(call(name, !self.no_params(db, &index, d.name.span)));
            }
            out.push(i);
        }
        for name in db.builtins.values() {
            let sym = db.names.find(&normalize_ident(name));
            let f = sym.and_then(|s| db.natives.get(&(None, s)));
            let what = match f {
                Some(_) => What::Func,
                None => What::Class,
            };
            let mut i = item(name, Shape::Is(what), 30);
            if let Some(f) = f {
                i.detail = f.example.to_owned();
                i.doc = words::about(name).map(str::to_owned);
                // «@خاصية» تُكتب بلا قوسين.
                let bare = f.example.starts_with('@') || self.after_at();
                i.snippet = (!bare).then(|| call(name, f.max != Some(0)));
            }
            out.push(i);
        }
        if line_start {
            for (word, body) in words::SNIPPETS {
                let mut i = item(word, Shape::Block, 25);
                i.snippet = Some((*body).to_owned());
                i.detail = "كتلة كاملة".into();
                out.push(i);
            }
            let all = dad_lexer::KEYWORDS.iter().map(|(_, w)| w);
            out.extend(all.map(|w| item(w, Shape::Keyword, 26)));
        } else {
            let all = words::INLINE.iter();
            out.extend(all.map(|w| item(w, Shape::Keyword, 40)));
        }
        if typed.len() >= 2 {
            for (foreign, arabic) in FOREIGN {
                if !foreign.to_lowercase().starts_with(typed) {
                    continue;
                }
                let mut i = out
                    .iter()
                    .find(|i| i.label == *arabic && i.what != Shape::Keyword)
                    .cloned()
                    .unwrap_or_else(|| item(arabic, Shape::Keyword, 0));
                i.rank = if foreign.len() == typed.len() { 0 } else { 5 };
                i.note = Some(format!("«{foreign}» في ضاد: {arabic}"));
                out.push(i);
            }
        }
        out
    }

    fn after_at(&self) -> bool {
        self.src[..self.start].trim_end().ends_with('@')
    }

    fn no_params(&self, db: &Db, index: &Index, at: dad_span::Span) -> bool {
        // ما كُتب هنا يكفي: قوسان فارغان بعد الاسم في تعريفه.
        let own = index.occs.iter().any(|o| o.span == at && o.def);
        let src = &db.sm.file(at.file).src;
        own && src[at.end as usize..].starts_with("()")
    }
}

fn call(name: &str, args: bool) -> String {
    match args {
        true => format!("{name}($0)"),
        false => format!("{name}()$0"),
    }
}

/// ما تصدّره وحدة.
fn exported(db: &mut Db, id: ModuleId) -> Vec<Item> {
    let names = db.module(id).exports.clone();
    let docs = db.docs(id);
    names
        .into_iter()
        .map(|sym| {
            let shown = db.names.shown(sym).to_owned();
            let plain = normalize_ident(&shown);
            let mut all = docs.iter().flat_map(|d| &d.items);
            let doc = all.find(|i| normalize_ident(&i.name) == plain);
            let what = match doc.map(|d| d.kind) {
                Some(dad_doc::Kind::Function) => What::Func,
                Some(dad_doc::Kind::Class) => What::Class,
                Some(_) => What::Const,
                None => What::Var,
            };
            let name = doc.map_or(shown.as_str(), |d| d.name.as_str());
            let mut i = item(name, Shape::Is(what), 10);
            i.detail = doc.map(|d| d.head.clone()).unwrap_or_default();
            i.doc = doc.map(|d| d.doc.about.clone());
            if matches!(what, What::Func | What::Class) {
                i.snippet = Some(call(name, !i.detail.contains("()")));
            }
            i
        })
        .collect()
}
