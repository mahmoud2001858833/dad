//! فهرس ملف واحد: كل اسم مكتوب فيه، وما يشير إليه.

use crate::db::Db;
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::{ExprKind, ImportStmt, ModuleId, Program, Stmt, StmtKind, StrPart};
use dad_lexer::normalize_ident;
use dad_resolver::{Kind, Target};
use dad_span::{Span, Symbol};
use dad_types::{Attr, EntryKind};
use std::collections::HashMap;

/// هوية الشيء. اسمان لهما الهوية نفسها يتغيران معاً.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum To {
    /// تعريف في ملف: مكان اسمه.
    At(Span),
    Builtin(Symbol),
    /// دالة ملحقة بنوع مدمج.
    Method(&'static str, Symbol),
    Module(ModuleId),
    /// اسم في وحدة مكتوبة بـ Rust.
    Native(ModuleId, Symbol),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Var,
    Const,
    Func,
    Class,
    Param,
    Method,
    Field,
    Module,
}

#[derive(Clone, Copy, Debug)]
pub struct Occ {
    pub span: Span,
    pub to: To,
    /// أين يذهب «انتقل إلى التعريف». يختلف عن الهوية في `باسم`، وفي دالة يعيد الصنف تعريفها.
    pub near: To,
    pub def: bool,
    pub what: What,
}

#[derive(Default)]
pub struct Index {
    /// مرتبة بمكانها.
    pub occs: Vec<Occ>,
    /// أسماء بعد نقطة لم نعرف نوع ما قبلها.
    pub unknown: Vec<(Symbol, Span)>,
}

impl Index {
    /// الاسم الذي يلمسه المؤشر.
    pub fn at(&self, offset: usize) -> Option<&Occ> {
        let end = self
            .occs
            .partition_point(|o| o.span.start as usize <= offset);
        let near = self.occs[..end].iter().rev().take(2);
        near.clone()
            .find(|o| (o.span.end as usize) > offset)
            .or_else(|| near.clone().find(|o| o.span.end as usize == offset))
    }
}

/// ما يشير إليه اسم مستورد.
#[derive(Clone, Copy)]
enum From {
    Module(ModuleId),
    Name(ModuleId, Symbol),
}

struct Import {
    from: From,
    /// كُتب «باسم»، فله هنا اسم مستقل.
    alias: bool,
}

/// كل ما يستورده البرنامج، بمكان الاسم الذي يعرّفه هنا.
#[derive(Default)]
struct Imports {
    defs: HashMap<Span, Import>,
    /// أسماء في جملة الاستيراد لا تعرّف شيئاً هنا: أجزاء المسار، وما قبل «باسم».
    others: Vec<(Span, From)>,
}

impl Visitor for Imports {
    fn stmt(&mut self, s: &Stmt) {
        let StmtKind::Import(i) = &s.kind else {
            return walk_stmt(self, s);
        };
        match i {
            ImportStmt::Module {
                path,
                alias,
                targets,
            } => {
                for (n, (p, id)) in path.iter().zip(targets).enumerate() {
                    let from = From::Module(*id);
                    match n == 0 && alias.is_none() {
                        true => {
                            self.defs.insert(p.span, Import { from, alias: false });
                        }
                        false => self.others.push((p.span, from)),
                    }
                }
                if let (Some(a), Some(id)) = (alias, targets.last()) {
                    let from = From::Module(*id);
                    self.defs.insert(a.span, Import { from, alias: true });
                }
            }
            ImportStmt::Names {
                path,
                names,
                targets,
                ..
            } => {
                let parts = path.iter().zip(targets);
                self.others
                    .extend(parts.map(|(p, id)| (p.span, From::Module(*id))));
                for n in names {
                    let from = match (n.module, targets.last()) {
                        (Some(id), _) => From::Module(id),
                        (None, Some(id)) => From::Name(*id, n.name.sym),
                        (None, None) => continue,
                    };
                    match n.alias {
                        Some(a) => {
                            self.others.push((n.name.span, from));
                            self.defs.insert(a.span, Import { from, alias: true });
                        }
                        None => {
                            self.defs.insert(n.name.span, Import { from, alias: false });
                        }
                    }
                }
            }
        }
    }
}

fn imports(p: &Program) -> Imports {
    let mut i = Imports::default();
    p.stmts.iter().for_each(|s| i.stmt(s));
    i
}

fn kind(k: Kind) -> What {
    match k {
        Kind::Var | Kind::Loop | Kind::Import => What::Var,
        Kind::Const => What::Const,
        Kind::Func => What::Func,
        Kind::Class => What::Class,
        Kind::Param => What::Param,
    }
}

type Known = (To, To, What);

struct Builder<'a> {
    db: &'a Db,
    imports: HashMap<ModuleId, Imports>,
}

impl Builder<'_> {
    fn from(&mut self, f: From, depth: usize) -> Option<Known> {
        match f {
            From::Module(id) => Some((To::Module(id), To::Module(id), What::Module)),
            From::Name(id, sym) => self.export(id, sym, depth),
        }
    }

    /// اسم في وحدة أخرى، وقد تكون هي نفسها استوردته من ثالثة.
    fn export(&mut self, id: ModuleId, sym: Symbol, depth: usize) -> Option<Known> {
        let m = self.db.module(id);
        if m.native {
            let to = To::Native(id, sym);
            let native = dad_std::MODULES.iter().find(|n| n.name == m.name)?;
            let name = self.db.names.resolve(sym);
            let func = native
                .functions
                .iter()
                .any(|f| normalize_ident(f.name) == name);
            return Some((to, to, if func { What::Func } else { What::Const }));
        }
        let g = m.scope.names.get(&sym)?;
        let at = To::At(g.span);
        if g.kind != Kind::Import || depth > 16 {
            return Some((at, at, kind(g.kind)));
        }
        let i = self
            .imports
            .entry(id)
            .or_insert_with(|| imports(&m.program));
        let Some(Import { from, alias }) = i.defs.get(&g.span) else {
            return Some((at, at, What::Var));
        };
        let (from, alias) = (*from, *alias);
        let (to, near, what) = self.from(from, depth + 1)?;
        Some((if alias { at } else { to }, near, what))
    }

    fn builtin(&self, sym: Symbol) -> What {
        const TYPES: &[&str] = &[
            "نص",
            "عشري",
            "صحيح",
            "منطقي",
            "قائمة",
            "صف",
            "قاموس",
            "مجموعة",
            "مدى",
            "بايتات",
        ];
        let name = self.db.names.resolve(sym);
        let errors = dad_runtime::HIERARCHY.iter().map(|(n, _)| n);
        match errors.chain(TYPES).any(|n| normalize_ident(n) == name) {
            true => What::Class,
            false => What::Func,
        }
    }
}

pub fn build(db: &Db, id: ModuleId) -> Index {
    let mut b = Builder {
        db,
        imports: HashMap::new(),
    };
    let program = db.program(id);
    let own = imports(&program);
    let facts = db.facts(id);
    let mut out = Index::default();
    let mut add = |span: Span, (to, near, what): Known, def: bool| {
        out.occs.push(Occ {
            span,
            to,
            near,
            def,
            what,
        });
    };

    // التعريفات والاستعمالات
    let mut defs: HashMap<Span, Known> = HashMap::new();
    for d in &facts.defs {
        let at = To::At(d.name.span);
        let import = own.defs.get(&d.name.span);
        let real = import.and_then(|i| Some((b.from(i.from, 0)?, i.alias)));
        let (known, def) = match real {
            Some(((_, near, what), true)) => ((at, near, what), true),
            Some((known, false)) => (known, false),
            None => ((at, at, kind(d.kind)), true),
        };
        defs.insert(d.name.span, known);
        add(d.name.span, known, def);
    }
    for (name, target) in &facts.uses {
        let known = match target {
            Target::Def(at) => defs.get(at).copied(),
            Target::Builtin => {
                let to = To::Builtin(name.sym);
                Some((to, to, b.builtin(name.sym)))
            }
        };
        if let Some(k) = known {
            add(name.span, k, false);
        }
    }
    for (span, from) in &own.others {
        if let Some(k) = b.from(*from, 0) {
            add(*span, k, false);
        }
    }

    // ما بعد النقطة، والمعاملات المسماة
    let (attrs, named, members) =
        db.inspect(id, |i| (i.attrs(), i.named().to_vec(), i.members_defined()));
    let mut fields: HashMap<Span, EntryKind> = HashMap::new();
    for (_, at, root, k) in &members {
        fields.insert(*at, *k);
        fields.entry(*root).or_insert(*k);
    }
    let member = |k: EntryKind| match k {
        EntryKind::Method => What::Method,
        EntryKind::Field => What::Field,
    };
    let mut places = std::collections::HashSet::new();
    for (_, at, root, k) in members {
        if Some(at.file) == db.module(id).file && places.insert(at) {
            add(at, (To::At(root), To::At(at), member(k)), true);
        }
    }
    for (name, attr) in attrs {
        let known = match attr {
            Some(Attr::Member { at, root }) => {
                if places.contains(&name.span) {
                    continue;
                }
                let k = fields.get(&at).copied().unwrap_or(EntryKind::Field);
                Some((To::At(root), To::At(at), member(k)))
            }
            Some(Attr::Module(m, sym)) => b.export(m, sym, 0),
            Some(Attr::Builtin(ty)) => {
                let to = To::Method(ty, name.sym);
                Some((to, to, What::Method))
            }
            None => {
                out.unknown.push((name.sym, name.span));
                continue;
            }
        };
        if let Some((to, near, what)) = known {
            out.occs.push(Occ {
                span: name.span,
                to,
                near,
                def: false,
                what,
            });
        }
    }
    for (name, at) in named {
        if let Some(at) = at {
            let to = To::At(at);
            out.occs.push(Occ {
                span: name.span,
                to,
                near: to,
                def: false,
                what: What::Param,
            });
        }
    }

    // أسماء نصية في __يصدّر__
    for s in &program.stmts {
        let StmtKind::VarDecl { name, value, .. } = &s.kind else {
            continue;
        };
        let ExprKind::List(items) = &value.kind else {
            continue;
        };
        if db.names.resolve(name.sym) != normalize_ident("__يصدّر__") {
            continue;
        }
        for e in items {
            let ExprKind::Str(parts) = &e.kind else {
                continue;
            };
            let [StrPart::Text(t)] = &parts[..] else {
                continue;
            };
            let written = db.sm.text(e.span);
            let (Some(sym), Some(at)) = (db.names.find(&normalize_ident(t)), written.find(&**t))
            else {
                continue;
            };
            if let Some((to, near, what)) = b.export(id, sym, 0) {
                let start = e.span.start as usize + at;
                out.occs.push(Occ {
                    span: Span::new(e.span.file, start, start + t.len()),
                    to,
                    near,
                    def: false,
                    what,
                });
            }
        }
    }
    out.occs.sort_by_key(|o| (o.span.start, !o.def));
    out.occs.dedup_by_key(|o| o.span);
    out
}
