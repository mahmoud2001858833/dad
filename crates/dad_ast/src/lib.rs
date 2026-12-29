//! شجرة البرنامج: العقد بين المحلل النحوي وكل ما يأتي بعده.
//!
//! الشجرة تعرف الصياغة كلها، حتى ما لا ينفذه المفسّر بعد (كالدوال والأصناف)،
//! ليقول المفسّر «غير مدعوم بعد» بدل أن يقول المحلل «رمز غير متوقع».

mod print;
pub mod walk;

pub use dad_lexer::IntLit;
pub use print::print_program;

use dad_span::{Span, Symbol};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
    /// أول ميزة خارج «نواة اللغة»: مكانها واسمها. المفسّر الشجري لا ينفذ ما بعد النواة.
    pub beyond_core: Option<(Span, &'static str)>,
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
        /// لكل غير_متزامن
        is_async: bool,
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
        /// مع غير_متزامن
        is_async: bool,
    },
    /// طابق القيمة، ثم حالاتها بالترتيب.
    Match {
        subject: Expr,
        cases: Vec<Case>,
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
    /// ما كُتب بعد @ فوق الدالة، من الأعلى إلى الأسفل.
    pub decorators: Vec<Expr>,
    pub is_async: bool,
    /// فيها «أنتج»، فاستدعاؤها يرجع مولداً. يحسبه المحلل الدلالي.
    pub generator: bool,
    /// مكتوبة داخل صنف، ولو في دالة داخل دالته. يحسبه المحلل الدلالي.
    pub in_class: bool,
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
    pub decorators: Vec<Expr>,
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

/// حالة نمط [إذا شرط]، ثم جملها.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub pattern: CasePattern,
    pub guard: Option<Expr>,
    /// خاناتها الأولى للأسماء التي يلتقطها النمط.
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CasePattern {
    pub kind: CaseKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CaseKind {
    /// `_` يطابق أي شيء ولا يحفظه.
    Any,
    /// اسم جديد يأخذ القيمة.
    Capture(Ident),
    /// عدد أو نص أو صح أو خطأ أو عدم، أو قيمة بعد نقطة مثل الألوان.أحمر.
    Value(Expr),
    /// `[أ، *الباقي، ب]`. مكان النجمة إن وُجدت، ونمطها Any أو Capture.
    List {
        items: Vec<CasePattern>,
        star: Option<usize>,
    },
    /// `{"نوع": ن، **الباقي}`
    Dict {
        pairs: Vec<(Expr, CasePattern)>,
        rest: Option<Ident>,
    },
    /// `نقطة(٠، ص = ع)`
    Class {
        class: Expr,
        positional: Vec<CasePattern>,
        named: Vec<(Ident, CasePattern)>,
    },
    Or(Vec<CasePattern>),
}

impl CasePattern {
    /// الأسماء التي يلتقطها، بترتيب ظهورها. البدائل تلتقط الأسماء نفسها فنكتفي بأولها.
    pub fn captures(&self) -> Vec<Ident> {
        let mut out = vec![];
        self.visit(&mut |p| match &p.kind {
            CaseKind::Capture(n) => out.push(*n),
            CaseKind::Dict { rest: Some(n), .. } => out.push(*n),
            _ => {}
        });
        out
    }

    /// كل نمط فيه، ومنه هو. البدائل يُكتفى بأولها.
    pub fn visit(&self, f: &mut dyn FnMut(&CasePattern)) {
        f(self);
        match &self.kind {
            CaseKind::Any | CaseKind::Capture(_) | CaseKind::Value(_) => {}
            CaseKind::List { items, .. } => items.iter().for_each(|p| p.visit(f)),
            CaseKind::Dict { pairs, .. } => pairs.iter().for_each(|(_, p)| p.visit(f)),
            CaseKind::Class {
                positional, named, ..
            } => {
                positional.iter().for_each(|p| p.visit(f));
                named.iter().for_each(|(_, p)| p.visit(f));
            }
            CaseKind::Or(all) => all.iter().take(1).for_each(|p| p.visit(f)),
        }
    }

    /// يكتب أماكن الأسماء في كل البدائل.
    pub fn each_name(&mut self, f: &mut dyn FnMut(&mut Ident)) {
        match &mut self.kind {
            CaseKind::Any | CaseKind::Value(_) => {}
            CaseKind::Capture(n) => f(n),
            CaseKind::List { items, .. } => items.iter_mut().for_each(|p| p.each_name(f)),
            CaseKind::Dict { pairs, rest } => {
                pairs.iter_mut().for_each(|(_, p)| p.each_name(f));
                rest.iter_mut().for_each(f);
            }
            CaseKind::Class {
                positional, named, ..
            } => {
                positional.iter_mut().for_each(|p| p.each_name(f));
                named.iter_mut().for_each(|(_, p)| p.each_name(f));
            }
            CaseKind::Or(all) => all.iter_mut().for_each(|p| p.each_name(f)),
        }
    }

    /// كل تعبير فيه: القيم والمفاتيح والأصناف.
    pub fn exprs(&self) -> Vec<&Expr> {
        let mut out: Vec<&Expr> = vec![];
        let mut work = vec![self];
        while let Some(p) = work.pop() {
            match &p.kind {
                CaseKind::Any | CaseKind::Capture(_) => {}
                CaseKind::Value(e) => out.push(e),
                CaseKind::List { items, .. } | CaseKind::Or(items) => work.extend(items),
                CaseKind::Dict { pairs, .. } => {
                    for (k, p) in pairs {
                        out.push(k);
                        work.push(p);
                    }
                }
                CaseKind::Class {
                    class,
                    positional,
                    named,
                } => {
                    out.push(class);
                    work.extend(positional);
                    work.extend(named.iter().map(|(_, p)| p));
                }
            }
        }
        out
    }

    pub fn exprs_mut(&mut self, f: &mut dyn FnMut(&mut Expr)) {
        match &mut self.kind {
            CaseKind::Any | CaseKind::Capture(_) => {}
            CaseKind::Value(e) => f(e),
            CaseKind::List { items, .. } | CaseKind::Or(items) => {
                items.iter_mut().for_each(|p| p.exprs_mut(f));
            }
            CaseKind::Dict { pairs, .. } => {
                for (k, p) in pairs {
                    f(k);
                    p.exprs_mut(f);
                }
            }
            CaseKind::Class {
                class,
                positional,
                named,
            } => {
                f(class);
                positional.iter_mut().for_each(|p| p.exprs_mut(f));
                named.iter_mut().for_each(|(_, p)| p.exprs_mut(f));
            }
        }
    }

    /// يطابق كل شيء، فلا يصل التنفيذ إلى ما بعده.
    pub fn always(&self) -> bool {
        match &self.kind {
            CaseKind::Any | CaseKind::Capture(_) => true,
            CaseKind::Or(all) => all.iter().any(CasePattern::always),
            _ => false,
        }
    }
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

/// نوع مدمج يُكتب باسمه في التلميح.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basic {
    Any,
    Int,
    Float,
    /// صحيح أو عشري.
    Number,
    Str,
    Bytes,
    Bool,
    Range,
    List,
    Set,
    Iter,
    Dict,
    Tuple,
    /// اختياري[ن]
    Optional,
}

impl Basic {
    /// `plain` الاسم بشكله المطبَّع.
    pub fn named(plain: &str) -> Option<Basic> {
        Some(match plain {
            "اي" => Basic::Any,
            "صحيح" => Basic::Int,
            "عشري" => Basic::Float,
            "عدد" => Basic::Number,
            "نص" => Basic::Str,
            "بايتات" => Basic::Bytes,
            "منطقي" => Basic::Bool,
            "مدي" => Basic::Range,
            "قائمة" => Basic::List,
            "مجموعة" => Basic::Set,
            "مكرر" => Basic::Iter,
            "قاموس" => Basic::Dict,
            "صف" => Basic::Tuple,
            "اختياري" => Basic::Optional,
            _ => return None,
        })
    }
}

/// نوع مكتوب. القيمة التي تُعطى للدالة أو ترجع منها تُقارن به وقت التشغيل.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeExpr {
    /// None يعني النوع «عدم»، أو الاتحاد إن كان `union`.
    pub name: Option<Ident>,
    /// الاسم نوع مدمج لم يحجبه اسم آخر. يحسبه المحلل الدلالي.
    pub basic: Option<Basic>,
    /// أ | ب: كل طرف في `args`.
    pub union: bool,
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
    /// أنتج قيمة، أو: أنتج من مولد
    Yield {
        value: Option<Box<Expr>>,
        from: bool,
    },
    /// انتظر عملية
    Await(Box<Expr>),
    /// أ ؟؟ ب: قيمة أ إن لم تكن عدماً، وإلا ب.
    Coalesce {
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// أ؟.س: خاصية من قيمة قد تكون عدماً. لا تأتي إلا داخل `Safe`.
    SafeAttr {
        obj: Box<Expr>,
        name: Ident,
    },
    /// السلسلة التي فيها `؟.` كاملة: أول عدم قبل `؟.` ينهيها، وناتجها عدم.
    Safe(Box<Expr>),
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
