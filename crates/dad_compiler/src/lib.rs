//! المترجم: من الشجرة المحلولة أسماؤها إلى [`CodeObject`].
//!
//! المفسّر الشجري هو المرجع: ترتيب الحساب، ومكان كل خطأ، ومتى يقع، كلها كما هي هناك.
//!
//! المتغيرات المحلية خانات في إطار الدالة. وما تلتقطه دالة داخلية يبقى في خانته حتى تنتهي كتلته،
//! ثم تنقله `CloseUpvalue` إلى حيث تراه الدالة وحدها.

mod assemble;
mod expr;
mod func;
mod matching;
mod stmt;
mod uses;

use assemble::Draft;
use dad_ast::Program;
use dad_bytecode::{
    ArgSite, CallSite, ClassInfo, CodeObject, Constant, FuncInfo, ImportSite, ImportedName, Pause,
    UpvalueDesc,
};
use dad_span::{Interner, Span, Symbol};
use func::{Control, Scope};
use std::collections::HashMap;

/// لمن نترجم؟
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// تطبع ناتج كل جملة تعبير، كما تفعل الطرفية التفاعلية.
    Interactive,
    /// قبل كل جملة `Pause`، ليقف عندها المنقّح.
    Debug,
}

/// يترجم وحدة حُللت بلا أخطاء. `max_depth` أقصى تداخل لتعبير واحد.
pub fn compile(
    program: &Program,
    name: &str,
    at: Span,
    names: &Interner,
    max_depth: usize,
    mode: Mode,
) -> CodeObject {
    let info = FuncInfo {
        head: at,
        ..FuncInfo::default()
    };
    let mut c = Compiler {
        names,
        max_depth,
        mode,
        funcs: vec![Func::new(name.to_owned(), info)],
    };
    c.module(program);
    c.finish()
}

struct Compiler<'a> {
    names: &'a Interner,
    max_depth: usize,
    mode: Mode,
    /// الدوال التي نترجمها الآن، الخارجية أولاً.
    funcs: Vec<Func>,
}

/// دالة قيد الترجمة.
struct Func {
    name: String,
    info: FuncInfo,
    draft: Draft,
    constants: Vec<Constant>,
    known: HashMap<ConstKey, u32>,
    symbols: Vec<Symbol>,
    scopes: Vec<Scope>,
    next_local: u32,
    local_names: Vec<Option<Symbol>>,
    /// الأسماء المحلية التي يراها السطر الحالي وكُتبت قبله، للمنقّح.
    seen: Vec<(Symbol, u32)>,
    pauses: Vec<Pause>,
    /// كل خانة التُقطت، بترتيب التقاطها.
    captures: Vec<u32>,
    upvalues: Vec<UpvalueDesc>,
    controls: Vec<Control>,
    /// القيم المؤقتة تحت الجملة الحالية: مكررات الحلقات وما تحفظه «التقط» و«أخيراً».
    level: u32,
    /// تعليمات كل خروج فيه تنظيف: من أين إلى أين.
    exits: Vec<(usize, usize)>,
    /// تداخل التعبير الحالي.
    depth: usize,
    /// الخانة التي تحفظ كائن «الأصل».
    this: Option<u32>,
    /// نهايات السلاسل الآمنة التي نترجمها الآن، الداخلية أخيراً.
    safe: Vec<assemble::Label>,
    functions: Vec<CodeObject>,
    sites: Vec<CallSite>,
    classes: Vec<ClassInfo>,
    imports: Vec<ImportSite>,
    import_names: Vec<ImportedName>,
}

#[derive(PartialEq, Eq, Hash)]
enum ConstKey {
    Int(i64),
    Float(u64),
    Big(String),
    Str(String),
}

impl Func {
    fn new(name: String, info: FuncInfo) -> Self {
        Func {
            name,
            info,
            draft: Draft::default(),
            constants: vec![],
            known: HashMap::new(),
            symbols: vec![],
            scopes: vec![],
            next_local: 0,
            local_names: vec![],
            seen: vec![],
            pauses: vec![],
            captures: vec![],
            upvalues: vec![],
            controls: vec![],
            level: 0,
            exits: vec![],
            depth: 0,
            this: None,
            safe: vec![],
            functions: vec![],
            sites: vec![],
            classes: vec![],
            imports: vec![],
            import_names: vec![],
        }
    }

    fn constant(&mut self, c: Constant) -> u32 {
        let key = match &c {
            Constant::Int(n) => ConstKey::Int(*n),
            Constant::Float(f) => ConstKey::Float(f.to_bits()),
            Constant::Big(s) => ConstKey::Big(s.clone()),
            Constant::Str(s) => ConstKey::Str(s.clone()),
        };
        *self.known.entry(key).or_insert_with(|| {
            self.constants.push(c);
            self.constants.len() as u32 - 1
        })
    }

    fn symbol(&mut self, s: Symbol) -> u32 {
        let i = self.symbols.iter().position(|x| *x == s);
        i.unwrap_or_else(|| {
            self.symbols.push(s);
            self.symbols.len() - 1
        }) as u32
    }

    fn site(&mut self, span: Span, callee: Span, args: Vec<ArgSite>) -> u32 {
        self.sites.push(CallSite { span, callee, args });
        self.sites.len() as u32 - 1
    }

    fn build(self) -> CodeObject {
        let made = self.draft.assemble();
        let mut code = CodeObject {
            name: self.name,
            code: made.code,
            constants: self.constants,
            names: self.symbols,
            info: self.info,
            num_locals: self.local_names.len() as u32,
            local_names: self.local_names,
            upvalues: self.upvalues,
            lines: made.lines,
            exceptions: made.exceptions,
            max_stack: u32::MAX,
            body_start: made.body_start,
            functions: self.functions,
            sites: self.sites,
            classes: self.classes,
            imports: self.imports,
            import_names: self.import_names,
            pauses: self.pauses,
        };
        code.max_stack = depth(&code);
        code
    }
}

/// أقصى عمق للمكدس، والمدقق يحسبه أثناء فحصه. فشله هنا خلل في المترجم لا في البرنامج.
fn depth(code: &CodeObject) -> u32 {
    // الدوال الداخلية فُحصت عند بنائها، فلا نكرر فحصها مع كل دالة تحيط بها.
    let shallow = dad_bytecode::max_depth(code);
    match shallow {
        Ok(n) => n,
        Err(why) => {
            debug_assert!(false, "{why}");
            code.code.len() as u32
        }
    }
}
