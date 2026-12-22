//! استخدامات الاسم في المشروع كله، وتغييره.

use crate::db::Db;
use crate::index::{Occ, To, What};
use dad_ast::ModuleId;
use dad_lexer::{normalize_ident, tokenize, TokenKind};
use dad_span::{FileId, Interner, Span};
use std::collections::{BTreeMap, HashSet};

/// ملفات المستخدم التي نعرفها. المكتبة القياسية لا تتغير، فلا نبحث فيها.
fn own(db: &Db) -> Vec<ModuleId> {
    let is_own = |id: &ModuleId| {
        let source = db.source(*id);
        source.is_some_and(|s| !dad_loader::is_std(&s.name))
    };
    db.modules().filter(is_own).collect()
}

pub fn uses(db: &mut Db, to: To) -> Vec<(ModuleId, Occ)> {
    db.refresh();
    let mut out = vec![];
    for id in own(db) {
        let index = db.index(id);
        let all = index.occs.iter().filter(|o| o.to == to);
        out.extend(all.map(|o| (id, *o)));
    }
    out
}

/// هل يمكن تغيير هذا الاسم؟
pub fn allowed(db: &Db, o: &Occ) -> Result<(), String> {
    let name = db.sm.text(o.span);
    match o.to {
        To::At(at) if !dad_loader::is_std(&db.sm.file(at.file).name) => Ok(()),
        To::Module(_) => Err(format!(
            "«{name}» اسم وحدة، أي اسم ملفها. غيّر اسم الملف، ثم جمل الاستيراد"
        )),
        _ => Err(format!("«{name}» من ضاد نفسها، فلا يتغير اسمه")),
    }
}

/// اسم واحد صالح، وليس كلمة مفتاحية؟
fn valid(name: &str) -> Result<(), String> {
    let mut names = Interner::new();
    let (tokens, diags) = tokenize(name, FileId(0), &mut names);
    let first = tokens.first();
    if let Some(word) = first.and_then(|t| dad_lexer::keyword_text(&t.kind)) {
        return Err(format!("«{word}» كلمة من اللغة، فلا تصلح اسماً"));
    }
    let whole = first.is_some_and(|t| {
        matches!(t.kind, TokenKind::Ident(_)) && t.span.end as usize == name.len()
    });
    match whole && diags.is_empty() && !name.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "«{name}» لا يصلح اسماً. الاسم حروف وأرقام وشرطات سفلية، ولا يبدأ برقم"
        )),
    }
}

pub struct Renamed {
    pub edits: BTreeMap<u32, Vec<Span>>,
    /// أسماء مثله بعد نقطة، لم نعرف نوع ما قبلها فلم نغيرها.
    pub skipped: Vec<Span>,
}

/// أين يصبح هذا المكان بعد أن يأخذ كل مكان في `edits` طولاً جديداً.
fn shift(at: Span, edits: &BTreeMap<u32, Vec<Span>>, len: u32) -> Span {
    let Some(all) = edits.get(&at.file.0) else {
        return at;
    };
    let before = all.iter().filter(|e| e.end <= at.start);
    let moved: i64 = before
        .map(|e| i64::from(len) - i64::from(e.end - e.start))
        .sum();
    let start = (i64::from(at.start) + moved) as u32;
    let size = match all.contains(&at) {
        true => len,
        false => at.end - at.start,
    };
    Span {
        start,
        end: start + size,
        ..at
    }
}

pub fn rename(db: &mut Db, o: &Occ, new: &str) -> Result<Renamed, String> {
    allowed(db, o)?;
    valid(new)?;
    let old = normalize_ident(db.sm.text(o.span));
    let sym = db.names.find(&old);
    // ملف فيه خطأ نحوي قد يخفي استعمالاً، فنترك الاسم كما هو بدل أن نغير بعضه.
    for id in own(db) {
        let mut tokens = db.tokens(id);
        let tokens = std::rc::Rc::make_mut(&mut tokens);
        let mentions =
            |t: &dad_lexer::Token| matches!(t.kind, TokenKind::Ident(s) if Some(s) == sym);
        if db.module(id).broken && tokens.iter().any(mentions) {
            let name = db.source(id).map_or("", |s| s.name.as_str());
            return Err(format!(
                "في {name} خطأ نحوي، وفيه الاسم نفسه. أصلح الخطأ أولاً حتى لا يفوتنا استعمال"
            ));
        }
    }
    let found = uses(db, o.to);
    let mut edits: BTreeMap<u32, Vec<Span>> = BTreeMap::new();
    let mut ids: Vec<ModuleId> = vec![];
    for (id, o) in &found {
        edits.entry(o.span.file.0).or_default().push(o.span);
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    check(db, &ids, &edits, new)?;
    let mut skipped = vec![];
    if matches!(o.what, What::Method | What::Field) {
        for id in own(db) {
            let index = db.index(id);
            let same = index.unknown.iter().filter(|(s, _)| Some(*s) == sym);
            skipped.extend(same.map(|(_, at)| *at));
        }
    }
    Ok(Renamed { edits, skipped })
}

/// كل اسم في الملفات، وما يشير إليه.
fn meaning(db: &mut Db, ids: &[ModuleId]) -> HashSet<(Span, To)> {
    let mut out = HashSet::new();
    for id in ids {
        out.extend(db.index(*id).occs.iter().map(|o| (o.span, o.to)));
    }
    out
}

/// نجرب الاسم الجديد: يجب أن يبقى كل اسم يشير إلى ما كان يشير إليه، ولا يظهر خطأ.
fn check(
    db: &mut Db,
    ids: &[ModuleId],
    edits: &BTreeMap<u32, Vec<Span>>,
    new: &str,
) -> Result<(), String> {
    let len = new.len() as u32;
    let errors = |db: &Db| ids.iter().map(|id| db.errors(*id)).sum::<usize>();
    let before: HashSet<_> = meaning(db, ids)
        .into_iter()
        .map(|(at, to)| {
            let to = match to {
                To::At(d) => To::At(shift(d, edits, len)),
                other => other,
            };
            (shift(at, edits, len), to)
        })
        .collect();
    let old_errors = errors(db);
    let mut texts = vec![];
    for id in ids {
        let mut text = db.text(*id).to_owned();
        let file = db.module(*id).file.map_or(0, |f| f.0);
        for e in edits.get(&file).into_iter().flatten().rev() {
            text.replace_range(e.start as usize..e.end as usize, new);
        }
        texts.push((*id, text));
    }
    let same = db.suppose(texts, |db| {
        meaning(db, ids) == before && errors(db) <= old_errors
    });
    match same {
        true => Ok(()),
        false => Err(format!(
            "الاسم «{new}» مستعمل هنا لشيء آخر، وتغييره إليه سيغيّر معنى البرنامج. اختر اسماً آخر"
        )),
    }
}
