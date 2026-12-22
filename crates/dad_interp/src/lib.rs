//! المفسّر الشجري: يمشي على الشجرة وينفذها مباشرة.
//!
//! بطيء مقارنة بالآلة الافتراضية القادمة، لكنه بسيط، ويبقى مرجعاً لصحة النتائج.
//! الأسماء محلولة مسبقاً (انظر dad_resolver)، فكل اسم يعرف خانته مباشرة.

mod attrs;
mod builtins;
mod call;
mod class;
mod collections;
mod eval;
mod exec;
mod iter;
mod modules;
mod number;
mod ops;
mod raise;
mod show;
mod sort;
mod strings;
mod text;
mod types;
mod value;

pub use builtins::reading_input;
pub use modules::NATIVE_MODULES;
pub use raise::{Stop, HIERARCHY};
pub use value::Value;

pub(crate) use raise::Eval;

use dad_ast::{ModuleId, Program, StmtKind};
use dad_diagnostics::ErrorCode;
use dad_lexer::normalize_ident;
use dad_loader::Module;
use dad_span::{Interner, SourceMap, Span, Symbol};
use ops::error;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use types::{Syms, Types};
use value::{Class, Instance, Scope};

/// أقصى عمق لتعبير واحد. كل استدعاء دالة يبدأ عداً جديداً.
const MAX_DEPTH: usize = 10_000;

/// أقصى عدد من الاستدعاءات المتداخلة.
const MAX_CALLS: usize = 10_000;

/// حجم المكدس المطلوب للخيط الذي يعمل فيه المفسّر والمحلل النحوي.
pub const STACK_SIZE: usize = 512 * 1024 * 1024;

/// ما نتركه من المكدس لبناء رسالة الخطأ وعرضها.
const STACK_RESERVE: usize = 32 * 1024 * 1024;

/// يقرأ سطراً من الإدخال ويضيفه إلى النص، مثل `Stdin::read_line`.
pub type ReadLine = Box<dyn FnMut(&mut String) -> std::io::Result<usize>>;

/// أين ينفَّذ الكود الآن.
#[derive(Clone)]
struct Frame {
    scope: Option<Rc<Scope>>,
    module: ModuleId,
    /// داخل دالة صنف: الكائن، والصنف الذي كُتبت فيه الدالة.
    this: Option<(Value, Rc<Class>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Waiting,
    Running,
    Done,
}

/// وحدة أثناء التشغيل.
struct Loaded {
    name: String,
    program: Rc<Program>,
    slots: HashMap<Symbol, u32>,
    exports: Vec<Symbol>,
    globals: Vec<Value>,
    children: HashMap<Symbol, ModuleId>,
    state: State,
}

pub struct Interp {
    pub sm: SourceMap,
    pub names: Interner,
    out: Box<dyn Write>,
    input: ReadLine,
    /// يصبح صح عند ضغط Ctrl+C.
    interrupt: Arc<AtomicBool>,
    /// معاملات سطر الأوامر، تقرؤها الوحدة «نظام».
    args: Vec<String>,
    /// طباعة الأعداد بالأرقام الغربية، يغيّرها ضبط_الأرقام.
    western: bool,
    depth: usize,
    calls: usize,
    /// عنوان أول المكدس تقريباً.
    stack: usize,
    frame: Frame,
    /// الاستثناء الذي يعالجه «التقط» الآن، وتعيد «ارفع» وحدها رفعه.
    handling: Option<Rc<Instance>>,
    /// ما نطبعه الآن، لنكتشف القائمة التي تحتوي نفسها.
    showing: Vec<usize>,
    modules: Vec<Loaded>,
    main: ModuleId,
    builtins: Vec<Value>,
    builtin_ids: HashMap<Symbol, u32>,
    types: Types,
    syms: Syms,
}

fn stack_now() -> usize {
    let here = 0u8;
    std::ptr::from_ref(&here) as usize
}

impl Interp {
    pub fn new(
        out: Box<dyn Write>,
        input: ReadLine,
        interrupt: Arc<AtomicBool>,
        args: Vec<String>,
    ) -> Self {
        let mut names = Interner::new();
        let syms = Syms::new(&mut names);
        let types = Types::new(&mut names);
        let (builtins, builtin_ids) = builtins::table(&mut names, &types);
        Interp {
            sm: SourceMap::new(),
            names,
            out,
            input,
            interrupt,
            args,
            western: false,
            depth: 0,
            calls: 0,
            stack: stack_now(),
            frame: Frame {
                scope: None,
                module: ModuleId(0),
                this: None,
            },
            handling: None,
            showing: vec![],
            modules: vec![],
            main: ModuleId(0),
            builtins,
            builtin_ids,
            types,
            syms,
        }
    }

    /// أرقام الأسماء المدمجة، يحتاجها المحلل الدلالي.
    pub fn builtin_ids(&self) -> HashMap<Symbol, u32> {
        self.builtin_ids.clone()
    }

    /// يأخذ ما حمّله المحمّل. الوحدات التي نعرفها تبقى قيمها، ويتحدث برنامجها وأسماؤها.
    pub fn take_modules(&mut self, modules: &[Module]) {
        for (i, m) in modules.iter().enumerate() {
            if self.modules.len() <= i {
                self.modules.push(Loaded {
                    name: m.name.clone(),
                    program: m.program.clone(),
                    slots: HashMap::new(),
                    exports: vec![],
                    globals: vec![],
                    children: HashMap::new(),
                    state: State::Waiting,
                });
                if m.native {
                    self.fill_native(i, &m.name);
                }
            }
            let known = &mut self.modules[i];
            known.exports.clone_from(&m.exports);
            if m.native {
                continue;
            }
            known.program = m.program.clone();
            known.slots = m.scope.names.iter().map(|(s, g)| (*s, g.slot)).collect();
            known.globals.resize(m.scope.count as usize, Value::Unset);
        }
    }

    /// ينفذ برنامجاً حمّله المحمّل بلا أخطاء.
    pub fn run(&mut self, id: ModuleId) -> Result<(), Stop> {
        self.start(id);
        let result = self.run_module(id);
        // ما طُبع قبل الخطأ يجب أن يظهر قبله.
        let _ = self.out.flush();
        result.map_err(|r| self.finish(r))
    }

    fn start(&mut self, id: ModuleId) {
        self.stack = stack_now();
        self.main = id;
        self.calls = 0;
        self.depth = 0;
        self.showing.clear();
        self.handling = None;
        self.frame = Frame {
            scope: None,
            module: id,
            this: None,
        };
    }

    /// ينفذ مدخلاً في الطرفية التفاعلية، ويطبع تمثيل كل تعبير فيه.
    pub fn run_entry(&mut self, id: ModuleId) -> Result<(), Stop> {
        self.start(id);
        self.modules[id.0 as usize].state = State::Done;
        let program = self.modules[id.0 as usize].program.clone();
        let result = self.entry(&program);
        let _ = self.out.flush();
        result.map_err(|r| self.finish(r))
    }

    fn entry(&mut self, program: &Program) -> Eval<()> {
        self.hoist(program)?;
        for s in &program.stmts {
            if let StmtKind::Expr(e) = &s.kind {
                let v = self.eval(e)?;
                if !matches!(v, Value::Null) {
                    let text = self.repr(&v, e.span)?;
                    self.write(&(text + "\n"), e.span)?;
                }
            } else {
                self.exec(s)?;
            }
        }
        Ok(())
    }

    /// يستدعي دالة من وحدة منفَّذة، ويستخدمه الأمر dad test.
    pub fn call_global(&mut self, id: ModuleId, name: &str) -> Result<(), Stop> {
        self.start(id);
        let slot = self
            .names
            .find(&normalize_ident(name))
            .and_then(|s| self.modules[id.0 as usize].slots.get(&s).copied());
        let Some(slot) = slot else { return Ok(()) };
        let f = self.modules[id.0 as usize].globals[slot as usize].clone();
        let span = match &f {
            Value::Function(f) => f.decl.head,
            _ => return Ok(()),
        };
        let result = self.call_with(&f, None, value::Args::inner(span, []));
        let _ = self.out.flush();
        result.map(|_| ()).map_err(|r| self.finish(r))
    }

    /// الأسماء بعد النقطة لقيمة في المستوى الأعلى، لإكمال الكتابة في الطرفية.
    pub fn completions(&self, id: ModuleId, path: &[&str]) -> Vec<String> {
        let Some((first, rest)) = path.split_first() else {
            return vec![];
        };
        let Some(sym) = self.names.find(&normalize_ident(first)) else {
            return vec![];
        };
        let Some(m) = self.modules.get(id.0 as usize) else {
            return vec![];
        };
        let global = m.slots.get(&sym).and_then(|s| m.globals.get(*s as usize));
        let builtin = self.builtin_ids.get(&sym);
        let builtin = builtin.and_then(|i| self.builtins.get(*i as usize));
        let Some(mut v) = global.or(builtin).cloned() else {
            return vec![];
        };
        for part in rest {
            let Some(sym) = self.names.find(&normalize_ident(part)) else {
                return vec![];
            };
            match self.stored(&v, sym) {
                Some(next) => v = next,
                None => return vec![],
            }
        }
        let all = self.attr_names(&v);
        all.iter()
            .map(|s| self.names.shown(*s).to_owned())
            .filter(|n| !n.starts_with("عامل ") && !n.starts_with('_'))
            .collect()
    }

    pub fn builtin_names(&self) -> Vec<String> {
        let mut all: Vec<_> = self.builtin_ids.iter().collect();
        all.sort_by_key(|(_, i)| **i);
        all.iter()
            .map(|(s, _)| self.names.shown(**s).to_owned())
            .collect()
    }

    fn sym(&mut self, name: &str) -> Symbol {
        self.names.intern_as(&normalize_ident(name), name)
    }

    /// يُفحص في كل دورة حلقة وكل استدعاء.
    fn tick(&mut self, span: Span) -> Eval<()> {
        if self.interrupt.load(Ordering::Relaxed) {
            self.interrupt.store(false, Ordering::Relaxed);
            return Err(error(ErrorCode::INTERRUPTED, "أوقف المستخدم البرنامج")
                .label(span, "كان البرنامج هنا")
                .into());
        }
        Ok(())
    }

    fn stack_low(&self) -> bool {
        self.stack.abs_diff(stack_now()) > STACK_SIZE - STACK_RESERVE
    }

    fn deeper<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> Eval<T>) -> Eval<T> {
        if self.depth >= MAX_DEPTH || self.stack_low() {
            if self.calls > MAX_DEPTH / 10 {
                return Err(self.too_deep(span));
            }
            return Err(
                error(ErrorCode::TOO_DEEP, "العملية أطول من أن تُحسب مرة واحدة")
                    .label(span, "تداخل عميق جداً")
                    .help("قسّمها إلى أجزاء، واحفظ كل جزء في متغير")
                    .into(),
            );
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn too_deep(&self, span: Span) -> Box<raise::Raise> {
        error(ErrorCode::TOO_DEEP, "تجاوزت أقصى عمق للتكرار")
            .label(
                span,
                format!(
                    "{} استدعاء متداخل لم ينته أي منها",
                    dad_span::eastern(self.calls)
                ),
            )
            .help("هل نسيت الحالة الأساسية، أي الشرط الذي يوقف الدالة عن استدعاء نفسها؟")
            .help("إن كان العدد كبيراً فعلاً، فاستخدم حلقة بدل التكرار")
            .into()
    }
}
