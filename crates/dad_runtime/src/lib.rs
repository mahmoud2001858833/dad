//! وقت التشغيل: القيم، والعمليات عليها، والدوال المدمجة، والوحدات، والاستثناءات.
//!
//! يستعمله محركا التنفيذ معاً: المفسّر الشجري (dad_interp) والآلة الافتراضية (dad_vm). كل ما هنا
//! لا يعرف أيهما يعمل، وعندما يحتاج تشغيل دالة كتبها المستخدم يطلب ذلك من [`Engine`].

mod attention;
mod attrs;
pub mod bridge;
mod builtins;
mod bytes;
mod call;
mod class;
mod collections;
mod debug;
pub mod encoding;
mod fields;
mod foreign;
pub mod generator;
mod heap;
mod iter;
pub mod matching;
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
mod with;
mod written;

pub use attention::{Place, Profile, Signal};
pub use attrs::{bind, Method};
pub use bridge::Native;
pub use builtins::described;
pub use builtins::reading_input;
pub use bytes::find as find_bytes;
pub use collections::Bounds;
pub use debug::{Debugger, Place as VarPlace};
pub use foreign::{is_foreign, Foreign, FOREIGN};
pub use generator::{generator, GenObj, GenState, Resume, Saved, Step};
pub use heap::{heap, Each, Gc, Heap, Hold, Stats};
pub use iter::{Iter, IterObj};
pub use ops::{error, from_big, too_many, MAX_ITEMS};
pub use raise::{Eval, Raise, Stop, What, HIERARCHY};
pub use value::*;
pub use written::{Writer, WHOLE};

use dad_ast::{FuncDecl, ModuleId, Program};
use dad_diagnostics::ErrorCode;
use dad_lexer::normalize_ident;
use dad_loader::{Module, NativeModule};
use dad_span::{Interner, SourceMap, Span, Symbol};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Write;
use std::rc::Rc;
use std::sync::Arc;
use types::{Syms, Types};

/// أقصى عمق لتعبير واحد. كل استدعاء دالة يبدأ عداً جديداً.
pub const MAX_DEPTH: usize = 10_000;

/// حجم المكدس المطلوب للخيط الذي يعمل فيه المفسّر والمحلل النحوي.
/// في wasm32 تحدده إعدادات الربط في crates/dad_wasm، ومكدس المتصفح نفسه أصغر منه بكثير.
#[cfg(not(target_arch = "wasm32"))]
pub const STACK_SIZE: usize = 512 * 1024 * 1024;
#[cfg(target_arch = "wasm32")]
pub const STACK_SIZE: usize = 16 * 1024 * 1024;

/// ما نتركه من المكدس لبناء رسالة الخطأ وعرضها.
const STACK_RESERVE: usize = STACK_SIZE / 16;

/// يقرأ سطراً من الإدخال ويضيفه إلى النص، مثل `Stdin::read_line`.
pub type ReadLine = Box<dyn FnMut(&mut String) -> std::io::Result<usize>>;

/// محرك تنفيذ: كيف تعمل شيفرة المستخدم.
pub trait Engine: Sync {
    /// أقصى عدد من الاستدعاءات المتداخلة، إن لم يطلب المستخدم غيره.
    fn max_calls(&self) -> usize;

    /// يستدعي دالة وينتظر ناتجها. الكائن الذي قبل النقطة في `a.this`.
    fn call(&self, rt: &mut Runtime, f: Gc<Func>, a: Args<'_>) -> Eval<Value>;

    /// يكمل مولداً متوقفاً إلى أن يتوقف من جديد أو ينتهي.
    fn resume(&self, rt: &mut Runtime, g: Gc<GenObj>, how: Resume, span: Span) -> Eval<Step>;

    /// ينفذ وحدة. `interactive` تطبع ناتج كل جملة تعبير، كما في الطرفية التفاعلية.
    fn run(&self, rt: &mut Runtime, id: ModuleId, interactive: bool) -> Eval<()>;
}

/// أين ينفَّذ الكود الآن في المفسّر الشجري.
#[derive(Clone, Default)]
pub struct TreeFrame {
    pub scope: Option<Gc<Scope>>,
    pub module: ModuleId,
    /// داخل دالة صنف: الكائن، والصنف الذي كُتبت فيه الدالة.
    pub this: Option<(Value, Gc<Class>)>,
    /// الصنف الذي كُتبت الدالة فيه، ولو كانت @ثابتة.
    pub owner: Option<Gc<Class>>,
    /// رأس الدالة واسمها كما يظهر. غائب في الوحدات.
    pub info: Option<(Rc<FuncInfo>, Rc<str>)>,
}

/// استدعاء جارٍ في الآلة الافتراضية.
pub struct Frame {
    pub code: Rc<Code>,
    /// غائبة في الوحدات.
    pub func: Option<Gc<Func>>,
    pub module: ModuleId,
    /// رقم التعليمة التالية.
    pub ip: usize,
    /// مكان أول خانة محلية على المكدس.
    pub base: usize,
    /// طول المكدس بعد الرجوع، قبل وضع الناتج.
    pub ret: usize,
    pub kind: FrameKind,
}

pub enum FrameKind {
    Call,
    /// بدأه وقت التشغيل لا تعليمة استدعاء، وعنده تنتهي حلقة التنفيذ.
    Entry,
    /// دالة «بناء»: الناتج هو الكائن، مهما أرجعت.
    Construct(Value),
    /// جسم مولد. عند توقفه يعود الإطار إليه، والقيمة إلى من استأنفه.
    Generator(Gc<GenObj>, By),
}

/// من استأنف المولد؟
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// وقت التشغيل، وعنده تنتهي حلقة التنفيذ.
    Engine,
    /// تعليمة `ForIter`، وعند انتهاء المولد نقفز إلى هدفها.
    For,
    /// تعليمة `SendNext`، وعند انتهائه نضع ما أرجعه ونقفز إلى هدفها.
    Send,
}

/// ما تحتاجه حلقة الأحداث من كائنات. الحلقة نفسها في مكتبة `dad_std`.
#[derive(Default)]
pub struct Events {
    /// حان دورها.
    pub ready: VecDeque<Value>,
    /// تنتظر حدثاً برقمه.
    pub waiting: HashMap<i64, Value>,
    /// كل مهمة لم تنته، بترتيب إنشائها.
    pub tasks: BTreeMap<i64, Value>,
    /// كم من الجاهزين بقي قبل أن نلتفت إلى الأحداث.
    pub turn: usize,
    pub last: i64,
}

/// حالة الآلة الافتراضية.
#[derive(Default)]
pub struct Machine {
    /// مكدس واحد لكل الدوال: خانات كل دالة، وفوقها قيمها المؤقتة.
    pub stack: Vec<Value>,
    pub frames: Vec<Frame>,
    /// المتغيرات الملتقطة التي ما زالت على المكدس، الأقرب إلى القاع أولاً.
    pub open: Vec<(usize, Gc<Upvalue>)>,
    /// أخطاء بانتظار من يلتقطها، الأحدث أخيراً.
    pub pending: Vec<Box<Raise>>,
    /// قوائم فارغة نعيد استعمالها لقيم الاستدعاء.
    pub spare: Vec<Vec<Value>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Running,
    Done,
}

/// وحدة أثناء التشغيل.
pub struct Loaded {
    pub name: String,
    pub program: Rc<Program>,
    pub slots: HashMap<Symbol, u32>,
    pub exports: Vec<Symbol>,
    pub globals: Vec<Value>,
    pub children: HashMap<Symbol, ModuleId>,
    pub state: State,
}

pub struct Runtime {
    pub sm: SourceMap,
    pub names: Interner,
    out: Box<dyn Write>,
    input: ReadLine,
    /// يصل من خارج البرنامج: Ctrl+C، وطلب عيّنة.
    signal: Arc<Signal>,
    limit: Option<attention::Steps>,
    profile: Option<Box<Profile>>,
    /// معاملات سطر الأوامر، تقرؤها الوحدة «نظام».
    pub args: Vec<String>,
    /// الوحدات المكتوبة بـ Rust التي يستطيع البرنامج استيرادها.
    natives: &'static [&'static Native],
    /// طباعة الأعداد بالأرقام الغربية، يغيّرها ضبط_الأرقام.
    western: bool,
    engine: &'static dyn Engine,
    pub max_calls: usize,
    /// تداخل العملية الحالية. كل استدعاء دالة يبدأ عداً جديداً.
    pub depth: usize,
    /// الدوال التي بدأت ولم تنته.
    pub calls: usize,
    /// عنوان أول مكدس الخيط تقريباً.
    stack: usize,
    /// الاستثناء الذي يعالجه «التقط» الآن، وتعيد «ارفع» وحدها رفعه.
    pub handling: Option<Gc<Instance>>,
    /// ما نطبعه الآن، لنكتشف القائمة التي تحتوي نفسها.
    showing: Vec<usize>,
    pub modules: Vec<Loaded>,
    main: ModuleId,
    pub builtins: Vec<Value>,
    builtin_ids: HashMap<Symbol, u32>,
    types: Types,
    pub syms: Syms,
    pub tree: TreeFrame,
    pub vm: Machine,
    pub heap: &'static Heap,
    pub events: Events,
    /// صاحب الكائنات التي من لغة أخرى، إن بدأ عمله.
    pub foreign: Option<Rc<dyn Foreign>>,
    /// كيف نعرض خطأ لا يوقف البرنامج.
    pub show_error: fn(&SourceMap, &dad_diagnostics::Diagnostic),
    /// أين يكتب العمّال، ولكل منهم وقت تشغيل وحده.
    pub worker_out: fn() -> Box<dyn Write>,
    debugger: Option<Box<dyn Debugger>>,
    /// قيم يعرضها المنقّح الآن، فلا تُحرَّر.
    pub watched: Vec<Value>,
    /// هل نطبع سطراً عن كل جمع؟
    gc_log: bool,
    /// رؤوس الدوال التي رآها المفسّر الشجري. المفتاح عنوان التعريف، ونبقيه حياً حتى لا يتكرر.
    infos: HashMap<usize, (Rc<FuncDecl>, Rc<FuncInfo>)>,
}

fn stack_now() -> usize {
    let here = 0u8;
    std::ptr::from_ref(&here) as usize
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(f) = self.foreign.take() {
            f.close(self);
        }
        self.heap.closed();
        if self.gc_log {
            let s = self.heap.stats();
            eprintln!(
                "المجموع: {} جمع، وأطول توقف {:.3} مللي ثانية",
                s.collections,
                s.longest.as_secs_f64() * 1000.0
            );
        }
    }
}

impl Runtime {
    pub fn new(
        out: Box<dyn Write>,
        input: ReadLine,
        signal: Arc<Signal>,
        args: Vec<String>,
        engine: &'static dyn Engine,
    ) -> Self {
        let heap = heap();
        heap.opened();
        let mut names = Interner::new();
        let syms = Syms::new(&mut names);
        let types = Types::new(&mut names);
        let (builtins, builtin_ids) = builtins::table(&mut names, &types);
        Runtime {
            sm: SourceMap::new(),
            names,
            out,
            input,
            signal,
            limit: None,
            profile: None,
            args,
            natives: &[],
            western: false,
            depth: 0,
            calls: 0,
            stack: stack_now(),
            engine,
            max_calls: engine.max_calls(),
            tree: TreeFrame::default(),
            vm: Machine::default(),
            infos: HashMap::new(),
            heap,
            events: Events::default(),
            foreign: None,
            show_error: |_, d| dad_host::error(&format!("{}\n", d.message)),
            worker_out: || Box::new(std::io::BufWriter::new(std::io::stdout())),
            debugger: None,
            watched: vec![],
            gc_log: dad_host::env::var("DAD_GC_LOG").is_some_and(|v| v == "1"),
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

    /// يضيف وحدات المكتبة. الوصف الذي يحتاجه المحمّل في الناتج.
    pub fn install(&mut self, natives: &'static [&'static Native]) -> Vec<NativeModule> {
        self.natives = natives;
        let info = |m: &&Native| NativeModule {
            name: m.name,
            names: m.names,
        };
        natives.iter().map(info).collect()
    }

    /// أرقام الأسماء المدمجة، يحتاجها المحلل الدلالي.
    /// القيمة المدمجة بهذا الاسم، مثل `طول`.
    pub fn builtin(&self, name: Symbol) -> Option<Value> {
        let at = self.builtin_ids.get(&name)?;
        self.builtins.get(*at as usize).copied()
    }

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
        self.tree = TreeFrame::default();
        self.vm = Machine::default();
        self.heap.restart();
    }

    /// ينفذ مدخلاً في الطرفية التفاعلية، ويطبع تمثيل كل تعبير فيه.
    pub fn run_entry(&mut self, id: ModuleId) -> Result<(), Stop> {
        self.start(id);
        self.modules[id.0 as usize].state = State::Done;
        let result = self.engine.run(self, id, true);
        let _ = self.out.flush();
        result.map_err(|r| self.finish(r))
    }

    /// ينفذ وحدة مرة واحدة، مهما تكرر طلبها.
    pub fn run_module(&mut self, id: ModuleId) -> Eval<()> {
        let i = id.0 as usize;
        if self.modules[i].state != State::Waiting {
            return Ok(());
        }
        self.modules[i].state = State::Running;
        let result = self.engine.run(self, id, false);
        self.modules[i].state = match &result {
            Ok(()) => State::Done,
            Err(_) => State::Waiting,
        };
        result
    }

    /// يستدعي دالة من وحدة منفَّذة، ويستخدمه الأمر dad test.
    pub fn call_global(&mut self, id: ModuleId, name: &str) -> Result<(), Stop> {
        self.start(id);
        let slot = self
            .names
            .find(&normalize_ident(name))
            .and_then(|s| self.modules[id.0 as usize].slots.get(&s).copied());
        let Some(slot) = slot else { return Ok(()) };
        let f = self.modules[id.0 as usize].globals[slot as usize];
        let span = match &f {
            Value::Function(f) => f.get().info.head,
            _ => return Ok(()),
        };
        let result = self.call_with(&f, None, Args::inner(span, &[]));
        let _ = self.out.flush();
        result.map(|_| ()).map_err(|r| self.finish(r))
    }

    /// ينفذ وحدة (وما تستورده) ثم `work`، بلا برنامج رئيسي حولهما. يستعمله العمّال.
    /// مع الخطأ اسم صنفه ثم أسماء أصوله.
    pub fn call_apart<T>(
        &mut self,
        module: Option<ModuleId>,
        work: impl FnOnce(&mut Runtime) -> Eval<T>,
    ) -> Result<T, (Stop, Vec<String>)> {
        self.start(ModuleId(u32::MAX));
        let first = module.map_or(Ok(()), |id| self.run_module(id));
        let result = first.and_then(|()| work(self));
        let _ = self.out.flush();
        result.map_err(|r| {
            let class = self.raised_class(&r);
            let info = class.info();
            let above = info.mro.iter().map(|c| c.info().name.clone());
            let names = std::iter::once(info.name.clone()).chain(above).collect();
            drop(info);
            (self.finish(r), names)
        })
    }

    /// قيمة اسم في المستوى الأعلى من وحدة.
    pub fn top_level(&self, id: ModuleId, name: &str) -> Option<Value> {
        let m = &self.modules[id.0 as usize];
        let slot = m.slots.get(&self.names.find(name)?)?;
        let v = m.globals.get(*slot as usize)?;
        (!matches!(v, Value::Unset)).then_some(*v)
    }

    /// الوحدة التي عُرّفت هذه القيمة في مستواها الأعلى، واسمها فيها بشكله المطبَّع.
    pub fn place_of(&self, f: &Value) -> Option<(ModuleId, String)> {
        let Value::Function(f) = f else { return None };
        let own = f.get().module.0 as usize;
        // وحدتها أولاً: غيرها قد يكون استوردها فقط.
        let order = std::iter::once(own).chain((0..self.modules.len()).filter(|i| *i != own));
        for i in order {
            let m = &self.modules[i];
            for (name, slot) in &m.slots {
                let same =
                    |v: &Value| matches!(v, Value::Function(g) if g.address() == f.address());
                if m.globals.get(*slot as usize).is_some_and(same) {
                    return Some((ModuleId(i as u32), self.names.resolve(*name).to_owned()));
                }
            }
        }
        None
    }

    pub fn engine(&self) -> &'static dyn Engine {
        self.engine
    }

    pub fn western(&self) -> bool {
        self.western
    }

    pub fn set_western(&mut self, western: bool) {
        self.western = western;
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

    /// أسماء الدوال الملحقة بكل نوع مدمج، بشكلها المطبَّع. يحتاجها مدقق الأنواع.
    pub fn builtin_methods(&self) -> Vec<(&'static str, Vec<String>)> {
        let t = &self.types;
        let all = [
            ("نص", t.str),
            ("قائمة", t.list),
            ("قاموس", t.dict),
            ("مجموعة", t.set),
            ("صف", t.tuple),
            ("صحيح", t.int),
            ("عشري", t.float),
            ("منطقي", t.bool),
            ("مدى", t.range),
            ("بايتات", t.bytes),
        ];
        let names = |c: Gc<Class>| {
            let attrs = c.attrs.borrow();
            let names = attrs.keys();
            names.map(|s| self.names.resolve(s).to_owned()).collect()
        };
        all.map(|(name, c)| (name, names(c))).to_vec()
    }

    pub fn is_main(&self, id: ModuleId) -> bool {
        id == self.main
    }

    pub fn info(&mut self, f: &Rc<FuncDecl>) -> Rc<FuncInfo> {
        let (_, info) = self
            .infos
            .entry(Rc::as_ptr(f) as usize)
            .or_insert_with(|| (f.clone(), Rc::new(FuncInfo::of(f))));
        info.clone()
    }

    /// يعرض ما طُبع حتى الآن، قبل انتظار طويل.
    pub fn flush(&mut self) {
        let _ = self.out.flush();
    }

    /// من أين تقرأ «اقرأ».
    pub fn set_input(&mut self, input: ReadLine) {
        self.input = input;
    }

    pub fn sym(&mut self, name: &str) -> Symbol {
        self.names.intern_as(&normalize_ident(name), name)
    }

    /// نقطة آمنة: كل ما يحتاجه البرنامج في جذر، أو محمي بـ [`Hold`].
    #[inline(always)]
    pub fn safepoint(&mut self) {
        if self.heap.wanted() {
            self.collect_garbage();
        }
    }

    #[cold]
    fn collect_garbage(&mut self) {
        self.heap.collect(self.gc_log, |m| self.roots(m));
    }

    /// كل مكان خارج الكومة فيه قيمة تبقى بين جملة وأخرى. البنية مفككة، فلا يُنسى حقل جديد.
    fn roots(&self, m: &mut heap::Marker) {
        let Runtime {
            handling,
            modules,
            builtins,
            types,
            tree,
            vm,
            events,
            foreign,
            watched,
            sm: _,
            names: _,
            out: _,
            input: _,
            signal: _,
            limit: _,
            profile: _,
            args: _,
            natives: _,
            western: _,
            engine: _,
            max_calls: _,
            depth: _,
            calls: _,
            stack: _,
            showing: _,
            main: _,
            builtin_ids: _,
            syms: _,
            heap: _,
            show_error: _,
            worker_out: _,
            debugger: _,
            gc_log: _,
            infos: _,
        } = self;
        if let Some(i) = handling {
            m.mark(*i);
        }
        for loaded in modules {
            m.values(&loaded.globals);
        }
        m.values(builtins);
        m.values(watched);
        types.mark(m);
        let TreeFrame {
            scope,
            module: _,
            this,
            owner,
            info: _,
        } = tree;
        if let Some(s) = scope {
            m.mark(*s);
        }
        if let Some(class) = owner {
            m.mark(*class);
        }
        if let Some((v, class)) = this {
            m.values([v]);
            m.mark(*class);
        }
        let Machine {
            stack,
            frames,
            open,
            pending,
            // فارغة دائماً بين استعمال وآخر.
            spare: _,
        } = vm;
        m.values(stack);
        for f in frames {
            let Frame {
                code,
                func,
                module: _,
                ip: _,
                base: _,
                ret: _,
                kind,
            } = f;
            code.mark(m);
            if let Some(f) = func {
                m.mark(*f);
            }
            match kind {
                FrameKind::Call | FrameKind::Entry => {}
                FrameKind::Construct(v) => m.values([v]),
                FrameKind::Generator(g, _) => m.mark(*g),
            }
        }
        for (_, u) in open {
            m.mark(*u);
        }
        for r in pending {
            r.mark(m);
        }
        let Events {
            ready,
            waiting,
            tasks,
            turn: _,
            last: _,
        } = events;
        m.values(ready);
        m.values(waiting.values());
        m.values(tasks.values());
        if let Some(f) = foreign {
            m.values(&f.held());
        }
    }

    /// آخر سطر كتبه المستخدم في سلسلة الاستدعاء الحالية، لا سطر من المكتبة القياسية.
    pub fn user_place(&self) -> Option<Span> {
        self.vm.frames.iter().rev().find_map(|f| {
            let place = f.code.places.get(f.ip.checked_sub(1)?)?;
            let at = *f.code.spans.get(*place as usize)?;
            (!dad_loader::is_std(&self.sm.file(at.file).name)).then_some(at)
        })
    }

    /// هل اقترب مكدس الخيط من نهايته؟
    pub fn stack_low(&self) -> bool {
        self.stack.abs_diff(stack_now()) > STACK_SIZE - STACK_RESERVE
    }

    /// يزيد تداخل العملية الحالية. من يستدعيها ينقصه عند الانتهاء.
    pub fn enter(&mut self, span: Span) -> Eval<()> {
        if self.depth >= MAX_DEPTH || self.stack_low() {
            return Err(self.too_nested(span));
        }
        self.depth += 1;
        Ok(())
    }

    fn deeper<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> Eval<T>) -> Eval<T> {
        self.enter(span)?;
        let r = f(self);
        self.depth -= 1;
        r
    }

    pub fn too_nested(&self, span: Span) -> Box<Raise> {
        if self.calls > MAX_DEPTH / 10 {
            return self.too_deep(span);
        }
        error(ErrorCode::TOO_DEEP, "العملية أطول من أن تُحسب مرة واحدة")
            .label(span, "تداخل عميق جداً")
            .help("قسّمها إلى أجزاء، واحفظ كل جزء في متغير")
            .into()
    }

    pub fn too_deep(&self, span: Span) -> Box<Raise> {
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
