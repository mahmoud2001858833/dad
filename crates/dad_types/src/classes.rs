//! ما نعرفه عن كل صنف: أصله، ودواله، وأسماء حقوله. والعلاقة بين الأنواع التي فيها أصناف.

use crate::ty::Ty;
use crate::{Checker, Key};
use dad_ast::walk::{walk_expr, walk_stmt, Visitor};
use dad_ast::*;
use dad_lexer::normalize_ident;
use dad_span::{Span, Symbol};
use std::collections::{HashMap, HashSet};

pub(crate) struct Class {
    pub name: String,
    pub parent: Option<usize>,
    /// أصله ليس صنفاً نعرفه، أو زخرفه شيء، فقد يكون فيه ما لا نراه.
    pub open: bool,
    /// الدوال، والخصائص المصرح بنوعها، ومتغيرات الصنف.
    pub members: HashMap<Symbol, Member>,
    /// كل اسم أُسند على الكائن في أي دالة من الصنف.
    pub fields: HashSet<Symbol>,
    /// أول مكان كُتب فيه كل اسم منها.
    pub places: HashMap<Symbol, Span>,
}

#[derive(Clone, PartialEq)]
pub(crate) enum Member {
    /// تُستدعى على الكائن.
    Method(Ty),
    /// تُقرأ كأنها حقل: متغير صنف، أو @خاصية، أو @ثابتة.
    Value(Ty),
}

/// أسماء تُسند على شيء بعد نقطة: ذات.س = ...
struct Fields<'a>(&'a mut HashMap<Symbol, Span>);

impl Visitor for Fields<'_> {
    fn stmt(&mut self, s: &Stmt) {
        let mut target = |e: &Expr| {
            if let ExprKind::Attr { name, .. } = &e.kind {
                self.0.entry(name.sym).or_insert(name.span);
            }
        };
        match &s.kind {
            StmtKind::Assign { target: t, .. } => target(t),
            StmtKind::AssignMany { targets, .. } => targets.iter().for_each(target),
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn expr(&mut self, e: &Expr) {
        walk_expr(self, e);
    }
}

impl Checker<'_> {
    pub(crate) fn builtin_errors(&mut self) {
        for (name, parent) in self.cx.errors {
            let parent = self.error_ids.get(&normalize_ident(parent)).copied();
            self.error_ids
                .insert(normalize_ident(name), self.classes.len());
            self.classes.push(Class {
                name: (*name).to_owned(),
                parent,
                open: true,
                members: HashMap::new(),
                fields: HashSet::new(),
                places: HashMap::new(),
            });
        }
    }

    pub(crate) fn class_id(&mut self, c: &ClassDecl) -> usize {
        if let Some(id) = self.class_ids.get(&c.name.span) {
            return *id;
        }
        let id = self.classes.len();
        self.class_ids.insert(c.name.span, id);
        self.classes.push(Class {
            name: self.text(c.name).to_owned(),
            parent: None,
            open: true,
            members: HashMap::new(),
            fields: HashSet::new(),
            places: HashMap::new(),
        });
        id
    }

    /// يملأ ما في الصنف. أنواع الدوال تذكر أصنافاً أخرى، فلا يُستدعى قبل تعريفها كلها.
    pub(crate) fn fill_class(&mut self, c: &ClassDecl) {
        let id = self.class_id(c);
        let parent = match c.parent.as_ref().map(|p| &p.kind) {
            None => Some(None),
            Some(ExprKind::Name(n)) => match self.var(n.sym).cloned() {
                Some(v) => match self.var_type(&v) {
                    Ty::Class(p) if p != id => Some(Some(p)),
                    _ => None,
                },
                None => self.error_ids.get(self.plain(n.sym)).map(|p| Some(*p)),
            },
            Some(_) => None,
        };
        let mut members = HashMap::new();
        let mut fields = HashMap::new();
        let mut places = HashMap::new();
        for s in &c.body.stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) => {
                    Fields(&mut fields).block(&f.body);
                    let Some(name) = f.name else { continue };
                    let member = self.method_type(f);
                    places.entry(name.sym).or_insert(name.span);
                    // خاصية ولها دالة ضبط بالاسم نفسه: النوع من الأولى.
                    members.entry(name.sym).or_insert(member);
                }
                StmtKind::VarDecl { name, ty, .. } => {
                    let ty = match ty {
                        Some(t) => self.silently(|c| c.resolve(t)),
                        None => Ty::Any,
                    };
                    places.entry(name.sym).or_insert(name.span);
                    members.insert(name.sym, Member::Value(ty));
                }
                StmtKind::VarUnpack { pattern, .. } => {
                    let all = pattern.names.iter();
                    members.extend(all.map(|n| (n.sym, Member::Value(Ty::Any))));
                }
                StmtKind::ClassDecl(inner) => {
                    members.insert(inner.name.sym, Member::Value(Ty::Any));
                }
                _ => {}
            }
        }
        let class = &mut self.classes[id];
        class.open = parent.is_none() || !c.decorators.is_empty();
        class.parent = parent.flatten();
        class.members = members;
        // ما أُضيف إليه من خارجه في مرور سابق يبقى.
        class.fields.extend(fields.keys());
        fields.extend(places);
        class.places = fields;
    }

    fn method_type(&mut self, f: &FuncDecl) -> Member {
        let whole = |c: &mut Self| c.silently(|c| c.func_type(f, true));
        let decorator = match &f.decorators[..] {
            [] => return Member::Method(whole(self)),
            [one] => match &one.kind {
                ExprKind::Name(n) if self.var(n.sym).is_none() => self.plain(n.sym),
                _ => "",
            },
            _ => "",
        };
        Member::Value(match decorator {
            "خاصية" => match whole(self) {
                Ty::Func(f) if f.standard => f.ret.expected(),
                Ty::Func(f) => f.ret.clone(),
                _ => Ty::Any,
            },
            _ => Ty::Any,
        })
    }

    /// الصنف ثم أصوله.
    pub(crate) fn line(&self, id: usize) -> Vec<usize> {
        let mut out = vec![id];
        let mut next = self.classes[id].parent;
        while let Some(p) = next {
            // وراثة دائرية يرفضها التنفيذ، ولا نعلق فيها.
            if out.contains(&p) {
                break;
            }
            out.push(p);
            next = self.classes[p].parent;
        }
        out
    }

    pub(crate) fn is_open_class(&self, id: usize) -> bool {
        self.line(id).iter().any(|c| self.classes[*c].open)
    }

    pub(crate) fn member(&self, id: usize, name: Symbol) -> Option<Member> {
        let mut line = self.line(id).into_iter();
        line.find_map(|c| self.classes[c].members.get(&name).cloned())
    }

    /// نوع حقل من كل ما أُسند إليه. None: لا أحد يصنعه.
    pub(crate) fn field(&self, id: usize, name: Symbol) -> Option<Ty> {
        if self.loose.contains(&name) {
            return Some(Ty::Any);
        }
        let line = self.line(id);
        let own = line.iter().any(|c| self.classes[*c].fields.contains(&name));
        // صنف فرعي قد يضيف ما يستعمله أصله.
        let below = || {
            (0..self.classes.len()).any(|c| {
                let known = &self.classes[c];
                let has = known.fields.contains(&name) || known.members.contains_key(&name);
                has && self.line(c).contains(&id)
            })
        };
        if own {
            let types = line.iter().map(|c| self.inferred(Key::Field(*c, name)));
            // ما أُسند في وحدة أخرى لم نمر عليه.
            return Some(match types.fold(Ty::Unknown, Ty::join) {
                Ty::Unknown if self.frozen || self.report => Ty::Any,
                Ty::Union(_) => Ty::Any,
                t => t,
            });
        }
        below().then_some(Ty::Any)
    }

    /// هل يضيف هذا الإسناد حقلاً جديداً من خارج الصنف؟ التنفيذ يرفضه.
    pub(crate) fn is_new_field(&self, on: &Ty, name: Symbol) -> bool {
        let Ty::Object(id) = on else { return false };
        let free = |c: &usize| {
            let mut names = self.classes[*c].members.keys();
            names.any(|n| self.plain(*n) == "حقول_حرة")
        };
        self.inside == 0
            && !self.is_open_class(*id)
            && self.member(*id, name).is_none()
            && self.field(*id, name).is_none()
            && !self.line(*id).iter().any(free)
    }

    pub(crate) fn set_field(&mut self, on: &Ty, name: Symbol, ty: Ty) {
        // اتحاد في حقل لا نستطيع تضييقه بشرط، فلا نحكم عليه.
        let ty = match ty {
            Ty::Union(_) => Ty::Any,
            t => t,
        };
        match on {
            Ty::Object(id) | Ty::Class(id) => {
                let id = *id;
                let line = self.line(id);
                let holder = line.iter().rev().copied();
                let mut holder = holder.filter(|c| self.classes[*c].fields.contains(&name));
                let holder = holder.next().unwrap_or(id);
                self.classes[holder].fields.insert(name);
                self.note(Key::Field(holder, name), ty);
            }
            Ty::Unknown => {}
            _ => {
                self.loose.insert(name);
            }
        }
    }

    // ───── العلاقة بين الأنواع ─────

    /// هل تصلح قيمة من النوع `a` حيث نتوقع `b`؟
    pub(crate) fn fits(&self, a: &Ty, b: &Ty) -> bool {
        match (a, b) {
            (a, b) if a.is_open() || b.is_open() => true,
            (Ty::Union(all), b) => all.iter().all(|a| self.fits(a, b)),
            (a, Ty::Union(all)) => all.iter().any(|b| self.fits(a, b)),
            (Ty::Int, Ty::Float) => true,
            (Ty::List(a), Ty::List(b))
            | (Ty::Set(a), Ty::Set(b))
            | (Ty::Iter(a), Ty::Iter(b))
            | (Ty::Task(a), Ty::Task(b)) => self.fits(a, b),
            (Ty::Dict(a, x), Ty::Dict(b, y)) => self.fits(a, b) && self.fits(x, y),
            (Ty::Tuple(None), Ty::Tuple(_)) | (Ty::Tuple(_), Ty::Tuple(None)) => true,
            (Ty::Tuple(Some(a)), Ty::Tuple(Some(b))) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.fits(a, b))
            }
            (Ty::Object(a), Ty::Object(b)) => {
                let line = self.line(*a);
                // صنف مدمج نعرف أصوله كلها، وما أصله مجهول لا نحكم عليه.
                let unsure = line
                    .iter()
                    .any(|c| self.classes[*c].open && !self.error_ids.values().any(|e| e == c));
                line.contains(b) || unsure
            }
            // كائن من صنف يرث نوعاً مدمجاً يصلح مكانه.
            (Ty::Object(a), _) => {
                let unsure =
                    |c: &usize| self.classes[*c].open && !self.error_ids.values().any(|e| e == c);
                self.line(*a).iter().any(unsure)
            }
            (Ty::Func(_), Ty::Func(_)) => true,
            (a, b) => a == b,
        }
    }

    pub(crate) fn show(&self, t: &Ty) -> String {
        let one = |name: &str, t: &Ty| match t.is_open() {
            true => name.to_owned(),
            false => format!("{name}[{}]", self.show(t)),
        };
        match t {
            Ty::Unknown | Ty::Any => "أي".into(),
            Ty::Null => "عدم".into(),
            Ty::Bool => "منطقي".into(),
            Ty::Int => "صحيح".into(),
            Ty::Float => "عشري".into(),
            Ty::Str => "نص".into(),
            Ty::Range => "مدى".into(),
            Ty::Bytes => "بايتات".into(),
            Ty::List(t) => one("قائمة", t),
            Ty::Set(t) => one("مجموعة", t),
            Ty::Iter(t) => one("مكرر", t),
            Ty::Dict(k, v) if k.is_open() && v.is_open() => "قاموس".into(),
            Ty::Dict(k, v) => format!("قاموس[{}، {}]", self.show(k), self.show(v)),
            Ty::Tuple(None) => "صف".into(),
            Ty::Tuple(Some(all)) => format!("صف[{}]", self.list(all, "، ")),
            Ty::Task(t) => format!("عملية لم تُنتظر، ناتجها {}", self.show(t)),
            Ty::Func(f) => format!("دالة {}", f.name),
            Ty::Object(id) => self.classes[*id].name.clone(),
            Ty::Class(id) => format!("الصنف {} نفسه", self.classes[*id].name),
            Ty::Module(_) => "وحدة".into(),
            Ty::Union(all) => self.list(all, " | "),
        }
    }

    fn list(&self, all: &[Ty], between: &str) -> String {
        let all: Vec<_> = all.iter().map(|t| self.show(t)).collect();
        all.join(between)
    }
}
