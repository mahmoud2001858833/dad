//! ما يراه المستخدم والبرنامج متوقف: الأسماء وقيمها، وحساب تعبير يكتبه.

use dad_ast::{ExprKind, ModuleId, StmtKind};
use dad_diagnostics::Diagnostic;
use dad_lexer::{tokenize, TokenKind};
use dad_loader::{Loader, Shared};
use dad_runtime::{Args, Eval, Gc, Instance, Raise, Runtime, Stop, Value, VarPlace};
use dad_span::{eastern, FileId, Span, Symbol};
use std::collections::HashMap;

/// اسم الدالة التي نضع فيها التعبير. لا يكتبه أحد.
const WRAPPER: &str = "__منقح__";
/// أكثر ما نعرضه من قيمة في سطرها.
const ITEMS: usize = 20;
const DEEP: usize = 3;
const LONG: usize = 1_000;

/// ما يُفتح في شجرة المتغيرات.
#[derive(Clone)]
pub enum Node {
    Locals,
    Globals,
    /// قيمة في `watched`، والتعبير الذي يصل إليها إن وُجد.
    Value(Value, Option<String>),
}

pub struct Child {
    pub name: String,
    pub value: Value,
    /// تعبير يعطي القيمة نفسها.
    pub path: Option<String>,
    put: Put,
}

/// كيف تُكتب قيمة جديدة.
#[derive(Clone, Copy)]
enum Put {
    Place(VarPlace),
    Item(Value, Value),
    Field(Gc<Instance>, Symbol),
    No,
}

fn no_place() -> Span {
    Span::new(FileId(0), 0, 0)
}

/// الأسماء التي يراها الإطار: أسماء الوحدة، ثم المحلية فوقها.
fn visible(rt: &Runtime, frame: usize) -> HashMap<Symbol, VarPlace> {
    let Some(f) = rt.vm.frames.get(frame) else {
        return HashMap::new();
    };
    let globals = rt.globals(f.module);
    globals.into_iter().chain(rt.locals(frame)).collect()
}

/// دالة أو صنف أو وحدة باسمها: تعريف، لا متغير يتابعه المستخدم.
fn defined(rt: &Runtime, name: Symbol, v: &Value) -> bool {
    let name = rt.names.shown(name);
    match v {
        Value::Function(f) => &*f.get().name == name,
        Value::Class(c) => c.info().name == name,
        Value::Native(_) | Value::Module(_) => true,
        _ => false,
    }
}

pub fn children(rt: &mut Runtime, frame: usize, node: &Node) -> Vec<Child> {
    let named = |rt: &Runtime, all: Vec<(Symbol, VarPlace)>| {
        let mut out: Vec<Child> = vec![];
        for (name, place) in all {
            let shown = rt.names.shown(name).to_owned();
            // الداخلي يحجب الخارجي.
            out.retain(|c| c.name != shown);
            out.push(Child {
                path: Some(shown.clone()),
                name: shown,
                value: rt.value_at(place),
                put: Put::Place(place),
            });
        }
        out
    };
    match node {
        Node::Locals => {
            let all = rt.locals(frame);
            named(rt, all)
        }
        Node::Globals => {
            let Some(module) = rt.vm.frames.get(frame).map(|f| f.module) else {
                return vec![];
            };
            let mut all = rt.globals(module);
            all.retain(|(n, p)| !defined(rt, *n, &rt.value_at(*p)));
            named(rt, all)
        }
        Node::Value(v, path) => inside(rt, v, path.as_deref()),
    }
}

fn inside(rt: &mut Runtime, v: &Value, path: Option<&str>) -> Vec<Child> {
    let item = |i: usize, value: Value, put: Put| {
        let name = format!("[{}]", eastern(i));
        Child {
            path: path.map(|p| format!("{p}{name}")),
            name,
            value,
            put,
        }
    };
    match v {
        Value::List(l) => {
            let all = l.data.borrow();
            let all = all.iter().enumerate();
            all.map(|(i, x)| item(i, *x, Put::Item(*v, Value::Int(i as i64))))
                .collect()
        }
        Value::Tuple(t) => {
            let all = t.get();
            let all = all.iter().enumerate();
            all.map(|(i, x)| item(i, *x, Put::No)).collect()
        }
        Value::Set(s) => {
            let all: Vec<_> = s.data.borrow().iter().map(|k| k.value).collect();
            let all = all.into_iter().enumerate();
            all.map(|(i, x)| Child {
                path: None,
                ..item(i, x, Put::No)
            })
            .collect()
        }
        Value::Dict(d) => {
            let all: Vec<_> = d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
            let mut out = vec![];
            for (k, value) in all {
                let name = format!("[{}]", preview(rt, &k));
                // المفتاح البسيط يُكتب كما يظهر، وغيره قد لا يُكتب.
                let simple = matches!(k, Value::Str(_) | Value::Int(_) | Value::Bool(_));
                out.push(Child {
                    path: path.filter(|_| simple).map(|p| format!("{p}{name}")),
                    name,
                    value,
                    put: Put::Item(*v, k),
                });
            }
            out
        }
        Value::Instance(i) => {
            let mut out = vec![];
            if let Some(value) = i.inner() {
                out.push(Child {
                    name: "المحتوى".into(),
                    value,
                    path: path.map(str::to_owned),
                    put: Put::No,
                });
            }
            let fields = i.fields.borrow();
            for name in fields.keys() {
                let shown = rt.names.shown(name).to_owned();
                out.push(Child {
                    path: path.map(|p| format!("{p}.{shown}")),
                    name: shown,
                    value: fields.get(name).copied().unwrap_or(Value::Null),
                    put: Put::Field(*i, name),
                });
            }
            out
        }
        _ => vec![],
    }
}

/// كم قيمة داخلها: (مرقمة، بأسماء).
pub fn size(v: &Value) -> (usize, usize) {
    match v {
        Value::List(l) => (l.data.borrow().len(), 0),
        Value::Tuple(t) => (t.get().len(), 0),
        Value::Set(s) => (s.data.borrow().len(), 0),
        Value::Dict(d) => (d.data.borrow().len(), 0),
        Value::Instance(i) => {
            let inner = usize::from(i.inner().is_some());
            (0, inner + i.fields.borrow().keys().count())
        }
        _ => (0, 0),
    }
}

/// القيمة في سطر واحد، والطويل منها مختصر.
pub fn preview(rt: &mut Runtime, v: &Value) -> String {
    shorten(brief(rt, v, 0))
}

fn shorten(s: String) -> String {
    match s.char_indices().nth(LONG) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s,
    }
}

fn brief(rt: &mut Runtime, v: &Value, depth: usize) -> String {
    let (count, _) = size(v);
    if count == 0
        || !matches!(
            v,
            Value::List(_) | Value::Tuple(_) | Value::Set(_) | Value::Dict(_)
        )
    {
        // قد تعمل هنا دالة «تمثيل» كتبها المستخدم، وقد تفشل.
        return match rt.repr(v, no_place()) {
            Ok(s) => shorten(s),
            Err(r) => format!("<تعذر عرضه: {}>", message(rt, r)),
        };
    }
    let (open, close) = match v {
        Value::Tuple(_) if count == 1 => ("(", "،)"),
        Value::Tuple(_) => ("(", ")"),
        Value::Set(_) => ("مجموعة([", "])"),
        Value::Dict(_) => ("{", "}"),
        _ => ("[", "]"),
    };
    if depth == DEEP {
        return format!("{open}…{close}");
    }
    let mut parts = vec![];
    if let Value::Dict(d) = v {
        let some = d.data.borrow();
        let some: Vec<_> = some
            .iter()
            .take(ITEMS)
            .map(|(k, v)| (k.value, *v))
            .collect();
        for (k, v) in some {
            let k = brief(rt, &k, depth + 1);
            parts.push(format!("{k}: {}", brief(rt, &v, depth + 1)));
        }
    } else {
        let some: Vec<Value> = match v {
            Value::List(l) => l.data.borrow().iter().take(ITEMS).copied().collect(),
            Value::Tuple(t) => t.get().iter().take(ITEMS).copied().collect(),
            Value::Set(s) => s
                .data
                .borrow()
                .iter()
                .take(ITEMS)
                .map(|k| k.value)
                .collect(),
            _ => vec![],
        };
        for v in some {
            parts.push(brief(rt, &v, depth + 1));
        }
    }
    if count > ITEMS {
        parts.push(format!("… العدد {}", eastern(count)));
    }
    format!("{open}{}{close}", parts.join("، "))
}

/// رسالة الخطأ وحدها، بلا مكان.
pub fn message(rt: &mut Runtime, r: Box<Raise>) -> String {
    match rt.finish(r) {
        Stop::Error(d) => d.message,
        Stop::Interrupted => "أُوقف الحساب".into(),
        Stop::Exit(_) => "طلب التعبير إنهاء البرنامج".into(),
    }
}

/// ما كتبه المستخدم بعد تحليله.
#[derive(Clone)]
enum Written {
    Expr,
    /// `الاسم = تعبير`، ومعه نص التعبير.
    Assign(Symbol, String),
}

/// حساب التعبيرات. كل تعبير دالة صغيرة معاملاتها الأسماء التي فيه، فتعمل بقواعد اللغة نفسها.
pub struct Evaluator {
    loader: Loader,
    read: HashMap<String, Result<(Written, Vec<Symbol>), String>>,
    /// الدالة لكل تعبير وأسمائه. شرط نقطة التوقف يُحسب آلاف المرات.
    made: HashMap<(String, Vec<Symbol>), ModuleId>,
}

fn first_error(all: &[Diagnostic]) -> Option<String> {
    let found = all.iter().find(|d| d.is_error());
    found.map(|d| d.message.clone())
}

impl Evaluator {
    pub fn new(loader: Loader) -> Evaluator {
        Evaluator {
            loader,
            read: HashMap::new(),
            made: HashMap::new(),
        }
    }

    fn read(&mut self, rt: &mut Runtime, text: &str) -> Result<(Written, Vec<Symbol>), String> {
        if let Some(known) = self.read.get(text) {
            return known.clone();
        }
        let result = read(rt, text);
        self.read.insert(text.to_owned(), result.clone());
        result
    }

    /// قيمة تعبير كأنه مكتوب في السطر الذي يقف عنده الإطار، أو إسناد لاسم فيه.
    pub fn evaluate(
        &mut self,
        rt: &mut Runtime,
        frame: usize,
        text: &str,
    ) -> Result<Value, String> {
        match self.read(rt, text)? {
            (Written::Expr, names) => {
                let v = self.compute(rt, frame, text, &names)?;
                rt.watched.push(v);
                Ok(v)
            }
            (Written::Assign(name, value), _) => {
                let v = self.evaluate(rt, frame, &value)?;
                let Some(place) = visible(rt, frame).get(&name).copied() else {
                    let name = rt.names.shown(name);
                    return Err(format!("الاسم «{name}» غير موجود هنا"));
                };
                rt.put_at(place, v);
                Ok(v)
            }
        }
    }

    fn compute(
        &mut self,
        rt: &mut Runtime,
        frame: usize,
        text: &str,
        names: &[Symbol],
    ) -> Result<Value, String> {
        let seen = visible(rt, frame);
        let used: Vec<_> = names.iter().filter(|n| seen.contains_key(n)).collect();
        let values: Vec<_> = used.iter().map(|n| rt.value_at(seen[n])).collect();
        let used: Vec<Symbol> = used.into_iter().copied().collect();
        let id = match self.made.get(&(text.to_owned(), used.clone())) {
            Some(id) => *id,
            None => self.make(rt, text, used)?,
        };
        // التعبير قد يلتقط أخطاء، والبرنامج قد يكون داخل «التقط» الآن.
        let handling = rt.handling;
        let result = run(rt, id, &values);
        rt.handling = handling;
        result.map_err(|r| {
            let text = message(rt, r);
            rt.handling = handling;
            text
        })
    }

    fn make(
        &mut self,
        rt: &mut Runtime,
        text: &str,
        used: Vec<Symbol>,
    ) -> Result<ModuleId, String> {
        let params: Vec<_> = used.iter().map(|n| rt.names.shown(*n)).collect();
        // سطر بعد التعبير، فقد ينتهي بتعليق.
        let source = format!(
            "دالة {WRAPPER}({})\n    أرجع ({text}\n)\nانتهى\n",
            params.join("، ")
        );
        let file = rt.sm.add("<المنقّح>", source);
        let mut shared = Shared {
            sm: &mut rt.sm,
            names: &mut rt.names,
        };
        let loaded = self.loader.load(&mut shared, file, None);
        if let Some(why) = first_error(&loaded.diags) {
            return Err(why);
        }
        rt.take_modules(&self.loader.modules);
        self.made.insert((text.to_owned(), used), loaded.id);
        Ok(loaded.id)
    }

    /// يغيّر قيمة ظاهرة في الشجرة، ويرجع الجديدة.
    pub fn change(
        &mut self,
        rt: &mut Runtime,
        frame: usize,
        node: &Node,
        name: &str,
        text: &str,
    ) -> Result<Value, String> {
        let all = children(rt, frame, node);
        let Some(child) = all.into_iter().find(|c| c.name == name) else {
            return Err(format!("لم أجد «{name}»"));
        };
        if let Put::No = child.put {
            return Err("هذه القيمة لا تتغير".into());
        }
        let v = self.evaluate(rt, frame, text)?;
        match child.put {
            Put::Place(p) => rt.put_at(p, v),
            Put::Field(i, name) => i.put(name, v),
            Put::Item(of, key) => rt
                .set_index(&of, key, v, no_place(), no_place())
                .map_err(|r| message(rt, r))?,
            Put::No => {}
        }
        Ok(v)
    }
}

fn run(rt: &mut Runtime, id: ModuleId, values: &[Value]) -> Eval<Value> {
    rt.run_module(id)?;
    match rt.top_level(id, WRAPPER) {
        Some(f) => rt.call_with(&f, None, Args::inner(no_place(), values)),
        None => Ok(Value::Null),
    }
}

fn read(rt: &mut Runtime, text: &str) -> Result<(Written, Vec<Symbol>), String> {
    let file = rt.sm.add("<المنقّح>", text);
    let (tokens, mut diags) = tokenize(text, file, &mut rt.names);
    let mut names = vec![];
    for t in &tokens {
        if let TokenKind::Ident(s) = t.kind {
            if !names.contains(&s) {
                names.push(s);
            }
        }
    }
    let (program, more) = dad_parser::parse(tokens, text, &mut rt.names);
    diags.extend(more);
    if let Some(why) = first_error(&diags) {
        return Err(why);
    }
    if let [one] = program.stmts.as_slice() {
        match &one.kind {
            StmtKind::Expr(_) => return Ok((Written::Expr, names)),
            StmtKind::Assign {
                target,
                op: None,
                value,
            } => {
                if let ExprKind::Name(n) = &target.kind {
                    let value = rt.sm.text(value.span).to_owned();
                    return Ok((Written::Assign(n.sym, value), names));
                }
            }
            _ => {}
        }
    }
    Err("اكتب هنا تعبيراً، مثل: س + ١، أو إسناداً لاسم، مثل: س = ٥".into())
}
