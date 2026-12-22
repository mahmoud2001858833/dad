//! أسئلة المحرر عن ملف فُحص: ما نوع هذا، وماذا بعد النقطة، وما معاملات هذه الدالة.

use crate::classes::Member;
use crate::expr::method_owner;
use crate::ty::{Sig, Ty};
use crate::{Checker, Seen};
use dad_ast::{CaseKind, CasePattern, Expr, ExprKind, Ident, ModuleId, ParamKind};
use dad_span::{Span, Symbol};

pub struct Info<'a> {
    c: Checker<'a>,
    seen: Seen,
}

/// ما يشير إليه اسم بعد نقطة.
#[derive(Clone, Debug, PartialEq)]
pub enum Attr {
    /// دالة صنف أو حقل: مكان تعريفه، والتعريف نفسه في أبعد أصل يعرّفه.
    Member { at: Span, root: Span },
    /// اسم في وحدة.
    Module(ModuleId, Symbol),
    /// دالة ملحقة بنوع مدمج: اسم النوع.
    Builtin(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Method,
    Field,
}

/// شيء يصلح بعد النقطة.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub detail: String,
    pub at: Option<Span>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signature {
    pub name: String,
    /// كل معامل كما يُعرض، واسمه وحده.
    pub params: Vec<(String, String)>,
    /// رقم المعامل الذي يأخذ ما زاد: *الباقي
    pub rest: Option<usize>,
    pub ret: Option<String>,
}

impl Signature {
    pub fn label(&self) -> String {
        let params: Vec<_> = self.params.iter().map(|p| p.0.as_str()).collect();
        let ret = self.ret.as_ref().map(|r| format!(" -> {r}"));
        format!(
            "{}({}){}",
            self.name,
            params.join("، "),
            ret.unwrap_or_default()
        )
    }
}

/// ما نسجله لأجل المحرر وحده، ولا يؤثر على الفحص.
impl Checker<'_> {
    /// `الأصل().س`: نوعه «أي» في الفحص، لكننا نعرف أين نبحث عن الاسم.
    pub(crate) fn see_super(&mut self, obj: &Expr, name: Ident) {
        let is_super = match &obj.kind {
            ExprKind::Super => true,
            ExprKind::Call { callee, .. } => callee.kind == ExprKind::Super,
            _ => false,
        };
        let class = self.frames.last().and_then(|f| f.class);
        let parent = class.and_then(|c| self.classes[c].parent);
        if let (true, Some(p)) = (is_super, parent) {
            self.see(|s| s.attrs.push((name, Ty::Object(p))));
        }
    }

    /// `حالة نقطة(س = ٠)`: الاسم قبل «=» خاصية في الصنف.
    pub(crate) fn see_pattern(&mut self, p: &CasePattern) {
        let mut found = vec![];
        p.visit(&mut |p| {
            if let CaseKind::Class { class, named, .. } = &p.kind {
                found.extend(named.iter().map(|(n, _)| (class.clone(), *n)));
            }
        });
        for (class, name) in found {
            let on = match self.silently(|c| c.expr(&class)) {
                Ty::Class(id) => Ty::Object(id),
                _ => Ty::Any,
            };
            self.see(|s| s.attrs.push((name, on)));
        }
    }
}

impl<'a> Info<'a> {
    pub(crate) fn new(mut c: Checker<'a>) -> Self {
        let seen = c.seen.take().unwrap_or_default();
        Info { c, seen }
    }

    fn known(&self, t: &Ty) -> Option<String> {
        (!t.is_open()).then(|| self.c.show(t))
    }

    /// نوع متغير بمكان تعريفه. None إن لم نعرفه.
    pub fn var(&self, at: Span) -> Option<String> {
        self.seen.vars.get(&at).and_then(|t| self.known(t))
    }

    /// كل متغير عرفنا نوعه، ومكان تعريفه.
    pub fn vars(&self) -> Vec<(Span, String)> {
        let all = self.seen.vars.iter();
        let useful = all.filter(|(_, t)| !matches!(t, Ty::Func(_) | Ty::Class(_) | Ty::Module(_)));
        useful
            .filter_map(|(at, t)| Some((*at, self.known(t)?)))
            .collect()
    }

    /// القيم التي أُعطيت بلا اسم، واسم المعامل الذي أخذ كلاً منها.
    pub fn given(&self) -> &[(Span, String)] {
        &self.seen.given
    }

    pub fn named(&self) -> &[(Ident, Option<Span>)] {
        &self.seen.named
    }

    /// كل اسم بعد نقطة، وما هو. None: لم نعرف نوع ما قبل النقطة.
    pub fn attrs(&self) -> Vec<(Ident, Option<Attr>)> {
        let mut out: Vec<(Ident, Option<Attr>)> = vec![];
        for (name, on) in &self.seen.attrs {
            // اتحاد قد يشير إلى اسمين مختلفين، فلا نختار أحدهما.
            let mut all = on.parts().iter().filter(|t| **t != Ty::Null);
            let found = match (all.next(), all.next()) {
                (Some(one), None) => self.target(one, name.sym),
                _ => None,
            };
            match out.iter_mut().rev().find(|(n, _)| n.span == name.span) {
                Some((_, old)) => *old = old.take().or(found),
                None => out.push((*name, found)),
            }
        }
        out
    }

    fn target(&self, on: &Ty, name: Symbol) -> Option<Attr> {
        match on {
            Ty::Module(id) => Some(Attr::Module(*id, name)),
            Ty::Object(id) | Ty::Class(id) => self.place(*id, name),
            t => {
                let (ty, real) = method_owner(t);
                real.then_some(Attr::Builtin(ty))
            }
        }
    }

    /// أقرب تعريف للاسم في الصنف وأصوله، وأبعد تعريف.
    fn place(&self, class: usize, name: Symbol) -> Option<Attr> {
        let line = self.c.line(class);
        let mut all = line
            .iter()
            .filter_map(|c| self.c.classes[*c].places.get(&name).copied());
        let at = all.next()?;
        Some(Attr::Member {
            at,
            root: all.next_back().unwrap_or(at),
        })
    }

    /// كل دالة وحقل في أصناف الوحدة المفحوصة: مكان تعريفه، والتعريف الأبعد في أصوله.
    pub fn members_defined(&self) -> Vec<(Symbol, Span, Span, EntryKind)> {
        let mut out = vec![];
        for id in self.c.class_ids.values() {
            let class = &self.c.classes[*id];
            for (name, at) in &class.places {
                let kind = match class.members.get(name) {
                    Some(Member::Method(_)) => EntryKind::Method,
                    _ => EntryKind::Field,
                };
                if let Some(Attr::Member { root, .. }) = self.place(*id, *name) {
                    out.push((*name, *at, root, kind));
                }
            }
        }
        out
    }

    /// توقيع دالة أو صنف بمكان تعريف اسمه.
    pub fn signature_at(&self, at: Span) -> Option<Signature> {
        if let Some(t) = self.seen.vars.get(&at) {
            return self.callable(t);
        }
        let mut classes = self.c.classes.iter();
        let ty = classes.find_map(|c| {
            let (name, _) = c.places.iter().find(|(_, p)| **p == at)?;
            match c.members.get(name)? {
                Member::Method(t) | Member::Value(t) => Some(t),
            }
        })?;
        self.callable(ty)
    }

    /// نوع حقل بمكان تعريفه.
    pub fn field_type(&self, at: Span) -> Option<String> {
        let mut classes = self.c.classes.iter().enumerate();
        let (id, name) = classes.find_map(|(id, c)| {
            let (name, _) = c.places.iter().find(|(_, p)| **p == at)?;
            Some((id, *name))
        })?;
        let ty = match self.c.classes[id].members.get(&name) {
            Some(Member::Value(t)) => t.clone(),
            Some(Member::Method(_)) => return None,
            None => self.c.field(id, name)?,
        };
        self.known(&ty)
    }

    /// أضيق تعبير ينتهي عند هذا الموضع: ما قبل النقطة.
    fn ending(&self, end: u32) -> Option<&Ty> {
        let all = self.seen.exprs.iter().filter(|(s, _)| s.end == end);
        all.max_by_key(|(s, _)| s.end - s.start).map(|(_, t)| t)
    }

    /// ما يصلح بعد نقطة سبقها تعبير ينتهي عند `end`، ونوع التعبير.
    pub fn members(&self, end: u32) -> Option<(String, Vec<Entry>)> {
        let on = self.ending(end)?.clone();
        let mut out = vec![];
        for t in on.parts() {
            match t {
                Ty::Object(id) | Ty::Class(id) => self.class_members(*id, &mut out),
                t => {
                    let (ty, real) = method_owner(t);
                    let known = self.c.cx.methods.iter().find(|m| real && m.ty == ty);
                    let names = known.map_or(&[][..], |m| &m.names);
                    let names = names.iter().map(|n| {
                        let sym = self.c.cx.names.find(n);
                        sym.map_or(n.as_str(), |s| self.c.cx.names.shown(s))
                    });
                    out.extend(names.map(|n| Entry {
                        name: n.to_owned(),
                        kind: EntryKind::Method,
                        detail: ty.to_owned(),
                        at: None,
                    }));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|e: &Entry| seen.insert(e.name.clone()));
        Some((self.c.show(&on), out))
    }

    /// الوحدة التي ينتهي اسمها عند `end`.
    pub fn module_at(&self, end: u32) -> Option<ModuleId> {
        match self.ending(end)? {
            Ty::Module(id) => Some(*id),
            _ => None,
        }
    }

    fn class_members(&self, id: usize, out: &mut Vec<Entry>) {
        for c in self.c.line(id) {
            let class = &self.c.classes[c];
            let mut names: Vec<_> = class.places.iter().collect();
            names.sort_by_key(|(_, at)| (at.file.0, at.start));
            for (sym, at) in names {
                let name = self.c.cx.sm.text(*at).to_owned();
                if out.iter().any(|e| e.name == name) {
                    continue;
                }
                let (kind, detail) = match class.members.get(sym) {
                    Some(Member::Method(Ty::Func(sig))) => {
                        (EntryKind::Method, self.signature(sig).label())
                    }
                    Some(Member::Method(_)) => (EntryKind::Method, String::new()),
                    Some(Member::Value(t)) => (EntryKind::Field, self.known(t).unwrap_or_default()),
                    None => {
                        let t = self.c.field(id, *sym).unwrap_or(Ty::Any);
                        (EntryKind::Field, self.known(&t).unwrap_or_default())
                    }
                };
                out.push(Entry {
                    name,
                    kind,
                    detail,
                    at: Some(*at),
                });
            }
        }
    }

    fn signature(&self, sig: &Sig) -> Signature {
        let params = sig.params.iter().map(|p| {
            let star = match p.kind {
                ParamKind::Normal => "",
                ParamKind::Star => "*",
                ParamKind::DoubleStar => "**",
            };
            let ty = self.known(&p.ty).map(|t| format!(": {t}"));
            let default = if p.optional { " = …" } else { "" };
            let ty = ty.unwrap_or_default();
            (format!("{star}{}{ty}{default}", p.name), p.name.clone())
        });
        Signature {
            name: sig.name.clone(),
            params: params.collect(),
            rest: sig.params.iter().position(|p| p.kind == ParamKind::Star),
            ret: self.known(&sig.ret),
        }
    }

    /// توقيع ما يُستدعى باسم ينتهي عند `end`.
    pub fn call(&self, end: u32) -> Option<Signature> {
        let (_, t) = self.seen.calls.iter().find(|(s, _)| s.end == end)?;
        self.callable(t)
    }

    fn callable(&self, t: &Ty) -> Option<Signature> {
        match t {
            Ty::Func(sig) => Some(self.signature(sig)),
            Ty::Class(id) => {
                let name = self.c.classes[*id].name.clone();
                let init = self.c.cx.names.find("بناء");
                let init = init.and_then(|n| self.c.member(*id, n));
                let sig = match init {
                    Some(Member::Method(Ty::Func(sig))) => self.signature(&sig),
                    _ => Signature::default(),
                };
                Some(Signature {
                    name,
                    ret: None,
                    ..sig
                })
            }
            _ => None,
        }
    }
}
