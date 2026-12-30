//! المحلل الدلالي: يربط كل اسم بتعريفه قبل التنفيذ.
//!
//! النطاق معجمي: الاسم يشير إلى أقرب تعريف في مكان كتابته، لا في وقت تنفيذه. لكل استعمال نحسب
//! كم نطاقاً نصعد وأي خانة نقرأ، فيصل المفسّر إلى القيمة مباشرة. وبهذا نكتشف أخطاء الأسماء
//! كلها قبل أن يبدأ البرنامج، حتى في الفروع التي لا تُنفَّذ.
//!
//! القاعدة المشتركة مع المفسّر: الكتلة التي لا تعرّف أسماء (`slots == 0`) لا نطاق لها، فلا تُعدّ.

mod names;

use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{Interner, SourceMap, Span, Symbol};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Var,
    Const,
    Func,
    Class,
    Import,
    Param,
    /// متغير حلقة، أو اسم الخطأ في «التقط».
    Loop,
}

/// اسم معرّف في مستوى الوحدة الأعلى.
#[derive(Clone, Debug)]
pub struct Global {
    pub slot: u32,
    pub kind: Kind,
    pub span: Span,
}

/// أسماء المستوى الأعلى لوحدة. تبقى بين مدخلات الطرفية التفاعلية.
#[derive(Clone, Debug, Default)]
pub struct ModuleScope {
    pub names: HashMap<Symbol, Global>,
    pub count: u32,
}

/// تعريف لم يُستعمل، ليحكم عليه المدقق.
#[derive(Clone, Debug)]
pub struct Unused {
    pub name: Ident,
    pub kind: Kind,
    pub top_level: bool,
}

/// اسم حجب اسماً آخر.
#[derive(Clone, Debug)]
pub struct Shadow {
    pub name: Ident,
    /// None إن كان المحجوب اسماً مدمجاً.
    pub outer: Option<Span>,
}

/// ما يشير إليه اسم مكتوب في البرنامج.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// مكان تعريفه في الملف نفسه.
    Def(Span),
    Builtin,
}

/// تعريف في الملف، لخادم اللغة.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub name: Ident,
    pub kind: Kind,
    /// أين يُرى الاسم. None لأسماء المستوى الأعلى.
    pub scope: Option<Span>,
}

#[derive(Default)]
pub struct Facts {
    /// كل تعريف وكل استعمال، بترتيب المرور. فارغان إلا إن طُلب الفهرس.
    pub defs: Vec<Def>,
    pub uses: Vec<(Ident, Target)>,
    pub unused: Vec<Unused>,
    pub shadows: Vec<Shadow>,
    /// كل اسم يبدأ بواو وباقيه اسم معروف في مكانه.
    pub stuck_waw: Vec<Ident>,
}

pub struct Context<'a> {
    pub sm: &'a SourceMap,
    pub names: &'a Interner,
    /// الأسماء المدمجة، ورقم كل منها مكانه في الجدول.
    pub builtins: &'a HashMap<Symbol, u32>,
    /// في الطرفية التفاعلية يجوز تعريف الاسم من جديد.
    pub interactive: bool,
    /// سجّل كل اسم وما يشير إليه.
    pub index: bool,
}

/// يحلل وحدة كاملة، ويكتب في كل اسم مكان قيمته.
pub fn resolve(
    program: &mut Program,
    module: &mut ModuleScope,
    cx: &Context<'_>,
) -> (Vec<Diagnostic>, Facts) {
    let mut r = Resolver {
        cx,
        module,
        used: vec![],
        ready: HashMap::new(),
        scopes: vec![],
        functions: vec![],
        method: vec![],
        members: vec![],
        bodies: vec![],
        around: None,
        diags: vec![],
        unassigned: HashSet::new(),
        facts: Facts::default(),
    };
    r.program(program);
    (r.diags, r.facts)
}

struct Local {
    sym: Symbol,
    kind: Kind,
    name: Ident,
    /// مررنا على تعريفه، فيجوز استعماله في الدالة نفسها.
    ready: bool,
    used: bool,
}

struct Scope {
    locals: Vec<Local>,
    /// رقم الدالة التي يقع فيها. ٠ لخارج الدوال.
    function: usize,
    /// حجم النطاق المحجوز سلفاً، لأن العمق يعتمد على كونه فارغاً أو لا.
    size: usize,
}

/// ما صرّحت به الدالة بـ «خارجي» و«عام».
#[derive(Default)]
struct Declared {
    outer: Vec<Symbol>,
    global: Vec<Symbol>,
}

/// أين نحن من أقرب دالة؟
#[derive(Clone, Copy, PartialEq, Eq)]
enum Body {
    /// جسم دالة. هل رأينا فيه «أنتج»؟
    Normal {
        yields: bool,
    },
    Async,
    /// قيمة افتراضية أو تعبير كسول: تُحسب خارج الدالة التي كُتبت فيها.
    Closed(&'static str),
}

struct Resolver<'a> {
    cx: &'a Context<'a>,
    module: &'a mut ModuleScope,
    /// استُعمل اسم المستوى الأعلى ذو الخانة نفسها.
    used: Vec<Symbol>,
    /// أسماء المستوى الأعلى التي لم نصل إلى تعريفها بعد، ومكان التعريف.
    ready: HashMap<Symbol, Span>,
    scopes: Vec<Scope>,
    functions: Vec<Declared>,
    /// هل كل دالة محيطة دالة صنف (فيعمل فيها «الأصل»)؟
    method: Vec<bool>,
    /// دوال الأصناف المحيطة، لمن نسي «ذات.» قبل إحداها.
    members: Vec<Vec<Symbol>>,
    /// ما يجوز في الدالة الحالية من «أنتج» و«انتظر».
    bodies: Vec<Body>,
    /// الجزء من الملف الذي نفتح فيه النطاق التالي، للفهرس.
    around: Option<Span>,
    diags: Vec<Diagnostic>,
    /// أُسند إليها ولم تُعرَّف، وقلنا ذلك.
    unassigned: HashSet<Symbol>,
    facts: Facts,
}

enum Found {
    Local { index: usize, slot: usize },
    Global(Global),
    Builtin(u32),
    IsMain,
}

impl Resolver<'_> {
    fn shown(&self, span: Span) -> String {
        self.cx.sm.text(span).to_owned()
    }

    fn function(&self) -> usize {
        self.functions.len()
    }

    // ───── التعريفات ─────

    fn program(&mut self, p: &mut Program) {
        let mut declared = vec![];
        for s in &p.stmts {
            declarations(s, &mut declared);
        }
        // المزخرف يعمل عند الوصول إلى الدالة، فلا تكون جاهزة قبله.
        let late: Vec<Symbol> = p.stmts.iter().filter_map(decorated).collect();
        let mut fresh: Vec<Ident> = vec![];
        for (name, kind) in declared {
            let old = fresh.iter().find(|n| n.sym == name.sym).copied();
            let is_func = matches!(kind, Kind::Func) && !late.contains(&name.sym);
            if let Some(first) = old {
                if self.is_blank(name) {
                    continue;
                }
                let was = self.module.names.get(&name.sym).map(|g| g.kind);
                self.redefined(name, first.span, was);
                continue;
            }
            fresh.push(name);
            self.defined(name, kind, None);
            if self.cx.builtins.contains_key(&name.sym) {
                self.facts.shadows.push(Shadow { name, outer: None });
            }
            let slot = match self.module.names.get(&name.sym) {
                Some(g) => g.slot,
                None => {
                    self.module.count += 1;
                    self.module.count - 1
                }
            };
            self.module.names.insert(
                name.sym,
                Global {
                    slot,
                    kind,
                    span: name.span,
                },
            );
            // دوال المستوى الأعلى مرفوعة: تُستدعى ولو كُتبت بعد مكان الاستدعاء.
            if !is_func {
                self.ready.insert(name.sym, name.span);
            }
        }
        for s in &mut p.stmts {
            self.stmt(s);
        }
        for name in fresh {
            if !self.used.contains(&name.sym) {
                if let Some(g) = self.module.names.get(&name.sym) {
                    self.facts.unused.push(Unused {
                        name,
                        kind: g.kind,
                        top_level: true,
                    });
                }
            }
        }
    }

    fn redefined(&mut self, name: Ident, first: Span, kind: Option<Kind>) {
        let shown = self.shown(name.span);
        let mut d = Diagnostic::error(ErrorCode::REDEFINED, format!("«{shown}» معرّف مسبقاً"))
            .label(name.span, "تعريف ثانٍ للاسم نفسه")
            .secondary(first, "عُرّف أول مرة هنا");
        if matches!(kind, Some(Kind::Var | Kind::Param | Kind::Loop)) {
            d = d.help(format!("لتغيير قيمته احذف الكلمة الأولى: {shown} = ..."));
        }
        self.diags.push(d.help("أو اختر اسماً مختلفاً"));
    }

    /// يفتح نطاقاً فيه أسماء جاهزة (معاملات أو متغير حلقة)، ثم أسماء تعرّفها `stmts`.
    fn open(&mut self, given: &mut [(&mut Ident, Kind)], stmts: &[Stmt]) {
        let mut locals: Vec<Local> = vec![];
        let mut later = vec![];
        for s in stmts {
            declarations(s, &mut later);
        }
        let mut fresh = vec![];
        for (name, kind) in given.iter_mut() {
            fresh.push((**name, *kind, true));
        }
        fresh.extend(later.into_iter().map(|(n, k)| (n, k, false)));
        for (name, kind, ready) in fresh {
            if let Some(first) = locals.iter().find(|l| l.sym == name.sym) {
                let (at, was) = (first.name.span, first.kind);
                if !self.is_blank(name) {
                    self.redefined(name, at, Some(was));
                }
                continue;
            }
            self.note_shadow(name);
            self.defined(name, kind, self.around);
            locals.push(Local {
                sym: name.sym,
                kind,
                name,
                ready,
                used: false,
            });
        }
        let scope = Scope {
            function: self.function(),
            size: locals.len(),
            locals,
        };
        self.scopes.push(scope);
        for (name, _) in given {
            self.place(name);
        }
    }

    /// «_» اسم لما لا نحتاجه، فيجوز تكراره.
    fn is_blank(&self, name: Ident) -> bool {
        self.cx.names.resolve(name.sym) == "_"
    }

    fn note_shadow(&mut self, name: Ident) {
        let shown = self.cx.names.resolve(name.sym);
        if shown == "_" || shown == "ذات" {
            return;
        }
        let outer = match self.find(name.sym) {
            Some(Found::Local { index, slot }) => Some(self.scopes[index].locals[slot].name.span),
            Some(Found::Global(g)) => Some(g.span),
            Some(Found::Builtin(_)) => None,
            _ => return,
        };
        self.facts.shadows.push(Shadow { name, outer });
    }

    /// يغلق النطاق، ويرجع حجمه.
    fn close(&mut self) -> u32 {
        let Some(scope) = self.scopes.pop() else {
            return 0;
        };
        for l in &scope.locals {
            if !l.used {
                self.facts.unused.push(Unused {
                    name: l.name,
                    kind: l.kind,
                    top_level: false,
                });
            }
        }
        scope.size as u32
    }

    /// يكتب في اسم التعريف مكانه، ويعلن أنه صار جاهزاً. النطاق الحالي هو نطاقه دائماً.
    fn place(&mut self, name: &mut Ident) {
        if let Some(scope) = self.scopes.last_mut() {
            if let Some(slot) = scope.locals.iter().position(|l| l.sym == name.sym) {
                scope.locals[slot].ready = true;
                name.res = Res::Local {
                    depth: 0,
                    slot: slot as u32,
                };
            }
            return;
        }
        self.ready.remove(&name.sym);
        if let Some(g) = self.module.names.get(&name.sym) {
            name.res = Res::Global(g.slot);
        }
    }

    // ───── الفهرس ─────

    fn defined(&mut self, name: Ident, kind: Kind, scope: Option<Span>) {
        if self.cx.index {
            self.facts.defs.push(Def { name, kind, scope });
        }
    }

    fn used_at(&mut self, name: Ident) {
        if !self.cx.index {
            return;
        }
        let target = match self.find(name.sym) {
            Some(Found::Local { index, slot }) => {
                Target::Def(self.scopes[index].locals[slot].name.span)
            }
            Some(Found::Global(g)) => Target::Def(g.span),
            Some(Found::Builtin(_)) => Target::Builtin,
            Some(Found::IsMain) | None => return,
        };
        self.facts.uses.push((name, target));
    }

    /// أسماء الأنواع المكتوبة. لا يُبلَّغ هنا عن المجهول منها، فهو من عمل `dad check`.
    fn hint(&mut self, t: &mut TypeExpr) {
        if let Some(n) = &mut t.name {
            match self.find(n.sym) {
                Some(Found::Global(g)) => {
                    n.res = Res::Global(g.slot);
                    self.used.push(n.sym);
                }
                // صنف معرّف داخل دالة أو كتلة: لا نتحقق منه وقت التشغيل.
                Some(Found::Local { index, slot }) => self.scopes[index].locals[slot].used = true,
                Some(Found::IsMain) => {}
                Some(Found::Builtin(i)) => {
                    t.basic = Basic::named(self.cx.names.resolve(n.sym));
                    if t.basic.is_none() {
                        n.res = Res::Builtin(i);
                    }
                }
                None => t.basic = Basic::named(self.cx.names.resolve(n.sym)),
            }
            if self.cx.index {
                self.used_at(*n);
            }
        }
        t.args.iter_mut().for_each(|a| self.hint(a));
    }

    fn within(&mut self, start: Span, end: Option<Span>) {
        self.around = Some(match end {
            Some(e) => Span {
                end: e.start,
                ..start
            },
            None => start,
        });
    }

    // ───── البحث ─────

    fn find(&self, sym: Symbol) -> Option<Found> {
        let global = self
            .functions
            .last()
            .is_some_and(|f| f.global.contains(&sym));
        if !global {
            for (index, s) in self.scopes.iter().enumerate().rev() {
                if let Some(slot) = s.locals.iter().position(|l| l.sym == sym) {
                    return Some(Found::Local { index, slot });
                }
            }
        }
        if let Some(g) = self.module.names.get(&sym) {
            return Some(Found::Global(g.clone()));
        }
        if self.cx.names.resolve(sym) == "__رئيسي__" {
            return Some(Found::IsMain);
        }
        self.cx.builtins.get(&sym).map(|i| Found::Builtin(*i))
    }

    /// عدد النطاقات غير الفارغة بين النطاق الحالي والنطاق `index`.
    fn distance(&self, index: usize) -> u32 {
        self.scopes[index + 1..]
            .iter()
            .filter(|s| s.size > 0)
            .count() as u32
    }

    fn name(&mut self, name: &mut Ident, called: bool) {
        self.used_at(*name);
        let Some(found) = self.find(name.sym) else {
            if self.unassigned.contains(&name.sym) {
                return;
            }
            let d = self.undefined(*name, called);
            self.diags.push(d);
            return;
        };
        let shown = self.cx.names.resolve(name.sym);
        if let Some(rest) = shown.strip_prefix('و') {
            let known = self.cx.names.find(rest).and_then(|s| self.find(s));
            if matches!(known, Some(Found::Local { .. } | Found::Global(_))) {
                self.facts.stuck_waw.push(*name);
            }
        }
        match found {
            Found::Local { index, slot } => {
                let depth = self.distance(index);
                let function = self.function();
                let scope = &mut self.scopes[index];
                let l = &mut scope.locals[slot];
                l.used = true;
                let early = !l.ready && scope.function == function;
                let defined = l.name.span;
                if early {
                    self.used_early(*name, defined);
                }
                name.res = Res::Local {
                    depth,
                    slot: slot as u32,
                };
            }
            Found::Global(g) => {
                self.used.push(name.sym);
                if self.functions.is_empty() {
                    if let Some(defined) = self.ready.get(&name.sym).copied() {
                        self.used_early(*name, defined);
                    }
                }
                name.res = Res::Global(g.slot);
            }
            Found::Builtin(i) => name.res = Res::Builtin(i),
            Found::IsMain => name.res = Res::IsMain,
        }
    }

    fn used_early(&mut self, name: Ident, defined: Span) {
        let shown = self.shown(name.span);
        self.diags.push(
            Diagnostic::error(
                ErrorCode::USED_EARLY,
                format!("«{shown}» مستعمل قبل تعريفه"),
            )
            .label(name.span, "ليست له قيمة هنا بعد")
            .secondary(defined, "يُعرَّف هنا")
            .help("انقل التعريف إلى ما قبل هذا السطر"),
        );
    }

    /// إسناد إلى اسم موجود: نتأكد أنه متغير، وأنه من هذه الدالة أو مصرّح به.
    fn assign_to(&mut self, name: &mut Ident) {
        self.used_at(*name);
        let shown = self.shown(name.span);
        let Some(found) = self.find(name.sym) else {
            let d = self
                .undefined(*name, false)
                .note(format!("لتعريف متغير جديد استخدم «متغير {shown} = ...»"));
            // مرة واحدة تكفي: كل استعمال بعدها سببه السطر نفسه.
            if self.unassigned.insert(name.sym) {
                self.diags.push(d);
            }
            return;
        };
        let f = self.functions.last();
        let (kind, defined, outside, early) = match &found {
            Found::Local { index, slot } => {
                let l = &self.scopes[*index].locals[*slot];
                let mine = self.scopes[*index].function == self.function();
                let allowed = mine || f.is_some_and(|f| f.outer.contains(&name.sym));
                let word = (!allowed).then_some("خارجي");
                (Some(l.kind), Some(l.name.span), word, mine && !l.ready)
            }
            Found::Global(g) => {
                let allowed = f.is_none_or(|f| f.global.contains(&name.sym));
                let early = f.is_none() && self.ready.contains_key(&name.sym);
                (
                    Some(g.kind),
                    Some(g.span),
                    (!allowed).then_some("عام"),
                    early,
                )
            }
            Found::Builtin(_) | Found::IsMain => (None, None, None, false),
        };
        let fixed = match kind {
            Some(Kind::Const) => Some("ثابت، فلا تتغير قيمته"),
            Some(Kind::Func) => Some("دالة، فلا يُسند إليها"),
            Some(Kind::Class) => Some("صنف، فلا يُسند إليه"),
            Some(Kind::Import) => Some("اسم مستورد، فلا يُسند إليه"),
            Some(_) => None,
            None => Some("ثابت، فلا تتغير قيمته"),
        };
        if let Some(why) = fixed {
            let mut d = Diagnostic::error(ErrorCode::CONST_ASSIGN, format!("«{shown}» {why}"))
                .label(name.span, "محاولة تغيير قيمة ثابت");
            d = match (defined, kind) {
                (Some(at), Some(Kind::Const)) => d
                    .secondary(at, "عُرّف ثابتاً هنا")
                    .help("إن كانت قيمته ستتغير، فعرّفه بكلمة «متغير» بدل «ثابت»"),
                (Some(at), _) => d.secondary(at, "عُرّف هنا").help("استخدم اسماً آخر للمتغير"),
                (None, _) => d.help(format!(
                    "«{shown}» دالة مدمجة. لاستخدام الاسم لنفسك: متغير {shown} = ..."
                )),
            };
            self.diags.push(d);
            return;
        }
        if let (Some(word), Some(at)) = (outside, defined) {
            self.diags.push(
                Diagnostic::error(
                    ErrorCode::OUTER_ASSIGN,
                    format!("«{shown}» معرّف خارج هذه الدالة"),
                )
                .label(name.span, "الإسناد هنا يحتاج تصريحاً")
                .secondary(at, "عُرّف هنا")
                .help(format!(
                    "لتغيير المتغير نفسه أضف في أول الدالة: {word} {shown}"
                ))
                .help(format!("لمتغير جديد خاص بالدالة: متغير {shown} = ...")),
            );
            return;
        }
        if let (true, Some(at)) = (early, defined) {
            self.used_early(*name, at);
        }
        name.res = match found {
            Found::Local { index, slot } => Res::Local {
                depth: self.distance(index),
                slot: slot as u32,
            },
            Found::Global(g) => Res::Global(g.slot),
            Found::Builtin(_) | Found::IsMain => Res::Unresolved,
        };
    }

    // ───── الجمل ─────

    fn block(&mut self, b: &mut Block) {
        self.block_with(&mut [], b);
    }

    fn block_with(&mut self, given: &mut [(&mut Ident, Kind)], b: &mut Block) {
        self.open(given, &b.stmts);
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
        b.slots = self.close();
    }

    fn stmt(&mut self, s: &mut Stmt) {
        let outside = self.around.replace(s.span);
        self.one_stmt(s);
        self.around = outside;
    }

    fn one_stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            StmtKind::VarDecl {
                name, value, ty, ..
            } => {
                ty.iter_mut().for_each(|t| self.hint(t));
                self.expr(value);
                self.place(name);
            }
            StmtKind::VarUnpack { pattern, value, .. } => {
                self.expr(value);
                pattern.names.iter_mut().for_each(|n| self.place(n));
            }
            StmtKind::Assign { target, op, value } => {
                self.expr(value);
                if op.is_some() {
                    if let ExprKind::Name(n) = &target.kind {
                        let mut read = *n;
                        let before = self.diags.len();
                        self.assign_target(target);
                        if self.diags.len() == before {
                            self.name(&mut read, false);
                            // الاسم مكتوب مرة واحدة، قراءةً وإسناداً.
                            if self.cx.index {
                                self.facts.uses.pop();
                            }
                        }
                        return;
                    }
                }
                self.assign_target(target);
            }
            StmtKind::AssignMany { targets, value } => {
                self.expr(value);
                targets.iter_mut().for_each(|t| self.assign_target(t));
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::If {
                branches,
                else_block,
            } => {
                let whole = s.span;
                let last = else_block.as_ref().and_then(|b| b.stmts.first());
                let last = last.map(|s| s.span);
                let starts: Vec<Span> = branches.iter().map(|(c, _)| c.span).collect();
                for (i, (cond, body)) in branches.iter_mut().enumerate() {
                    self.expr(cond);
                    let start = Span {
                        end: whole.end,
                        ..starts[i]
                    };
                    self.within(start, starts.get(i + 1).copied().or(last));
                    self.block(body);
                }
                if let Some(b) = else_block {
                    let start = last.unwrap_or(whole);
                    let start = Span {
                        end: whole.end,
                        ..start
                    };
                    self.within(start, None);
                    self.block(b);
                }
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::For {
                pattern,
                iter,
                body,
                is_async,
            } => {
                if *is_async {
                    self.awaits(s.span, "لكل غير_متزامن");
                }
                self.expr(iter);
                let mut given: Vec<_> = pattern.names.iter_mut().map(|n| (n, Kind::Loop)).collect();
                self.block_with(&mut given, body);
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Pass | StmtKind::Error => {}
            StmtKind::Return(e) => e.iter_mut().for_each(|e| self.expr(e)),
            StmtKind::Raise { value, cause } => {
                value.iter_mut().chain(cause).for_each(|e| self.expr(e));
            }
            StmtKind::FuncDecl(f) => {
                if let Some(f) = Rc::get_mut(f) {
                    f.decorators.iter_mut().for_each(|d| self.expr(d));
                    // الاسم جاهز قبل الجسم، فتستدعي الدالة نفسها.
                    if let Some(name) = &mut f.name {
                        self.place(name);
                    }
                    self.func(f, false);
                }
            }
            StmtKind::ClassDecl(c) => self.class(c),
            StmtKind::Try {
                body,
                handlers,
                finally,
            } => {
                self.block(body);
                for h in handlers {
                    self.expr(&mut h.error);
                    let mut given: Vec<_> = h.name.iter_mut().map(|n| (n, Kind::Loop)).collect();
                    self.block_with(&mut given, &mut h.body);
                }
                if let Some(b) = finally {
                    self.block(b);
                }
            }
            StmtKind::With {
                context,
                name,
                body,
                is_async,
            } => {
                if *is_async {
                    self.awaits(s.span, "مع غير_متزامن");
                }
                self.expr(context);
                let mut given: Vec<_> = name.iter_mut().map(|n| (n, Kind::Loop)).collect();
                self.block_with(&mut given, body);
            }
            StmtKind::Match { subject, cases } => {
                self.expr(subject);
                for c in cases {
                    let mut names = c.pattern.captures();
                    let mut given: Vec<_> = names.iter_mut().map(|n| (n, Kind::Loop)).collect();
                    self.open(&mut given, &c.body.stmts);
                    c.pattern.each_name(&mut |n| {
                        // البديل الثاني في «أ | ب» يستعمل الاسم الذي عرّفه الأول.
                        if !names.iter().any(|d| d.span == n.span) {
                            self.used_at(*n);
                        }
                        self.place(n);
                    });
                    c.pattern.exprs_mut(&mut |e| self.expr(e));
                    c.guard.iter_mut().for_each(|e| self.expr(e));
                    c.body.stmts.iter_mut().for_each(|s| self.stmt(s));
                    c.body.slots = self.close();
                }
            }
            StmtKind::Import(i) => match i {
                ImportStmt::Module { path, alias, .. } => {
                    if let Some(n) = alias.as_mut().or(path.first_mut()) {
                        self.place(n);
                    }
                }
                ImportStmt::Names { names, .. } => {
                    for n in names {
                        let bound = n.alias.as_mut().unwrap_or(&mut n.name);
                        self.place(bound);
                    }
                }
            },
            StmtKind::Nonlocal(names) => names.iter().for_each(|n| {
                self.used_at(*n);
                self.declare_outer(*n);
            }),
            StmtKind::Global(names) => names.iter().for_each(|n| {
                self.declare_global(*n);
                self.used_at(*n);
            }),
            StmtKind::Assert { cond, message } => {
                self.expr(cond);
                message.iter_mut().for_each(|e| self.expr(e));
            }
            StmtKind::Del(list) => {
                for e in list {
                    if matches!(e.kind, ExprKind::Name(_)) {
                        self.assign_target(e);
                    } else {
                        self.expr(e);
                    }
                }
            }
        }
    }

    fn assign_target(&mut self, target: &mut Expr) {
        match &mut target.kind {
            ExprKind::Name(n) => self.assign_to(n),
            _ => self.expr(target),
        }
    }

    fn declare_outer(&mut self, name: Ident) {
        let shown = self.shown(name.span);
        let bad = |why: &str, help: String| {
            Diagnostic::error(ErrorCode::BAD_SCOPE_DECL, why.to_owned())
                .label(name.span, "لا يصلح «خارجي» هنا")
                .help(help)
        };
        if self.functions.is_empty() {
            let d = bad(
                "«خارجي» خارج أي دالة",
                "«خارجي» تُكتب داخل دالة، لتغيير متغير من الدالة المحيطة بها".into(),
            );
            return self.diags.push(d);
        }
        let function = self.function();
        match self.find(name.sym) {
            Some(Found::Local { index, .. }) if self.scopes[index].function < function => {
                if let Some(f) = self.functions.last_mut() {
                    f.outer.push(name.sym);
                }
            }
            Some(Found::Local { .. }) => {
                let d = bad(
                    &format!("«{shown}» من هذه الدالة نفسها، فلا يحتاج «خارجي»"),
                    "احذف هذا السطر".into(),
                );
                self.diags.push(d);
            }
            Some(Found::Global(_)) => {
                let d = bad(
                    &format!("«{shown}» متغير عام، وليس في دالة محيطة"),
                    format!("استخدم: عام {shown}"),
                );
                self.diags.push(d);
            }
            _ => {
                let d = self.undefined(name, false);
                self.diags.push(d);
            }
        }
    }

    fn declare_global(&mut self, name: Ident) {
        let shown = self.shown(name.span);
        let bad = |why: String, help: &str| {
            Diagnostic::error(ErrorCode::BAD_SCOPE_DECL, why)
                .label(name.span, "لا يصلح «عام» هنا")
                .help(help)
        };
        if self.functions.is_empty() {
            let d = bad(
                "«عام» خارج أي دالة".into(),
                "المتغير هنا عام أصلاً، فاحذف هذا السطر",
            );
            return self.diags.push(d);
        }
        if self.module.names.contains_key(&name.sym) {
            let function = self.function();
            let mine = self
                .scopes
                .iter()
                .any(|s| s.function == function && s.locals.iter().any(|l| l.sym == name.sym));
            if mine {
                let d = bad(
                    format!("«{shown}» معرّف في هذه الدالة أيضاً"),
                    "احذف أحد التعريفين، أو اختر اسماً آخر",
                );
                return self.diags.push(d);
            }
            if let Some(f) = self.functions.last_mut() {
                f.global.push(name.sym);
            }
            return;
        }
        let d = Diagnostic::error(
            ErrorCode::BAD_SCOPE_DECL,
            format!("لا يوجد متغير عام اسمه «{shown}»"),
        )
        .label(name.span, "لم يُعرَّف خارج الدوال")
        .help(format!("عرّفه أولاً خارج الدالة: متغير {shown} = ٠"));
        self.diags.push(d);
    }

    // ───── الدوال والأصناف ─────

    fn func(&mut self, f: &mut FuncDecl, method: bool) {
        let given = f.params.iter_mut().filter_map(|p| p.ty.as_mut());
        given.chain(&mut f.ret).for_each(|t| self.hint(t));
        f.in_class = !self.members.is_empty();
        self.functions.push(Declared::default());
        self.method.push(method);
        let mut given: Vec<(&mut Ident, Kind)> = f
            .params
            .iter_mut()
            .map(|p| (&mut p.name, Kind::Param))
            .collect();
        self.open(&mut given, &f.body.stmts);
        // القيمة الافتراضية تُحسب عند كل استدعاء، وترى المعاملات التي قبلها فقط.
        let last = self.scopes.len() - 1;
        for i in 0..f.params.len() {
            if let Some(l) = self.scopes[last].locals.get_mut(i) {
                l.ready = false;
            }
        }
        self.bodies.push(Body::Closed("القيمة الافتراضية"));
        for (i, p) in f.params.iter_mut().enumerate() {
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
            if let Some(l) = self.scopes[last].locals.get_mut(i) {
                l.ready = true;
            }
        }
        self.bodies.pop();
        self.bodies.push(match f.is_async {
            true => Body::Async,
            false => Body::Normal { yields: false },
        });
        f.body.stmts.iter_mut().for_each(|s| self.stmt(s));
        f.body.slots = self.close();
        f.generator = self.bodies.pop() == Some(Body::Normal { yields: true });
        self.method.pop();
        self.functions.pop();
    }

    fn class(&mut self, c: &mut ClassDecl) {
        c.decorators.iter_mut().for_each(|d| self.expr(d));
        if let Some(p) = &mut c.parent {
            self.expr(p);
        }
        self.place(&mut c.name);
        let mut seen: Vec<Ident> = vec![];
        let funcs = c.body.stmts.iter().filter_map(|s| match &s.kind {
            StmtKind::FuncDecl(f) => f.name.map(|n| n.sym),
            _ => None,
        });
        self.members.push(funcs.collect());
        for s in &mut c.body.stmts {
            let name = match &s.kind {
                StmtKind::VarDecl { name, .. } => Some(*name),
                StmtKind::FuncDecl(f) => f.name,
                _ => None,
            };
            if let Some(name) = name {
                match seen.iter().find(|n| n.sym == name.sym) {
                    Some(first) => self.redefined(name, first.span, None),
                    None => seen.push(name),
                }
            }
            match &mut s.kind {
                StmtKind::VarDecl { value, ty, .. } => {
                    ty.iter_mut().for_each(|t| self.hint(t));
                    self.expr(value);
                }
                StmtKind::FuncDecl(f) => {
                    self.around = Some(s.span);
                    if let Some(f) = Rc::get_mut(f) {
                        f.decorators.iter_mut().for_each(|d| self.expr(d));
                        self.func(f, true);
                    }
                }
                _ => {}
            }
        }
        self.members.pop();
    }

    fn yields(&mut self, at: Span) {
        let d = match self.bodies.last_mut() {
            Some(Body::Normal { yields }) => {
                *yields = true;
                return;
            }
            None => Diagnostic::error(ErrorCode::YIELD_OUTSIDE, "«أنتج» خارج أي دالة")
                .label(at, "لا توجد دالة هنا")
                .help("ضعها داخل دالة، فتصبح الدالة مولداً تأخذ منه القيم واحدة واحدة"),
            Some(Body::Async) => {
                Diagnostic::error(ErrorCode::YIELD_OUTSIDE, "«أنتج» داخل دالة غير متزامنة")
                    .label(at, "الدالة إما مولد وإما غير متزامنة")
                    .help("اجمع القيم في قائمة وأرجعها، أو ضعها في متزامن.طابور()")
            }
            Some(Body::Closed(place)) => {
                Diagnostic::error(ErrorCode::YIELD_OUTSIDE, format!("«أنتج» داخل {place}"))
                    .label(at, "لا مكان لها هنا")
                    .help("انقلها إلى جملة مستقلة داخل الدالة")
            }
        };
        self.diags.push(d);
    }

    fn awaits(&mut self, at: Span, word: &str) {
        let message = match self.bodies.last() {
            Some(Body::Async) => return,
            Some(Body::Closed(place)) => format!("«{word}» داخل {place}"),
            Some(Body::Normal { .. }) => format!("«{word}» داخل دالة عادية"),
            None => format!("«{word}» خارج أي دالة"),
        };
        let mut d = Diagnostic::error(ErrorCode::AWAIT_OUTSIDE, message)
            .label(at, "الانتظار يعمل مباشرة داخل دالة غير متزامنة فقط");
        d = match self.bodies.last() {
            Some(Body::Closed(_)) => d.help("احسب القيمة في متغير قبل هذا السطر"),
            Some(_) => d.help("اكتب «غير_متزامن» قبل «دالة»"),
            None => d.help("ضعه في دالة غير متزامنة، ثم شغّلها: متزامن.شغّل(رئيسية())"),
        };
        self.diags.push(d);
    }

    // ───── التعابير ─────

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Error => {}
            ExprKind::Yield { value, .. } => {
                self.yields(e.span);
                value.iter_mut().for_each(|e| self.expr(e));
            }
            ExprKind::Await(inner) => {
                self.awaits(e.span, "انتظر");
                self.expr(inner);
            }
            ExprKind::Name(n) => self.name(n, false),
            ExprKind::Super => {
                if self.method.last() != Some(&true) {
                    self.diags.push(
                        Diagnostic::error(
                            ErrorCode::SUPER_OUTSIDE,
                            "«الأصل» خارج دوال الأصناف",
                        )
                        .label(e.span, "لا يوجد صنف أب هنا")
                        .help("تُستخدم مباشرة داخل دالة في صنف يرث صنفاً آخر، مثل: الأصل().بناء(...)"),
                    );
                }
            }
            ExprKind::Str(parts) => {
                for p in parts {
                    if let StrPart::Expr(e) = p {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Unary { expr, .. } => self.expr(expr),
            ExprKind::Compare { first, rest } => {
                self.expr(first);
                rest.iter_mut().for_each(|(_, e)| self.expr(e));
            }
            ExprKind::Call { callee, args } => {
                match &mut callee.kind {
                    ExprKind::Name(n) => self.name(n, true),
                    _ => self.expr(callee),
                }
                args.iter_mut().for_each(|a| self.expr(&mut a.value));
            }
            ExprKind::Attr { obj, .. } | ExprKind::SafeAttr { obj, .. } => self.expr(obj),
            ExprKind::Safe(e) => self.expr(e),
            ExprKind::Coalesce { lhs, rhs } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                self.expr(obj);
                for e in [start, end, step].into_iter().flatten() {
                    self.expr(e);
                }
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                items.iter_mut().for_each(|e| self.expr(e));
            }
            ExprKind::Dict(pairs) => {
                for (k, v) in pairs {
                    self.expr(k);
                    self.expr(v);
                }
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                let before = self.scopes.len();
                let outside = self.around.replace(e.span);
                let lazy = *kind == CompKind::Generator;
                let mut first = lazy;
                for c in clauses {
                    match c {
                        CompClause::For { pattern, iter } => {
                            self.expr(iter);
                            // مصدر أول «لكل» يُحسب فوراً، وما بعده عند طلب العناصر.
                            if std::mem::take(&mut first) {
                                self.bodies.push(Body::Closed("تعبير كسول"));
                            }
                            let mut given: Vec<_> =
                                pattern.names.iter_mut().map(|n| (n, Kind::Loop)).collect();
                            self.open(&mut given, &[]);
                        }
                        CompClause::If(e) => self.expr(e),
                    }
                }
                self.expr(element);
                if let Some(v) = value {
                    self.expr(v);
                }
                while self.scopes.len() > before {
                    self.close();
                }
                self.around = outside;
                if lazy && !first {
                    self.bodies.pop();
                }
            }
            ExprKind::Lambda(f) => {
                let outside = self.around.replace(e.span);
                if let Some(f) = Rc::get_mut(f) {
                    self.func(f, false);
                }
                self.around = outside;
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                self.expr(cond);
                self.expr(then);
                self.expr(else_);
            }
        }
    }
}

/// اسم الدالة إن كان فوقها مزخرف.
fn decorated(s: &Stmt) -> Option<Symbol> {
    match &s.kind {
        StmtKind::FuncDecl(f) if !f.decorators.is_empty() => f.name.map(|n| n.sym),
        _ => None,
    }
}

/// الأسماء المعرّفة في مستوى الوحدة الأعلى، بترتيب ظهورها.
pub fn top_level_names(p: &Program) -> Vec<(Ident, Kind)> {
    let mut out = vec![];
    p.stmts.iter().for_each(|s| declarations(s, &mut out));
    out
}

/// الأسماء التي تعرّفها الجملة في نطاقها مباشرة.
fn declarations(s: &Stmt, out: &mut Vec<(Ident, Kind)>) {
    let var = |is_const: bool| if is_const { Kind::Const } else { Kind::Var };
    match &s.kind {
        StmtKind::VarDecl { name, is_const, .. } => out.push((*name, var(*is_const))),
        StmtKind::VarUnpack {
            pattern, is_const, ..
        } => out.extend(pattern.names.iter().map(|n| (*n, var(*is_const)))),
        StmtKind::FuncDecl(f) => out.extend(f.name.map(|n| (n, Kind::Func))),
        StmtKind::ClassDecl(c) => out.push((c.name, Kind::Class)),
        StmtKind::Import(ImportStmt::Module { path, alias, .. }) => {
            out.extend(alias.or(path.first().copied()).map(|n| (n, Kind::Import)));
        }
        StmtKind::Import(ImportStmt::Names { names, .. }) => {
            out.extend(
                names
                    .iter()
                    .map(|n| (n.alias.unwrap_or(n.name), Kind::Import)),
            );
        }
        _ => {}
    }
}
