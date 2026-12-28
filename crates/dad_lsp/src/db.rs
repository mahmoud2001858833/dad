//! حالة المشروع، والتحليل التزايدي.
//!
//! كل ملف يُحلَّل وحده وتُحفظ نتيجته. حين يتغير نصه نعيد تحليله هو فقط، ثم:
//! - إن تغيرت الأسماء التي يصدّرها أعدنا ربط من يستورده مباشرة.
//! - إن تغير ما يُرى منه من الخارج (رؤوس الدوال ونواتجها، وما في الأصناف) أعدنا فحص أنواع كل من يصل إليه.
//! - وإلا بقي كل شيء آخر كما هو. لماذا لم نستخدم salsa: docs/DECISIONS/0017.

use crate::index::{self, Index};
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::{ExprKind, FuncDecl, ModuleId, Program, Stmt, StmtKind};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::{normalize_ident, Token};
use dad_loader::{Loaded, Loader, Shared};
use dad_resolver::Facts;
use dad_runtime::{NativeFn, Runtime};
use dad_span::{FileId, Interner, SourceFile, SourceMap, Symbol};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// كم مرة عملنا كل شيء. تتحقق منه اختبارات التزايد.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub analyzed: usize,
    pub typed: usize,
}

/// ما نعرفه عن ملف واحد.
#[derive(Default)]
struct State {
    tokens: Rc<Vec<Token>>,
    diags: Vec<Diagnostic>,
    facts: Facts,
    /// بصمة ما يراه غيره منه.
    face: u64,
    dirty: bool,
    lint: Option<Vec<Diagnostic>>,
    types: Option<Vec<Diagnostic>>,
    index: Option<Rc<Index>>,
}

pub struct Db {
    pub sm: SourceMap,
    pub names: Interner,
    pub loader: Loader,
    /// الدوال المدمجة بأسمائها، ودوال كل نوع.
    pub natives: HashMap<(Option<&'static str>, Symbol), &'static NativeFn>,
    /// الأسماء المدمجة: الشكل المطبَّع، ثم الشكل الرسمي.
    pub builtins: HashMap<String, String>,
    pub counts: Counts,
    methods: Vec<dad_types::Methods>,
    /// نواتج الدوال التي استنتجناها، بين فحص وفحص.
    returns: dad_types::Returns,
    library: HashMap<String, Option<Rc<dad_doc::Module>>>,
    /// بترتيب وحدات المحمّل.
    states: Vec<State>,
}

impl Default for Db {
    fn default() -> Self {
        Self::new()
    }
}

impl Db {
    pub fn new() -> Self {
        // نحتاج وقت التشغيل لنعرف ما فيه من أسماء، ولا ننفذ به شيئاً.
        let mut rt = Runtime::new(
            Box::new(std::io::sink()),
            Box::new(|_| Ok(0)),
            Default::default(),
            vec![],
            &dad_vm::VmEngine,
        );
        let mut loader = Loader::new(rt.builtin_ids(), rt.install(dad_std::MODULES));
        loader.index = true;
        let all = rt.builtin_names().into_iter();
        let builtins = all.map(|n| (normalize_ident(&n), n)).collect();
        let methods = rt.builtin_methods().into_iter();
        let methods = methods
            .map(|(ty, names)| dad_types::Methods { ty, names })
            .collect();
        let natives = dad_runtime::described()
            .into_iter()
            .map(|(ty, f)| ((ty, rt.sym(f.name)), f))
            .collect();
        Db {
            sm: std::mem::take(&mut rt.sm),
            names: std::mem::take(&mut rt.names),
            loader,
            natives,
            builtins,
            counts: Counts::default(),
            methods,
            returns: Default::default(),
            library: HashMap::new(),
            states: vec![],
        }
    }

    // ───── الملفات ─────

    pub fn module(&self, id: ModuleId) -> &dad_loader::Module {
        &self.loader.modules[id.0 as usize]
    }

    pub fn modules(&self) -> impl Iterator<Item = ModuleId> {
        (0..self.loader.modules.len() as u32).map(ModuleId)
    }

    pub fn source(&self, id: ModuleId) -> Option<&SourceFile> {
        self.module(id).file.map(|f| self.sm.file(f))
    }

    pub fn text(&self, id: ModuleId) -> &str {
        self.source(id).map_or("", |f| f.src.as_str())
    }

    /// الوحدة التي نصها هذا الملف.
    pub fn of_file(&self, file: FileId) -> Option<ModuleId> {
        self.modules().find(|m| self.module(*m).file == Some(file))
    }

    /// مسار ملف المستخدم. المكتبة القياسية والوحدات المدمجة والملفات غير المحفوظة بلا مسار.
    pub fn path(&self, id: ModuleId) -> Option<PathBuf> {
        let name = &self.source(id)?.name;
        (!name.starts_with('<')).then(|| PathBuf::from(name))
    }

    fn shared(&mut self) -> (&mut Loader, Shared<'_>) {
        let cx = Shared {
            sm: &mut self.sm,
            names: &mut self.names,
        };
        (&mut self.loader, cx)
    }

    /// نص ملف من المحرر أو من القرص. ملف نعرفه يتغير نصه، والجديد يُحمَّل.
    pub fn set(&mut self, path: Option<&Path>, known: Option<ModuleId>, text: String) -> ModuleId {
        let known = known.or_else(|| path.and_then(|p| self.loader.id(p)));
        if let Some((id, file)) = known.and_then(|id| Some((id, self.module(id).file?))) {
            if self.sm.file(file).src != text {
                self.sm.replace(file, text);
                self.states[id.0 as usize].dirty = true;
            }
            return id;
        }
        let name = path.map_or("<ملف جديد>".to_owned(), |p| p.display().to_string());
        let file = self.sm.add(name, text);
        let (loader, mut cx) = self.shared();
        let loaded = loader.load(&mut cx, file, path);
        let id = loaded.id;
        self.accept(loaded);
        self.collect();
        self.files_changed();
        id
    }

    /// ملف حُذف من القرص وليس مفتوحاً.
    pub fn forget(&mut self, path: &Path) {
        let Some(id) = self.loader.id(path) else {
            return;
        };
        for i in self.importers(id, false) {
            self.states[i.0 as usize].dirty = true;
        }
        self.loader.forget(path, id);
        self.returns.forget(id);
        self.states[id.0 as usize] = State::default();
        self.files_changed();
    }

    /// ظهر ملف أو اختفى، فمن لم يجد وحدة يبحث عنها من جديد.
    pub fn files_changed(&mut self) {
        for (m, s) in self.loader.modules.iter().zip(&mut self.states) {
            s.dirty |= m.missing;
        }
    }

    // ───── التحليل ─────

    /// يحفظ نتائج ما حمّله المحمّل، وما استورده معه.
    fn collect(&mut self) {
        for l in std::mem::take(&mut self.loader.fresh) {
            self.accept(l);
        }
        let count = self.loader.modules.len();
        self.states.resize_with(count, State::default);
    }

    fn accept(&mut self, l: Loaded) {
        self.counts.analyzed += 1;
        self.returns.forget(l.id);
        let i = l.id.0 as usize;
        if self.states.len() <= i {
            self.states.resize_with(i + 1, State::default);
        }
        let face = self.face(l.id);
        self.states[i] = State {
            tokens: Rc::new(l.tokens),
            diags: l.diags,
            facts: l.facts,
            face,
            ..State::default()
        };
    }

    /// يحلل ما تغير، وما يعتمد عليه إن لزم.
    pub fn refresh(&mut self) {
        // يكفي عادة دوران أو ثلاثة. الحد يمنع أن نعلق إن فاتتنا حالة.
        let mut changed = vec![];
        for _ in 0..self.states.len() * 4 + 16 {
            let Some(i) = self.states.iter().position(|s| s.dirty) else {
                break;
            };
            let id = ModuleId(i as u32);
            // لم يسأل أحد عن نواتجها؟ فلا أحد بنى عليها حكماً.
            changed.extend(self.returns.forget(id).map(|before| (id, before)));
            self.again(id);
        }
        self.states.iter_mut().for_each(|s| s.dirty = false);
        self.returns_moved(changed);
    }

    /// تعديل جسم دالة قد يغير نوع ناتجها، فيُعاد فحص من يستعملها. ننتظر حتى يُحلَّل كل ما تغير.
    fn returns_moved(&mut self, changed: Vec<(ModuleId, dad_types::Before)>) {
        let alone = changed.len() == 1;
        for (id, before) in changed {
            let users = self.importers(id, true);
            // وحدات تغيرت معاً، أو يستورد بعضها بعضاً: المقارنة تحتاج نواتج لم تُحسب بعد.
            let simple = alone && !users.contains(&id);
            if simple && self.with_types(|cx| before.still_true(id, cx)) {
                continue;
            }
            for d in users {
                self.returns.forget(d);
                self.states[d.0 as usize].types = None;
            }
        }
    }

    fn again(&mut self, id: ModuleId) {
        let i = id.0 as usize;
        self.states[i].dirty = false;
        let m = self.module(id);
        let before = (m.exports.clone(), m.broken);
        let (deps, face) = (m.deps.clone(), self.states[i].face);
        let (loader, mut cx) = self.shared();
        let Some(loaded) = loader.update(&mut cx, id) else {
            return;
        };
        self.accept(loaded);
        self.collect();
        let m = self.module(id);
        let renamed = before != (m.exports.clone(), m.broken);
        let moved = deps != m.deps;
        let file = m.file;
        if renamed {
            for d in self.importers(id, false) {
                self.states[d.0 as usize].dirty |= d != id;
            }
        }
        if moved {
            for s in &mut self.states {
                let circular = |d: &Diagnostic| d.code == ErrorCode::CIRCULAR_IMPORT;
                s.dirty |= s.diags.iter().any(circular);
            }
            self.states[i].dirty = false;
        }
        let seen = renamed || face != self.states[i].face;
        for d in self.importers(id, true) {
            let s = &mut self.states[d.0 as usize];
            // الفهرس يشير إلى أماكن في الملف الذي تغير.
            s.index = None;
            let points = |d: &Diagnostic| d.labels.iter().any(|l| Some(l.span.file) == file);
            if seen || s.types.iter().flatten().any(points) {
                s.types = None;
            }
            if seen {
                self.returns.forget(d);
            }
        }
    }

    /// من يستورد هذه الوحدة، مباشرة أو عبر غيرها.
    fn importers(&self, id: ModuleId, far: bool) -> Vec<ModuleId> {
        let mut out: Vec<ModuleId> = vec![];
        let mut work = vec![id];
        while let Some(of) = work.pop() {
            for m in self.modules() {
                let uses = self.module(m).deps.iter().any(|(d, _)| *d == of);
                if uses && !out.contains(&m) {
                    out.push(m);
                    if far {
                        work.push(m);
                    }
                }
            }
        }
        out
    }

    /// ما يراه من يستورد الوحدة: كل ما في المستوى الأعلى، لكن الدوال برؤوسها فقط،
    /// والأصناف برؤوس دوالها وأسماء حقولها. تعديل جسم دالة لا يغيره.
    fn face(&self, id: ModuleId) -> u64 {
        let mut h = DefaultHasher::new();
        let mut face = Face {
            sm: &self.sm,
            out: &mut h,
            fields: false,
        };
        for s in &self.module(id).program.stmts {
            face.top(s);
        }
        h.finish()
    }

    pub fn tokens(&self, id: ModuleId) -> Rc<Vec<Token>> {
        self.states[id.0 as usize].tokens.clone()
    }

    pub fn facts(&self, id: ModuleId) -> &Facts {
        &self.states[id.0 as usize].facts
    }

    pub fn program(&self, id: ModuleId) -> Rc<Program> {
        self.module(id).program.clone()
    }

    /// كل ما نقوله عن ملف: أخطاؤه، وإن خلا منها فنصائحه وفحص أنواعه.
    pub fn diagnostics(&mut self, id: ModuleId) -> Vec<Diagnostic> {
        self.refresh();
        let i = id.0 as usize;
        let mut out = self.states[i].diags.clone();
        if out.iter().any(Diagnostic::is_error) {
            return out;
        }
        if self.states[i].lint.is_none() {
            self.states[i].lint = Some(self.lint(id));
        }
        if self.states[i].types.is_none() {
            self.states[i].types = Some(self.check_types(id));
        }
        let s = &self.states[i];
        out.extend(s.lint.iter().flatten().cloned());
        out.extend(s.types.iter().flatten().cloned());
        out
    }

    /// أخطاء الملف نفسه، بلا النصائح وفحص الأنواع.
    pub fn errors(&self, id: ModuleId) -> usize {
        let all = self.states[id.0 as usize].diags.iter();
        all.filter(|d| d.is_error()).count()
    }

    fn lint(&self, id: ModuleId) -> Vec<Diagnostic> {
        let (s, m) = (&self.states[id.0 as usize], self.module(id));
        let name = self.path(id).unwrap_or_default();
        let stem = name.file_stem().unwrap_or_default().to_string_lossy();
        let file = dad_lint::File {
            src: self.text(id),
            tokens: &s.tokens,
            program: &m.program,
            facts: &s.facts,
            exports: &m.exports,
            package: normalize_ident(&stem) == "__وحدة__",
        };
        dad_lint::lint(&file, &self.sm, &self.names)
    }

    fn check_types(&mut self, id: ModuleId) -> Vec<Diagnostic> {
        // وحدة مكسورة قد تخفي ما تعرّفه، فلا نبني عليها حكماً.
        let deps = self.module(id).deps.iter();
        if deps.clone().any(|(d, _)| self.module(*d).broken) {
            return vec![];
        }
        self.counts.typed += 1;
        self.with_types(|cx| dad_types::check(id, cx))
    }

    fn with_types<T>(&self, work: impl FnOnce(&dad_types::Context<'_>) -> T) -> T {
        let modules = self.loader.modules.iter().map(|m| dad_types::Module {
            name: m.name.clone(),
            program: (!m.native).then(|| m.program.clone()),
            broken: m.broken,
            standard: m.standard,
            exports: m.known_exports(),
        });
        let modules: Vec<_> = modules.collect();
        work(&dad_types::Context {
            sm: &self.sm,
            names: &self.names,
            modules: &modules,
            methods: &self.methods,
            errors: dad_runtime::HIERARCHY,
            returns: &self.returns,
        })
    }

    /// يسأل عن أنواع الملف، حتى إن كان فيه خطأ.
    pub fn inspect<T>(&self, id: ModuleId, ask: impl FnOnce(&mut dad_types::Info<'_>) -> T) -> T {
        self.with_types(|cx| dad_types::inspect(id, cx, ask))
    }

    pub fn index(&mut self, id: ModuleId) -> Rc<Index> {
        self.refresh();
        if let Some(i) = &self.states[id.0 as usize].index {
            return i.clone();
        }
        let built = Rc::new(index::build(self, id));
        self.states[id.0 as usize].index = Some(built.clone());
        built
    }

    /// يجرب نصوصاً أخرى لبعض الملفات، ثم يعيد كل شيء كما كان.
    pub fn suppose<T>(
        &mut self,
        texts: Vec<(ModuleId, String)>,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.refresh();
        let mut old = vec![];
        for (id, text) in texts {
            let Some(file) = self.module(id).file else {
                continue;
            };
            let src = self.sm.file(file).src.clone();
            self.sm.replace(file, text);
            old.push((id, file, src));
        }
        let ids: Vec<ModuleId> = old.iter().map(|o| o.0).collect();
        let kept: Vec<State> = ids
            .iter()
            .map(|id| std::mem::take(&mut self.states[id.0 as usize]))
            .collect();
        let returns = std::mem::take(&mut self.returns);
        self.reload(&ids);
        let out = work(self);
        for (_, file, src) in old {
            self.sm.replace(file, src);
        }
        self.reload(&ids);
        for (id, s) in ids.iter().zip(kept) {
            self.states[id.0 as usize] = s;
        }
        self.returns = returns;
        out
    }

    /// مرتان: ملف قد يستورد من ملف لم يأتِ دوره بعد.
    fn reload(&mut self, ids: &[ModuleId]) {
        let rounds = if ids.len() > 1 { 2 } else { 1 };
        for id in std::iter::repeat_n(ids, rounds).flatten() {
            let (loader, mut cx) = self.shared();
            if let Some(l) = loader.update(&mut cx, *id) {
                self.accept(l);
                self.collect();
            }
        }
    }

    // ───── التوثيق ─────

    /// شرح وحدة من المكتبة القياسية أو من ملف للمستخدم.
    pub fn docs(&mut self, id: ModuleId) -> Option<Rc<dad_doc::Module>> {
        let m = self.module(id);
        let name = m.name.clone();
        if m.native {
            let native = dad_std::MODULES.iter().find(|n| n.name == name)?;
            let found = self.library.entry(name);
            let found = found.or_insert_with(|| Some(Rc::new(dad_doc::native(native))));
            return found.clone();
        }
        let src = self.text(id);
        if dad_loader::is_std(&self.source(id)?.name) {
            if !self.library.contains_key(&name) {
                let read = dad_doc::read(&name, src, dad_std::MODULES);
                self.library.insert(name.clone(), read.ok().map(Rc::new));
            }
            return self.library[&name].clone();
        }
        let read = dad_doc::read(&name, src, dad_std::MODULES);
        read.ok().map(Rc::new)
    }
}

struct Face<'a> {
    sm: &'a SourceMap,
    out: &'a mut DefaultHasher,
    /// داخل دالة صنف: نهتم بما يُسند إلى حقول الكائن فقط.
    fields: bool,
}

impl Face<'_> {
    fn head(&mut self, f: &FuncDecl) {
        for d in &f.decorators {
            self.sm.text(d.span).hash(self.out);
        }
        f.is_async.hash(self.out);
        f.generator.hash(self.out);
        self.sm.text(f.head).hash(self.out);
    }

    fn top(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::FuncDecl(f) => self.head(f),
            StmtKind::ClassDecl(c) => {
                for d in c.decorators.iter().chain(&c.parent) {
                    self.sm.text(d.span).hash(self.out);
                }
                c.name.sym.hash(self.out);
                for s in &c.body.stmts {
                    let StmtKind::FuncDecl(f) = &s.kind else {
                        self.sm.text(s.span).hash(self.out);
                        continue;
                    };
                    self.head(f);
                    self.fields = true;
                    self.block(&f.body);
                    self.fields = false;
                }
            }
            _ => self.sm.text(s.span).hash(self.out),
        }
    }
}

impl Visitor for Face<'_> {
    fn stmt(&mut self, s: &Stmt) {
        let one = match &s.kind {
            StmtKind::Assign { target, .. } => std::slice::from_ref(target),
            StmtKind::AssignMany { targets, .. } => targets,
            _ => &[],
        };
        for t in one {
            if let (true, ExprKind::Attr { name, .. }) = (self.fields, &t.kind) {
                name.sym.hash(self.out);
            }
        }
        walk_stmt(self, s);
    }
}
