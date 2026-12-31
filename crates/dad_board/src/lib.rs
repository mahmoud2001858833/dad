//! برنامج ضاد إلى برنامج أردوينو للوحة ESP32: ما يفعله الأمر `dad board`.
//!
//! الناتج C++ تقرؤه العين: متغير بمتغير وحلقة بحلقة، وسطر ضاد فوق ما يقابله. وما يحتاجه وقت التشغيل
//! في [`RUNTIME`]. ومبدأ الترجمة أن الناتج هو ناتج `dad run` نفسه، أو توقفٌ يذكر السطر والسبب. فما
//! لا نستطيع أن نضمن له ذلك خطأ قبل الترجمة، لا فرق يُكتشف على اللوحة.

mod expr;
mod natives;
mod stmt;
mod ty;

use dad_ast::{Block, Expr, FuncDecl, ModuleId, Param, Program, Stmt, StmtKind};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{Interner, SourceMap, Span, Symbol};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ty::Ty;

/// `dad_board.h`: يوضع بجانب البرنامج.
pub const RUNTIME: &str = include_str!("dad_board.h");

/// ما يحتاجه المترجم من بقية ضاد. والبرنامج بعد المحلل الدلالي، بلا أخطاء.
pub struct Context<'a> {
    pub sm: &'a SourceMap,
    pub names: &'a Interner,
    /// هل الوحدة من مكتبة ضاد؟ فقد يكون في المجلد ملف باسمها.
    pub standard: &'a dyn Fn(ModuleId) -> bool,
}

/// محتوى ملف `.ino`.
pub fn translate(program: &Program, cx: &Context<'_>) -> Result<String, Vec<Diagnostic>> {
    let mut t = Translator::new(cx);
    t.program(program);
    if t.diags.is_empty() {
        Ok(t.finish())
    } else {
        t.diags.sort_by_key(|d| d.primary_span().map(|s| s.start));
        Err(t.diags)
    }
}

/// الاسم بحروف لاتينية، لأن أدوات أردوينو القديمة لا تقبل غيرها في الأسماء.
pub fn latin(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        out.push_str(match c {
            'ا' | 'أ' | 'إ' | 'آ' | 'ى' => "a",
            'ب' => "b",
            'ت' | 'ة' | 'ط' => "t",
            'ث' => "th",
            'ج' => "j",
            'ح' | 'ه' => "h",
            'خ' => "kh",
            'د' | 'ض' => "d",
            'ذ' | 'ظ' => "dh",
            'ر' => "r",
            'ز' => "z",
            'س' | 'ص' => "s",
            'ش' => "sh",
            'غ' => "gh",
            'ف' => "f",
            'ق' => "q",
            'ك' => "k",
            'ل' => "l",
            'م' => "m",
            'ن' => "n",
            'و' => "w",
            'ي' => "y",
            '٠'..='٩' => {
                out.extend(char::from_digit(c as u32 - '٠' as u32, 10));
                continue;
            }
            '_' | ' ' | '-' => "_",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => "",
        });
    }
    let out = out.trim_matches('_');
    match out.chars().next() {
        None => "dad".into(),
        Some(c) if c.is_ascii_digit() => format!("n{out}"),
        Some(_) => out.into(),
    }
}

/// سُجّل الخطأ، فنترك هذه الجملة إلى التي بعدها.
struct Failed;
type Made<T> = Result<T, Failed>;
/// كيف يُكتب شرط بين طرفين.
type Test = Box<dyn Fn(&str, &str) -> String>;

/// تعبير تُرجم.
#[derive(Clone, Debug)]
struct Ex {
    code: String,
    ty: Ty,
    /// لا يفعل شيئاً ولا يتأثر بشيء يُحسب معه، فلا يهم ترتيبه.
    pure: bool,
    /// يصلح طرفاً في عملية بلا أقواس.
    atom: bool,
}

impl Ex {
    fn atom(code: impl Into<String>, ty: Ty, pure: bool) -> Ex {
        Ex {
            code: code.into(),
            ty,
            pure,
            atom: true,
        }
    }

    fn operand(&self) -> String {
        if self.atom {
            self.code.clone()
        } else {
            format!("({})", self.code)
        }
    }
}

#[derive(Clone, Debug)]
struct Var {
    code: String,
    ty: Ty,
    /// عدد صحيح نعرفه من الآن.
    known: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Library {
    Board,
    Maths,
}

/// ما يدل عليه اسم.
#[derive(Clone, Debug)]
enum Bind {
    Var(Var),
    Library(Library),
    /// ما استُورد باسمه من وحدة.
    Item(Library, String),
}

enum State {
    Waiting,
    /// نترجمها الآن، فالوصول إليها ثانية استدعاء ذاتي.
    Busy,
    Done,
    Broken,
}

struct Function {
    decl: Rc<FuncDecl>,
    code: String,
    params: Vec<(Param, Ty)>,
    gives: Ty,
    state: State,
}

/// ما يخص الدالة التي نترجمها، أو المستوى الأعلى.
#[derive(Default)]
struct Frame {
    scopes: Vec<HashMap<Symbol, Bind>>,
    out: String,
    indent: usize,
    /// داخل دالة: ما ترجعه.
    gives: Option<Ty>,
    /// آخر سطر كُتب تعليقاً.
    line: usize,
}

struct Translator<'a> {
    cx: &'a Context<'a>,
    diags: Vec<Diagnostic>,
    globals: HashMap<Symbol, Bind>,
    /// أسماء في المستوى الأعلى لم نصل إلى سطرها.
    later: HashMap<Symbol, Span>,
    functions: HashMap<Symbol, Function>,
    /// تعريفات C++ في أعلى الملف.
    statics: String,
    /// الدوال، وكل دالة بعد ما تستدعيه.
    bodies: String,
    frame: Frame,
    /// لأسماء C++ التي لا تتكرر.
    count: usize,
    pins: HashMap<i64, (Span, bool)>,
    /// اسم المتغير الذي ستُحفظ فيه القطعة، ثم اسم C++ الذي أخذته.
    naming: Option<String>,
    device: String,
}

impl<'a> Translator<'a> {
    fn new(cx: &'a Context<'a>) -> Self {
        Translator {
            cx,
            diags: vec![],
            globals: HashMap::new(),
            later: HashMap::new(),
            functions: HashMap::new(),
            statics: String::new(),
            bodies: String::new(),
            frame: Frame {
                indent: 1,
                ..Frame::default()
            },
            count: 0,
            pins: HashMap::new(),
            naming: None,
            device: String::new(),
        }
    }

    fn fail<T>(&mut self, d: Diagnostic) -> Made<T> {
        // دالة تُترجم مرة واحدة، لكن سطرها قد يُسأل عنه مرتين.
        if !self.diags.contains(&d) {
            self.diags.push(d);
        }
        Err(Failed)
    }

    fn wrong_type<T>(&mut self, span: Span, title: String, at: String, help: &str) -> Made<T> {
        self.fail(
            Diagnostic::error(ErrorCode::BOARD_TYPE, title)
                .label(span, at)
                .help(help),
        )
    }

    fn plain(&self, s: Symbol) -> &'a str {
        self.cx.names.resolve(s)
    }

    fn shown(&self, s: Symbol) -> &'a str {
        self.cx.names.shown(s)
    }

    fn line_of(&self, span: Span) -> usize {
        self.cx.sm.line_col(span.file, span.start as usize).line
    }

    /// اسم C++ جديد لاسم من ضاد.
    fn fresh(&mut self, name: &str) -> String {
        self.count += 1;
        format!("{}_{}", latin(name), self.count)
    }

    fn write(&mut self, line: &str) {
        for _ in 0..self.frame.indent {
            self.frame.out.push_str("  ");
        }
        self.frame.out.push_str(line);
        self.frame.out.push('\n');
    }

    /// سطر ضاد تعليقاً فوق ما يقابله.
    fn comment(&mut self, span: Span) {
        let line = self.line_of(span);
        if line == self.frame.line {
            return;
        }
        self.frame.line = line;
        let text = self.cx.sm.file(span.file).line_text(line).trim();
        // شرطة مائلة في آخر التعليق تضم إليه السطر الذي بعده.
        let text = text.trim_end_matches('\\');
        self.write(&format!("// {line}: {text}"));
    }

    fn find(&self, name: Symbol) -> Option<&Bind> {
        let scopes = self.frame.scopes.iter().rev();
        scopes
            .filter_map(|s| s.get(&name))
            .next()
            .or_else(|| self.globals.get(&name))
    }

    fn bind(&mut self, name: Symbol, bind: Bind) {
        match self.frame.scopes.last_mut() {
            Some(scope) => scope.insert(name, bind),
            None => self.globals.insert(name, bind),
        };
    }

    /// في المستوى الأعلى، خارج كل كتلة ودالة: هنا فقط تُعرَّف القطع.
    fn at_top(&self) -> bool {
        self.frame.scopes.is_empty()
    }

    fn program(&mut self, program: &Program) {
        // الاستيراد قد يُكتب تحت دالة تستعمله، ولا أثر لمكانه هنا.
        for s in &program.stmts {
            if let StmtKind::Import(i) = &s.kind {
                let _ = self.import(i, s.span);
            }
        }
        for s in &program.stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) => self.declare(f),
                StmtKind::VarDecl { name, .. } => {
                    self.later.insert(name.sym, name.span);
                }
                StmtKind::VarUnpack { pattern, .. } => {
                    let names = pattern.names.iter().map(|n| (n.sym, n.span));
                    self.later.extend(names);
                }
                _ => {}
            }
        }
        for s in &program.stmts {
            let _ = self.stmt(s);
        }
        // دالة لا يستدعيها أحد تُترجم أيضاً، ليظهر ما فيها من أخطاء.
        for s in &program.stmts {
            if let StmtKind::FuncDecl(f) = &s.kind {
                if let Some(name) = &f.name {
                    let _ = self.function(name.sym, name.span);
                }
            }
        }
    }

    fn finish(self) -> String {
        let mut out = String::from(
            "// برنامج مترجم من ضاد بالأمر dad board. عدّل ملف ضاد ثم ترجمه من جديد، ولا تعدّل هذا.\n\
             // افتح المجلد في Arduino IDE، واختر اللوحة ESP32 Dev Module، ثم ارفعه.\n\
             #include \"dad_board.h\"\n",
        );
        for part in [&self.statics, &self.bodies] {
            if !part.is_empty() {
                out.push('\n');
                out.push_str(part);
            }
        }
        out.push_str("\nvoid setup() {\n  dad::begin();\n");
        out.push_str(&self.frame.out);
        out.push_str("}\n\n// انتهى البرنامج، فلا يبقى شيء يتكرر.\nvoid loop() { delay(1000); }\n");
        out
    }
}

/// هل تنتهي كل طرق الكتلة بـ «أرجع» أو «ارفع» أو حلقة لا تنتهي؟
fn always_leaves(b: &Block) -> bool {
    fn breaks(b: &Block) -> bool {
        b.stmts.iter().any(|s: &Stmt| match &s.kind {
            StmtKind::Break => true,
            StmtKind::If {
                branches,
                else_block,
            } => branches.iter().any(|(_, b)| breaks(b)) || else_block.iter().any(breaks),
            StmtKind::Match { cases, .. } => cases.iter().any(|c| breaks(&c.body)),
            _ => false,
        })
    }
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(_) | StmtKind::Raise { .. } => true,
        StmtKind::If {
            branches,
            else_block: Some(last),
        } => branches.iter().all(|(_, b)| always_leaves(b)) && always_leaves(last),
        StmtKind::Match { cases, .. } => {
            cases.iter().all(|c| always_leaves(&c.body))
                && cases
                    .iter()
                    .any(|c| c.guard.is_none() && c.pattern.always())
        }
        StmtKind::While { cond, body } => {
            matches!(cond.kind, dad_ast::ExprKind::Bool(true)) && !breaks(body)
        }
        _ => false,
    })
}

/// العدد الصحيح المكتوب هنا، ولو كان سالباً.
fn literal(e: &Expr) -> Option<i64> {
    match &e.kind {
        dad_ast::ExprKind::Int(dad_ast::IntLit::Small(n)) => Some(*n),
        dad_ast::ExprKind::Unary {
            op: dad_ast::UnOp::Neg,
            expr,
        } => literal(expr)?.checked_neg(),
        _ => None,
    }
}

/// أسماء بعضها مكرر. تُستعمل للمعاملات.
fn repeated<T: std::hash::Hash + Eq + Copy>(all: &[T]) -> bool {
    let mut seen = HashSet::new();
    !all.iter().all(|x| seen.insert(*x))
}

#[cfg(test)]
mod tests {
    use super::latin;

    #[test]
    fn names_become_latin() {
        assert_eq!(latin("محرك_س"), "mhrk_s");
        assert_eq!(latin("ضوء٢"), "dw2");
        assert_eq!(latin("٣د"), "n3d");
        assert_eq!(latin("ءء"), "dad");
        assert_eq!(latin("LED_1"), "LED_1");
    }
}
