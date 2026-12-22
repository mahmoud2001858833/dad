//! نصيحتان عن الدوال غير المتزامنة: نتيجة لم تُنتظر، وانتظار يوقف كل المهام.

use dad_ast::walk::{walk_expr, walk_func, walk_stmt, Visitor};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{Interner, SourceMap, Symbol};
use std::collections::{HashMap, HashSet};

/// دوال المكتبة التي توقف البرنامج كله، وما يحل محلها. الأسماء بشكلها المطبَّع.
const BLOCKING: &[(&str, &str, &str)] = &[
    ("وقت", "نم", "انتظر متزامن.نم(الثواني)"),
    ("http", "اطلب", "انتظر http.اطلب_متزامن(...)"),
    ("http", "احصل", "انتظر http.احصل_متزامن(...)"),
    ("http", "ارسل", "انتظر http.أرسل_متزامن(...)"),
    ("http", "ضع", "انتظر http.ضع_متزامن(...)"),
    ("http", "احذف", "انتظر http.احذف_متزامن(...)"),
    ("شبكة", "اتصل", ""),
    ("نظام", "شغل_امر", ""),
    ("", "اقرا", ""),
];

const ASYNC: &[(&str, &str)] = &[
    ("متزامن", "نم"),
    ("متزامن", "اجمع"),
    ("متزامن", "اول_من"),
    ("متزامن", "بمهلة"),
    ("http", "اطلب_متزامن"),
    ("http", "احصل_متزامن"),
    ("http", "ارسل_متزامن"),
    ("http", "ضع_متزامن"),
    ("http", "احذف_متزامن"),
];

/// ما نستطيع معرفته عن دالة من اسمها.
#[derive(Clone, PartialEq)]
enum Known {
    /// غير متزامنة، معرّفة في هذا الملف.
    Mine,
    Library(String, String),
}

pub(crate) fn check(p: &Program, sm: &SourceMap, names: &Interner) -> Vec<Diagnostic> {
    let mut c = Collect {
        names,
        tasks: HashSet::new(),
        others: HashSet::new(),
        methods: vec![],
        modules: HashMap::new(),
        taken: HashMap::new(),
    };
    p.stmts.iter().for_each(|s| c.stmt(s));
    let mut t = Tasks {
        known: c,
        sm,
        inside: false,
        class: vec![],
        next_class: 0,
        out: vec![],
    };
    p.stmts.iter().for_each(|s| t.stmt(s));
    t.out
}

/// المرور الأول: ما المعرّف وما المستورد.
struct Collect<'a> {
    names: &'a Interner,
    tasks: HashSet<Symbol>,
    /// أسماء لها معنى آخر في مكان ما من الملف، فلا نحكم عليها.
    others: HashSet<Symbol>,
    /// لكل صنف بترتيب ظهوره: دواله غير المتزامنة.
    methods: Vec<HashSet<Symbol>>,
    modules: HashMap<Symbol, String>,
    taken: HashMap<Symbol, (String, String)>,
}

impl Collect<'_> {
    fn params(&mut self, f: &FuncDecl) {
        self.others.extend(f.params.iter().map(|p| p.name.sym));
    }
}

impl Visitor for Collect<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl { name, .. } => {
                self.others.insert(name.sym);
            }
            StmtKind::VarUnpack { pattern, .. } | StmtKind::For { pattern, .. } => {
                self.others.extend(pattern.names.iter().map(|n| n.sym));
            }
            StmtKind::FuncDecl(f) => {
                self.params(f);
                if let Some(n) = f.name {
                    // ما يفعله المزخرف بالدالة لا نعرفه.
                    let set = match f.is_async && f.decorators.is_empty() {
                        true => &mut self.tasks,
                        false => &mut self.others,
                    };
                    set.insert(n.sym);
                }
            }
            StmtKind::ClassDecl(c) => {
                self.others.insert(c.name.sym);
                let i = self.methods.len();
                self.methods.push(HashSet::new());
                for s in &c.body.stmts {
                    let StmtKind::FuncDecl(f) = &s.kind else {
                        self.stmt(s);
                        continue;
                    };
                    self.params(f);
                    if let Some(n) = f.name.filter(|_| f.is_async && f.decorators.is_empty()) {
                        self.methods[i].insert(n.sym);
                    }
                    self.block(&f.body);
                }
                return;
            }
            StmtKind::Import(ImportStmt::Module { path, alias, .. }) => {
                if let [one] = &path[..] {
                    let name = self.names.resolve(one.sym).to_owned();
                    self.modules.insert(alias.unwrap_or(*one).sym, name);
                }
            }
            StmtKind::Import(ImportStmt::Names {
                level: 0,
                path,
                names,
                ..
            }) => {
                if let [one] = &path[..] {
                    let module = self.names.resolve(one.sym).to_owned();
                    for n in names {
                        let name = self.names.resolve(n.name.sym).to_owned();
                        let called = n.alias.unwrap_or(n.name).sym;
                        self.taken.insert(called, (module.clone(), name));
                    }
                }
            }
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Lambda(f) = &e.kind {
            self.params(f);
        }
        walk_expr(self, e);
    }
}

struct Tasks<'a> {
    known: Collect<'a>,
    sm: &'a SourceMap,
    /// داخل دالة غير متزامنة مباشرة.
    inside: bool,
    class: Vec<usize>,
    next_class: usize,
    out: Vec<Diagnostic>,
}

impl Tasks<'_> {
    fn callee(&self, e: &Expr) -> Option<Known> {
        let k = &self.known;
        match &e.kind {
            ExprKind::Name(n) if k.others.contains(&n.sym) => None,
            ExprKind::Name(n) if k.tasks.contains(&n.sym) => Some(Known::Mine),
            ExprKind::Name(n) => Some(match k.taken.get(&n.sym) {
                Some((module, name)) => Known::Library(module.clone(), name.clone()),
                None => Known::Library(String::new(), k.names.resolve(n.sym).to_owned()),
            }),
            ExprKind::Attr { obj, name } => {
                let ExprKind::Name(o) = &obj.kind else {
                    return None;
                };
                if k.names.resolve(o.sym) == "ذات" {
                    let mine = &k.methods[*self.class.last()?];
                    return mine.contains(&name.sym).then_some(Known::Mine);
                }
                let module = k
                    .modules
                    .get(&o.sym)
                    .filter(|_| !k.others.contains(&o.sym))?;
                let name = k.names.resolve(name.sym).to_owned();
                Some(Known::Library(module.clone(), name))
            }
            _ => None,
        }
    }

    /// استدعاء ناتجه عملية يجب انتظارها.
    fn is_task(&self, e: &Expr) -> bool {
        let ExprKind::Call { callee, .. } = &e.kind else {
            return false;
        };
        match self.callee(callee) {
            Some(Known::Mine) => true,
            Some(Known::Library(m, n)) => ASYNC.contains(&(m.as_str(), n.as_str())),
            None => false,
        }
    }

    fn not_awaited(&mut self, e: &Expr, label: &str) {
        let ExprKind::Call { callee, .. } = &e.kind else {
            return;
        };
        let name = self.sm.text(callee.span);
        let d = Diagnostic::warning(
            ErrorCode::NOT_AWAITED,
            format!("نتيجة الدالة غير المتزامنة «{name}» لم تُنتظر"),
        )
        .label(e.span, label);
        let text = self.sm.text(e.span).to_owned();
        self.out.push(match self.inside {
            true => d.help(format!("اكتب: انتظر {text}")).fix(
                "أضف «انتظر» قبلها",
                e.span,
                format!("انتظر {text}"),
            ),
            false => d.help(format!("شغّلها في حلقة الأحداث: متزامن.شغّل({text})")),
        });
    }

    fn blocking(&mut self, e: &Expr, callee: &Expr) {
        let Some(Known::Library(m, n)) = self.callee(callee) else {
            return;
        };
        let found = BLOCKING.iter().find(|b| b.0 == m && b.1 == n);
        let Some((_, _, instead)) = found else { return };
        let name = self.sm.text(callee.span);
        self.out.push(
            Diagnostic::warning(
                ErrorCode::BLOCKING_CALL,
                format!("«{name}» توقف كل المهام، لا هذه المهمة وحدها"),
            )
            .label(e.span, "لا تعمل أي مهمة أخرى حتى ينتهي هذا السطر")
            .help(match *instead {
                "" => "انقله خارج الدوال غير المتزامنة، أو إلى عامل: انتظر المجمّع.أرسل(...)"
                    .to_owned(),
                new => format!("استعمل: {new}"),
            }),
        );
    }
}

impl Visitor for Tasks<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Expr(e) if self.is_task(e) => {
                self.not_awaited(e, "لم يعمل منها شيء: الاستدعاء وحده يجهّزها فقط");
            }
            StmtKind::ClassDecl(_) => {
                self.class.push(self.next_class);
                self.next_class += 1;
                walk_stmt(self, s);
                self.class.pop();
                return;
            }
            StmtKind::FuncDecl(f) => {
                let before = std::mem::replace(&mut self.inside, f.is_async);
                walk_func(self, f);
                self.inside = before;
                return;
            }
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Call { callee, .. } if self.inside => self.blocking(e, callee),
            // ما يملكه المولد نفسه يعمل بلا انتظار.
            ExprKind::Attr { obj, name } if self.is_task(obj) => {
                let own = ["ارسل", "اغلق", "ارفع_داخل"];
                if !own.contains(&self.known.names.resolve(name.sym)) {
                    self.not_awaited(obj, "هذه عملية لم تبدأ، لا ناتجها");
                    if self.inside {
                        // الأقواس لازمة هنا: (انتظر س).نص
                        let fix = self.out.last_mut().and_then(|d| d.fixes.last_mut());
                        for (_, text) in fix.into_iter().flat_map(|f| &mut f.edits) {
                            *text = format!("({text})");
                        }
                    }
                }
            }
            ExprKind::Lambda(f) => {
                let before = std::mem::replace(&mut self.inside, f.is_async);
                walk_expr(self, e);
                self.inside = before;
                return;
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}
