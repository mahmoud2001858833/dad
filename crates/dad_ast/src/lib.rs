//! شجرة البرنامج: العقد بين المحلل النحوي وكل ما يأتي بعده.
//!
//! الشجرة تعرف الصياغة كلها، حتى ما لا ينفذه المفسّر بعد (كالدوال والأصناف)،
//! ليقول المفسّر «غير مدعوم بعد» بدل أن يقول المحلل «رمز غير متوقع».

mod print;

pub use dad_lexer::IntLit;
pub use print::print_program;

use dad_span::{Span, Symbol};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
}

/// أين توجد قيمة الاسم وقت التشغيل. يحسبها المحلل الدلالي قبل التنفيذ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Res {
    #[default]
    Unresolved,
    /// `depth` عدد النطاقات صعوداً، و`slot` مكانه فيها. النطاق الفارغ لا يُنشأ فلا يُعدّ.
    Local { depth: u32, slot: u32 },
    /// في مستوى الوحدة الأعلى.
    Global(u32),
    /// اسم مدمج، برقمه في قائمة الأسماء المدمجة.
    Builtin(u32),
    /// `__رئيسي__`
    IsMain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ident {
    pub sym: Symbol,
    pub span: Span,
    pub res: Res,
}

impl Ident {
    pub fn new(sym: Symbol, span: Span) -> Self {
        Ident {
            sym,
            span,
            res: Res::Unresolved,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    /// عدد الأسماء المعرّفة في نطاق الكتلة، ومنها معاملات الدالة أو متغيرات الحلقة. يحسبه المحلل الدلالي.
    pub slots: u32,
}

impl Block {
    pub fn new(stmts: Vec<Stmt>) -> Self {
        Block { stmts, slots: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    VarDecl {
        name: Ident,
        ty: Option<TypeExpr>,
        value: Expr,
        is_const: bool,
    },
    /// متغير (أ، ب) = قيمة فيها عنصران
    VarUnpack {
        pattern: Pattern,
        value: Expr,
        is_const: bool,
    },
    /// أ، ب = ب، أ
    AssignMany {
        targets: Vec<Expr>,
        value: Expr,
    },
    /// `op` موجود في الإسناد المركب مثل += فقط.
    Assign {
        target: Expr,
        op: Option<BinOp>,
        value: Expr,
    },
    Expr(Expr),
    If {
        branches: Vec<(Expr, Block)>,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    For {
        pattern: Pattern,
        iter: Expr,
        body: Block,
    },
    Break,
    Continue,
    Pass,
    Return(Option<Expr>),
    FuncDecl(Rc<FuncDecl>),
    ClassDecl(ClassDecl),
    Try {
        body: Block,
        handlers: Vec<CatchClause>,
        finally: Option<Block>,
    },
    /// مع المورد [باسم الاسم]
    With {
        context: Expr,
        name: Option<Ident>,
        body: Block,
    },
    Raise {
        value: Option<Expr>,
        /// ارفع ... بسبب خ
        cause: Option<Expr>,
    },
    Import(ImportStmt),
    Nonlocal(Vec<Ident>),
    Global(Vec<Ident>),
    Assert {
        cond: Expr,
        message: Option<Expr>,
    },
    Del(Vec<Expr>),
    /// جملة فيها خطأ نحوي سُجّل له تشخيص.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncDecl {
    /// None للدالة المجهولة، وجسمها عندئذ جملة «أرجع» واحدة.
    pub name: Option<Ident>,
    /// `@خاصية` وأخواتها.
    pub decorators: Vec<Ident>,
    /// تعليقات ## التي تسبق الدالة.
    pub doc: Option<String>,
    /// من بداية التعريف إلى نهاية رأسه.
    pub head: Span,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassDecl {
    pub name: Ident,
    pub parent: Option<Expr>,
    pub doc: Option<String>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CatchClause {
    /// نوع الخطأ، أو صف من الأنواع.
    pub error: Expr,
    pub name: Option<Ident>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImportStmt {
    /// استورد أ.ب باسم ج
    Module {
        path: Vec<Ident>,
        alias: Option<Ident>,
        /// رقم الوحدة المقابلة لكل جزء من المسار. يملؤه محمّل الوحدات.
        targets: Vec<ModuleId>,
    },
    /// من .أ استورد ب، ج باسم د. `level` عدد النقاط قبل المسار.
    Names {
        level: usize,
        path: Vec<Ident>,
        names: Vec<ImportName>,
        /// رقم الوحدة لكل جزء من المسار. آخرها الوحدة التي نأخذ منها.
        targets: Vec<ModuleId>,
    },
}

/// رقم وحدة محمّلة.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModuleId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImportName {
    pub name: Ident,
    pub alias: Option<Ident>,
    /// الاسم وحدة فرعية داخل حزمة، لا اسم معرّف فيها.
    pub module: Option<ModuleId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Normal,
    /// *الباقي
    Star,
    /// **الخيارات
    DoubleStar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: Ident,
    pub ty: Option<TypeExpr>,
    pub default: Option<Expr>,
    pub kind: ParamKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub kind: ArgKind,
    pub value: Expr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    Positional,
    Named(Ident),
    Star,
    DoubleStar,
}

/// أسماء متغيرات حلقة «لكل»: اسم واحد أو أكثر.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub names: Vec<Ident>,
    pub span: Span,
}

/// تلميح نوع. لا يؤثر على التنفيذ.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeExpr {
    /// None يعني النوع «عدم».
    pub name: Option<Ident>,
    pub args: Vec<TypeExpr>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Int(IntLit),
    Float(f64),
    Str(Vec<StrPart>),
    Bool(bool),
    Null,
    Name(Ident),
    Super,
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Logical {
        op: LogicOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// أ < ب < ج: كل طرف يُقيَّم مرة واحدة.
    Compare {
        first: Box<Expr>,
        rest: Vec<(CmpOp, Expr)>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
    },
    Attr {
        obj: Box<Expr>,
        name: Ident,
    },
    Index {
        obj: Box<Expr>,
        index: Box<Expr>,
    },
    Slice {
        obj: Box<Expr>,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
        step: Option<Box<Expr>>,
    },
    List(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    Tuple(Vec<Expr>),
    Comp {
        kind: CompKind,
        element: Box<Expr>,
        value: Option<Box<Expr>>,
        clauses: Vec<CompClause>,
    },
    Lambda(Rc<FuncDecl>),
    IfExpr {
        cond: Box<Expr>,
        then: Box<Expr>,
        else_: Box<Expr>,
    },
    /// تعبير فيه خطأ نحوي سُجّل له تشخيص.
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Text(String),
    Expr(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompKind {
    List,
    Dict,
    Generator,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CompClause {
    For { pattern: Pattern, iter: Expr },
    If(Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Rem,
    Pow,
    /// | اتحاد مجموعتين
    Union,
    /// & تقاطع مجموعتين
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Pos,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicOp {
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Lt,
    Gt,
    LtEq,
    GtEq,
    In,
    NotIn,
    Is,
    IsNot,
}

impl BinOp {
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::FloorDiv => "//",
            BinOp::Rem => "%",
            BinOp::Pow => "**",
            BinOp::Union => "|",
            BinOp::Intersect => "&",
        }
    }
}

impl UnOp {
    pub fn text(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Pos => "+",
            UnOp::Not => "ليس",
        }
    }
}

impl LogicOp {
    pub fn text(self) -> &'static str {
        match self {
            LogicOp::And => "و",
            LogicOp::Or => "أو",
        }
    }
}

impl CmpOp {
    pub fn text(self) -> &'static str {
        match self {
            CmpOp::Eq => "==",
            CmpOp::NotEq => "!=",
            CmpOp::Lt => "<",
            CmpOp::Gt => ">",
            CmpOp::LtEq => "<=",
            CmpOp::GtEq => ">=",
            CmpOp::In => "في",
            CmpOp::NotIn => "ليس في",
            CmpOp::Is => "هو",
            CmpOp::IsNot => "هو ليس",
        }
    }
}
