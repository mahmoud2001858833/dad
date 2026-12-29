//! مدقق الأنواع: في `dad check` و`dad typecheck` والمحرر. لا يؤثر على التنفيذ أبداً.
//!
//! المبدأ: لا إنذار كاذب. ما لم يُكتب له نوع ولم نستنتجه بيقين نوعه «أي»، ولا نحكم عليه. ومتغير
//! بلا تلميح يأخذ نوع قيمته ما دامت كل القيم التي أُسندت إليه في الملف من النوع نفسه.
//!
//! نعرف ذلك بالمرور على الملف مرات صامتة حتى تستقر الأنواع، ثم مرور أخير يسجل الأخطاء.

mod calls;
mod classes;
mod expr;
mod flow;
mod inspect;
mod library;
mod stmt;
mod ty;

use classes::Class;
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::normalize_ident;
use dad_span::{FileId, Interner, SourceMap, Span, Symbol};
use library::TYPES;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ty::{Param as SigParam, Sig, Ty};

pub use inspect::{Attr, Entry, EntryKind, Info, Signature};
pub use library::Methods;

/// أقصى عدد من المرورات الصامتة. ما لم يستقر بعدها يصبح «أي».
const PASSES: usize = 8;

/// وحدة حمّلها المحمّل. البرنامج غائب للوحدات المكتوبة بـ Rust.
pub struct Module {
    pub name: String,
    pub program: Option<Rc<Program>>,
    /// فيها خطأ نحوي، فما نراه منها ناقص.
    pub broken: bool,
    /// من المكتبة المضمّنة في ضاد.
    pub standard: bool,
    /// كل ما يصل إليه من كتب: الوحدة.اسم. غائبة إن كنا لا نعرفه كله، فلا نحكم على ما نقص.
    pub exports: Option<Vec<Symbol>>,
}

/// ما يحتاجه المدقق من بقية ضاد.
pub struct Context<'a> {
    pub sm: &'a SourceMap,
    pub names: &'a Interner,
    /// بترتيب [`ModuleId`].
    pub modules: &'a [Module],
    pub methods: &'a [Methods],
    /// أصناف الأخطاء المدمجة: الاسم، والأصل.
    pub errors: &'a [(&'a str, &'a str)],
    pub returns: &'a Returns,
}

type Known = Rc<HashMap<Span, Ty>>;

/// نواتج دوال كل وحدة استوردها غيرها، تُحسب مرة واحدة. يبدأ فارغاً، ومن يحفظه بين فحصين
/// ينسى منه الوحدة التي تغيرت، ومن يستوردها إن تغير ما ترجعه دوالها.
#[derive(Default)]
pub struct Returns(RefCell<HashMap<ModuleId, Known>>);

/// نواتج وحدة قبل أن يتغير نصها.
pub struct Before(Known);

impl Returns {
    pub fn forget(&self, id: ModuleId) -> Option<Before> {
        self.0.borrow_mut().remove(&id).map(Before)
    }
}

impl Before {
    /// هل ترجع دوال الوحدة الآن ما كانت ترجعه؟ الأماكن قد تتحرك، والأنواع بترتيبها هي ما يهم.
    pub fn still_true(&self, id: ModuleId, cx: &Context<'_>) -> bool {
        let types = |known: &Known| {
            let mut all: Vec<_> = known.iter().map(|(at, t)| (at.start, t.clone())).collect();
            all.sort_by_key(|(at, _)| *at);
            all.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
        };
        types(&self.0) == types(&returns(id, cx))
    }
}

/// يفحص وحدة واحدة. الوحدات التي تستوردها يُؤخذ منها ما صُرّح به فقط.
pub fn check(id: ModuleId, cx: &Context<'_>) -> Vec<Diagnostic> {
    let mut out = run(id, cx, false).out;
    out.sort_by_key(|d| d.labels.first().map_or(0, |l| l.span.start));
    out
}

/// يفحص الوحدة، ثم يجيب عن أسئلة عن أنواعها: لخادم اللغة.
pub fn inspect<T>(id: ModuleId, cx: &Context<'_>, ask: impl FnOnce(&mut Info<'_>) -> T) -> T {
    ask(&mut Info::new(run(id, cx, true)))
}

/// ما استنتجناه لنواتج دوال وحدة يستوردها ملف نفحصه.
fn returns(id: ModuleId, cx: &Context<'_>) -> Known {
    if let Some(known) = cx.returns.0.borrow().get(&id) {
        return known.clone();
    }
    // قبل الدخول فيها: وحدتان تستورد كل منهما الأخرى.
    cx.returns.0.borrow_mut().insert(id, Rc::default());
    let mut c = Checker::new(cx, id);
    let m = &cx.modules[id.0 as usize];
    // المكسورة قد يكون سطر «أرجع» هو الناقص منها.
    if let (Some(program), false) = (&m.program, m.broken) {
        c.settle(program);
    }
    let known = c.before.iter().filter_map(|(k, t)| match k {
        Key::Return(at) => Some((*at, t.portable(cx.errors.len()))),
        _ => None,
    });
    let known = Rc::new(known.collect::<HashMap<_, _>>());
    cx.returns.0.borrow_mut().insert(id, known.clone());
    known
}

fn run<'a>(id: ModuleId, cx: &'a Context<'a>, record: bool) -> Checker<'a> {
    let program = cx.modules[id.0 as usize].program.clone();
    let mut c = Checker::new(cx, id);
    let Some(program) = program else {
        return c;
    };
    c.settle(&program);
    c.start_pass();
    c.report = true;
    c.seen = record.then(Seen::default);
    c.program(&program);
    c
}

impl Checker<'_> {
    /// يمر على البرنامج صامتاً حتى تستقر الأنواع في `before`.
    fn settle(&mut self, program: &Program) {
        self.home = program.stmts.first().map(|s| s.span.file);
        let c = self;
        for pass in 0.. {
            c.start_pass();
            c.program(program);
            let stable = c.found == c.before;
            if !stable && pass >= PASSES {
                let known = std::mem::take(&mut c.before);
                c.found.retain(|k, t| known.get(k) == Some(t));
                c.frozen = true;
            }
            c.before = std::mem::take(&mut c.found);
            if stable || c.frozen {
                break;
            }
        }
    }
}

/// ما استنتجنا نوعه: متغير بمكان تعريفه، أو حقل في صنف.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Var(Span),
    Field(usize, Symbol),
    /// ناتج دالة بمكان رأسها.
    Return(Span),
}

#[derive(Clone)]
struct Var {
    key: Span,
    /// None: بلا تلميح، ونوعه في `before`.
    declared: Option<Ty>,
}

/// ما مررنا عليه في المرور الأخير، إن طُلب.
#[derive(Default)]
struct Seen {
    exprs: Vec<(Span, Ty)>,
    /// الاسم بعد النقطة، ونوع ما قبلها.
    attrs: Vec<(Ident, Ty)>,
    /// مكان ما يُستدعى، ونوعه.
    calls: Vec<(Span, Ty)>,
    /// معامل مسمى عند الاستدعاء، ومكان تعريفه إن عرفناه.
    named: Vec<(Ident, Option<Span>)>,
    /// قيمة بلا اسم، والمعامل الذي تصل إليه.
    given: Vec<(Span, String)>,
    vars: HashMap<Span, Ty>,
}

/// دالة نفحص جسمها الآن.
struct Frame {
    name: String,
    /// النوع المصرح به للناتج، ومكان كتابته.
    ret: Option<(Ty, Span)>,
    /// الصنف الذي كُتبت فيه الدالة.
    class: Option<usize>,
    /// رأسها، إن كنا نستنتج ناتجها.
    infer: Option<Span>,
}

struct Checker<'a> {
    cx: &'a Context<'a>,
    module: ModuleId,
    /// الملف الذي نفحصه.
    home: Option<FileId>,
    scopes: Vec<HashMap<Symbol, Var>>,
    frames: Vec<Frame>,
    classes: Vec<Class>,
    class_ids: HashMap<Span, usize>,
    /// الأصناف المدمجة بأسمائها المطبَّعة.
    error_ids: HashMap<String, usize>,
    /// أسماء صُرّح بها في الوحدات المستوردة.
    exports: HashMap<ModuleId, HashMap<Symbol, Ty>>,
    /// ما ترجعه دوال تلك الوحدات.
    imported: HashMap<Span, Ty>,
    /// أنواع المرور السابق، وما نجمعه في هذا المرور.
    before: HashMap<Key, Ty>,
    found: HashMap<Key, Ty>,
    frozen: bool,
    /// ما ضيّقه شرط سابق، مثل: إذا س هو ليس عدم
    narrowed: HashMap<Span, Ty>,
    /// أسماء أُسندت على كائنات لا نعرف صنفها.
    loose: HashSet<Symbol>,
    /// كم صنفاً يحيط بما نفحصه.
    inside: usize,
    report: bool,
    seen: Option<Seen>,
    out: Vec<Diagnostic>,
}

impl<'a> Checker<'a> {
    fn new(cx: &'a Context<'a>, module: ModuleId) -> Self {
        let mut c = Checker {
            cx,
            module,
            home: None,
            scopes: vec![],
            frames: vec![],
            classes: vec![],
            class_ids: HashMap::new(),
            error_ids: HashMap::new(),
            exports: HashMap::new(),
            imported: HashMap::new(),
            before: HashMap::new(),
            found: HashMap::new(),
            frozen: false,
            narrowed: HashMap::new(),
            loose: HashSet::new(),
            inside: 0,
            report: false,
            seen: None,
            out: vec![],
        };
        c.builtin_errors();
        c
    }

    fn start_pass(&mut self) {
        self.scopes = vec![HashMap::new()];
        self.frames.clear();
        self.narrowed.clear();
    }

    fn program(&mut self, p: &Program) {
        self.hoist(&p.stmts);
        for s in &p.stmts {
            self.stmt(s);
        }
    }

    fn error(&mut self, code: ErrorCode, message: String, at: Span, label: &str) {
        self.emit(Diagnostic::error(code, message).label(at, label));
    }

    fn emit(&mut self, d: Diagnostic) {
        if self.report {
            self.out.push(d);
        }
    }

    /// يسجل شيئاً رآه، في المرور الأخير فقط.
    fn see(&mut self, what: impl FnOnce(&mut Seen)) {
        if let (true, Some(s)) = (self.report, &mut self.seen) {
            what(s);
        }
    }

    fn text(&self, i: Ident) -> &'a str {
        self.cx.sm.text(i.span)
    }

    /// الاسم بشكله المطبَّع.
    fn plain(&self, s: Symbol) -> &'a str {
        self.cx.names.resolve(s)
    }

    // ───── الأسماء ─────

    fn declare(&mut self, name: Ident, declared: Option<Ty>) {
        if self.seen.is_some() {
            let ty = declared.clone();
            let ty = ty.unwrap_or_else(|| self.inferred(Key::Var(name.span)));
            self.see(|s| {
                s.vars.insert(name.span, ty);
            });
        }
        let var = Var {
            key: name.span,
            declared,
        };
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.sym, var);
        }
    }

    /// متغير بلا تلميح، وهذه قيمة أُعطيت له.
    fn declare_as(&mut self, name: Ident, ty: Ty) {
        self.declare(name, None);
        self.note(Key::Var(name.span), ty);
    }

    fn note(&mut self, key: Key, ty: Ty) {
        if self.frozen {
            return;
        }
        let old = self.found.remove(&key).unwrap_or(Ty::Unknown);
        self.found.insert(key, old.join(ty.settled()));
    }

    fn var(&self, sym: Symbol) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(&sym))
    }

    fn var_type(&self, v: &Var) -> Ty {
        if let Some(t) = self.narrowed.get(&v.key) {
            return t.clone();
        }
        match &v.declared {
            Some(t) => t.clone(),
            None => self.inferred(Key::Var(v.key)),
        }
    }

    fn inferred(&self, key: Key) -> Ty {
        let missing = if self.frozen { Ty::Any } else { Ty::Unknown };
        self.before.get(&key).cloned().unwrap_or(missing)
    }

    /// ما يُستعمل قبل سطر تعريفه: دوال هذه الكتلة وأصنافها، ومتغيراتها التي تراها الدوال.
    fn hoist(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match &s.kind {
                StmtKind::ClassDecl(c) => {
                    let id = self.class_id(c);
                    let ty = match c.decorators.is_empty() {
                        true => Ty::Class(id),
                        false => Ty::Any,
                    };
                    self.declare(c.name, Some(ty));
                }
                StmtKind::VarDecl { name, .. } => self.declare(*name, None),
                StmtKind::VarUnpack { pattern, .. } => {
                    pattern.names.iter().for_each(|n| self.declare(*n, None));
                }
                StmtKind::Import(i) => self.import(i),
                _ => {}
            }
        }
        // التلميحات تذكر الأصناف، فتأتي بعدها كلها.
        for s in stmts {
            match &s.kind {
                StmtKind::ClassDecl(c) => self.fill_class(c),
                StmtKind::VarDecl {
                    name, ty: Some(t), ..
                } => {
                    let ty = self.silently(|c| c.resolve(t));
                    self.declare(*name, Some(ty));
                }
                StmtKind::FuncDecl(f) => {
                    if let Some(name) = f.name {
                        let ty = self.silently(|c| c.func_type(f, false));
                        self.declare(name, Some(ty));
                    }
                }
                _ => {}
            }
        }
    }

    fn silently<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let report = std::mem::replace(&mut self.report, false);
        let out = work(self);
        self.report = report;
        out
    }

    // ───── التلميحات ─────

    fn resolve(&mut self, t: &TypeExpr) -> Ty {
        if t.union {
            let all: Vec<_> = t.args.iter().map(|a| self.resolve(a)).collect();
            return Ty::union(all);
        }
        let Some(name) = t.name else { return Ty::Null };
        let args: Vec<_> = t.args.iter().map(|a| self.resolve(a)).collect();
        let shown = self.text(name);
        if let Some(v) = self.var(name.sym).cloned() {
            return match self.var_type(&v) {
                Ty::Class(id) => Ty::Object(id),
                t if t.is_open() => Ty::Any,
                _ => {
                    self.unknown_type(name, "هذا اسم قيمة أو دالة، لا نوع");
                    Ty::Any
                }
            };
        }
        let plain = self.plain(name.sym);
        if let Some(id) = self.error_ids.get(plain) {
            return Ty::Object(*id);
        }
        let known = TYPES.iter().find(|(n, _)| normalize_ident(n) == plain);
        let Some((known, takes)) = known else {
            self.unknown_type(name, "لا يوجد نوع أو صنف بهذا الاسم");
            return Ty::Any;
        };
        if !args.is_empty() && *takes != usize::MAX && args.len() != *takes {
            let want = match takes {
                0 => format!("«{shown}» لا يأخذ أنواعاً بين قوسين"),
                1 => format!("«{shown}» يأخذ نوعاً واحداً بين القوسين"),
                _ => format!("«{shown}» يأخذ نوعين بين القوسين: المفتاح والقيمة"),
            };
            self.emit(
                Diagnostic::error(ErrorCode::UNKNOWN_TYPE, want)
                    .label(t.span, "عدد الأنواع هنا لا يناسبه"),
            );
            return Ty::Any;
        }
        let mut args = args.into_iter();
        let mut one = || Box::new(args.next().unwrap_or(Ty::Any));
        match *known {
            "صحيح" => Ty::Int,
            "عشري" => Ty::Float,
            "عدد" => Ty::Union(vec![Ty::Int, Ty::Float]),
            "نص" => Ty::Str,
            "منطقي" => Ty::Bool,
            "مدى" => Ty::Range,
            "بايتات" => Ty::Bytes,
            "قائمة" => Ty::List(one()),
            "مجموعة" => Ty::Set(one()),
            "مكرر" => Ty::Iter(one()),
            "قاموس" => Ty::Dict(one(), one()),
            "اختياري" => Ty::union([*one(), Ty::Null]),
            // صف[نص]: كل ما فيه نصوص، مهما كان طوله.
            "صف" if t.args.len() < 2 => Ty::Tuple(None),
            "صف" => Ty::Tuple(Some(args.collect())),
            _ => Ty::Any,
        }
    }

    fn unknown_type(&mut self, name: Ident, label: &str) {
        let shown = self.text(name);
        let all: Vec<_> = TYPES.iter().map(|(n, _)| *n).collect();
        self.emit(
            Diagnostic::error(ErrorCode::UNKNOWN_TYPE, format!("«{shown}» ليس نوعاً"))
                .label(name.span, label)
                .help(format!("الأنواع: {}، وعدم، وأسماء الأصناف", all.join("، "))),
        );
    }

    /// نوع دالة من رأسها. `method`: أول معامل هو الكائن، فلا يُعدّ من معاملاتها.
    fn func_type(&mut self, f: &FuncDecl, method: bool) -> Ty {
        // ما ترجعه الدالة بعد المزخرف لا نعرفه.
        if !f.decorators.is_empty() && !method {
            return Ty::Any;
        }
        let ret = match &f.ret {
            Some(t) => self.resolve(t),
            None => Ty::Any,
        };
        let ret = match (f.generator, f.is_async) {
            (true, _) if !matches!(ret, Ty::Iter(_)) => Ty::iter(Ty::Any),
            (_, true) => Ty::Task(Box::new(ret)),
            _ => ret,
        };
        let params = f.params.iter().skip(usize::from(method));
        let params = params.map(|p| SigParam {
            sym: p.name.sym,
            name: self.text(p.name).to_owned(),
            ty: p.ty.as_ref().map_or(Ty::Any, |t| self.resolve(t)),
            optional: p.default.is_some(),
            kind: p.kind,
            at: p.name.span,
        });
        let params = params.collect();
        let name = f.name.map_or("مجهولة", |n| self.text(n)).to_owned();
        Ty::Func(Rc::new(Sig {
            name,
            params,
            ret,
            infer: self.infers(f, method).then_some(f.head),
            standard: self.in_standard(),
        }))
    }

    /// هل ما نقرؤه الآن وحدة من المكتبة؟
    fn in_standard(&self) -> bool {
        let module = self.cx.modules.get(self.module.0 as usize);
        module.is_some_and(|m| m.standard)
    }

    /// ناتج استدعاء دالة: ما كُتب في رأسها، أو ما استنتجناه من جسمها.
    fn returns(&self, sig: &Sig) -> Ty {
        let Some(at) = sig.infer else {
            return match sig.standard {
                true => sig.ret.expected(),
                false => sig.ret.clone(),
            };
        };
        let found = match self.imported.get(&at) {
            Some(t) => t.clone(),
            None if Some(at.file) == self.home => self.inferred(Key::Return(at)),
            None => Ty::Any,
        };
        match &sig.ret {
            Ty::Task(_) => Ty::Task(Box::new(found)),
            _ => found,
        }
    }

    // ───── الوحدات ─────

    fn import(&mut self, i: &ImportStmt) {
        match i {
            ImportStmt::Module {
                path,
                alias,
                targets,
            } => {
                let (name, id) = match alias {
                    Some(a) => (*a, targets.last()),
                    None => match path.first() {
                        Some(p) => (*p, targets.first()),
                        // «استورد» وحدها، في ملف يُكتب الآن.
                        None => return,
                    },
                };
                self.declare(name, Some(id.map_or(Ty::Any, |id| Ty::Module(*id))));
            }
            ImportStmt::Names { names, targets, .. } => {
                for n in names {
                    let ty = match (n.module, targets.last()) {
                        (Some(id), _) => Ty::Module(id),
                        (None, Some(id)) => self.member_of(*id, n.name.sym),
                        (None, None) => Ty::Any,
                    };
                    self.declare(n.alias.unwrap_or(n.name), Some(ty));
                }
            }
        }
    }

    /// نوع اسم في وحدة أخرى: دالة أو صنف أو ما كُتب له تلميح. وغير ذلك «أي».
    fn member_of(&mut self, id: ModuleId, name: Symbol) -> Ty {
        if !self.exports.contains_key(&id) {
            // قبل الدخول فيها: وحدتان تستورد كل منهما الأخرى.
            self.exports.insert(id, HashMap::new());
            let found = returns(id, self.cx);
            self.imported
                .extend(found.iter().map(|(k, t)| (*k, t.clone())));
            let program = self.cx.modules.get(id.0 as usize);
            if let Some(p) = program.and_then(|m| m.program.clone()) {
                let scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
                let module = std::mem::replace(&mut self.module, id);
                self.silently(|c| c.hoist(&p.stmts));
                self.module = module;
                let own = std::mem::replace(&mut self.scopes, scopes);
                let own = own.into_iter().next().unwrap_or_default();
                let known = own
                    .into_iter()
                    .map(|(s, v)| (s, v.declared.unwrap_or(Ty::Any)));
                self.exports.insert(id, known.collect());
            }
        }
        self.exports[&id].get(&name).cloned().unwrap_or(Ty::Any)
    }
}
