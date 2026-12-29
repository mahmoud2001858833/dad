//! كائن الشيفرة: ناتج ترجمة دالة أو وحدة.

use crate::{Op, Operand, TypeSpec};
use dad_ast::{Expr, ExprKind, FuncDecl, IntLit, ModuleId, ParamKind, StrPart, UnOp};
use dad_span::{Span, Symbol};

#[derive(Clone, Debug, PartialEq)]
pub struct CodeObject {
    /// كما يظهر في سلسلة الاستدعاء، مثل «نقطة.بناء».
    pub name: String,
    pub code: Vec<u8>,
    pub constants: Vec<Constant>,
    pub names: Vec<Symbol>,
    /// المعاملات أولى الخانات المحلية، بترتيبها.
    pub info: FuncInfo,
    pub num_locals: u32,
    /// أسماء الخانات المحلية، لـ dad dis. الخانة قد تخدم أكثر من اسم في كتل متتالية.
    pub local_names: Vec<Option<Symbol>>,
    pub upvalues: Vec<UpvalueDesc>,
    pub lines: LineTable,
    /// الأضيق أولاً.
    pub exceptions: Vec<TryRange>,
    /// أقصى عدد قيم مؤقتة فوق الخانات المحلية.
    pub max_stack: u32,
    /// ما قبله حساب القيم الافتراضية، والخطأ فيه يخص مكان الاستدعاء.
    pub body_start: u32,
    pub functions: Vec<CodeObject>,
    pub sites: Vec<CallSite>,
    pub classes: Vec<ClassInfo>,
    pub imports: Vec<ImportSite>,
    pub import_names: Vec<ImportedName>,
    /// فارغة إلا في وضع التنقيح.
    pub pauses: Vec<Pause>,
}

/// ما يعرفه المنقّح عند جملة: الأسماء المحلية التي كُتبت قبلها وخاناتها، الداخلي منها أخيراً.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pause {
    pub names: Vec<(Symbol, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Int(i64),
    /// صحيح خارج نطاق i64، بأرقامه العشرية.
    Big(String),
    Float(f64),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuncKind {
    Normal,
    /// @خاصية
    Property,
    /// @ثابتة
    Static,
    /// @صنفية
    ClassMethod,
}

/// ماذا يحدث عند استدعاء الدالة؟
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// تعمل إلى آخرها.
    Normal,
    /// فيها «أنتج»: ترجع مولداً.
    Generator,
    /// غير_متزامن: ترجع عملية تُنتظر.
    Async,
}

/// ما نعرفه عن الدالة من رأسها.
#[derive(Clone, Debug, PartialEq)]
pub struct FuncInfo {
    /// None للدالة المجهولة وللوحدة.
    pub name: Option<Symbol>,
    /// من بداية التعريف إلى نهاية رأسه.
    pub head: Span,
    pub doc: Option<String>,
    pub params: Vec<ParamInfo>,
    /// يغيّره المزخرف: ينشئ دالة أخرى بالشيفرة نفسها.
    pub kind: FuncKind,
    pub flow: Flow,
    /// النوع المكتوب بعد `->`، إن كان يمنع شيئاً. غائب في المولدات.
    pub ret: Option<TypeSpec>,
    /// لأحد معاملاتها نوع مكتوب يمنع شيئاً.
    pub typed: bool,
    /// مكتوبة داخل صنف، ولو في دالة داخل دالته.
    pub in_class: bool,
}

/// لا يفحص هذه الدالة شيء من رأسها، كالوحدة والتعبير الكسول.
impl Default for FuncInfo {
    fn default() -> FuncInfo {
        FuncInfo {
            name: None,
            head: Span::new(dad_span::FileId(0), 0, 0),
            doc: None,
            params: vec![],
            kind: FuncKind::Normal,
            flow: Flow::Normal,
            ret: None,
            typed: false,
            in_class: false,
        }
    }
}

impl FuncInfo {
    pub fn of(f: &FuncDecl) -> FuncInfo {
        let params = f.params.iter().map(|p| ParamInfo {
            name: p.name.sym,
            kind: p.kind,
            default: p.default.as_ref().map(|d| d.span),
            plain: p.default.as_ref().and_then(Plain::of),
            ty: p
                .ty
                .as_ref()
                .filter(|_| p.kind == ParamKind::Normal)
                .map(|t| TypeSpec::of_param(t, p.default.as_ref())),
        });
        let params: Vec<_> = params.collect();
        let strict = |t: &TypeSpec| !t.is_open();
        FuncInfo {
            name: f.name.map(|n| n.sym),
            head: f.head,
            doc: f.doc.clone(),
            typed: params.iter().any(|p| p.ty.as_ref().is_some_and(strict)),
            ret: f
                .ret
                .as_ref()
                .filter(|_| !f.generator)
                .map(TypeSpec::of)
                .filter(strict),
            in_class: f.in_class,
            params,
            kind: FuncKind::Normal,
            flow: match (f.is_async, f.generator) {
                (true, _) => Flow::Async,
                (_, true) => Flow::Generator,
                _ => Flow::Normal,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub name: Symbol,
    pub kind: ParamKind,
    /// مكان القيمة الافتراضية إن وُجدت.
    pub default: Option<Span>,
    /// القيمة الافتراضية نفسها، إن كانت مكتوبة كما هي بلا حساب.
    pub plain: Option<Plain>,
    /// النوع المكتوب. غائب عما يجمع الباقي بنجمة.
    pub ty: Option<TypeSpec>,
}

/// قيمة افتراضية تُعرف دون تشغيل شيء.
#[derive(Clone, Debug, PartialEq)]
pub enum Plain {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    EmptyList,
    EmptyDict,
}

impl Plain {
    pub fn of(e: &Expr) -> Option<Plain> {
        Some(match &e.kind {
            ExprKind::Null => Plain::Null,
            ExprKind::Bool(b) => Plain::Bool(*b),
            ExprKind::Int(IntLit::Small(n)) => Plain::Int(*n),
            ExprKind::Float(n) => Plain::Float(*n),
            ExprKind::Str(parts) => match &parts[..] {
                [] => Plain::Str(String::new()),
                [StrPart::Text(t)] => Plain::Str(t.to_string()),
                _ => return None,
            },
            ExprKind::List(all) if all.is_empty() => Plain::EmptyList,
            ExprKind::Dict(all) if all.is_empty() => Plain::EmptyDict,
            ExprKind::Unary {
                op: UnOp::Neg,
                expr,
            } => match Plain::of(expr)? {
                Plain::Int(n) => Plain::Int(n.checked_neg()?),
                Plain::Float(n) => Plain::Float(-n),
                _ => return None,
            },
            _ => return None,
        })
    }
}

/// من أين تأتي القيمة الملتقطة عند إنشاء الدالة.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpvalueDesc {
    /// خانة في الدالة المحيطة مباشرة، وإلا فهو متغير ملتقط فيها.
    pub local: bool,
    pub index: u32,
    pub name: Symbol,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallSite {
    pub span: Span,
    /// ما قبل القوس.
    pub callee: Span,
    pub args: Vec<ArgSite>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArgSite {
    pub kind: ArgKind,
    /// للمعامل المسمى: مكان الاسم.
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArgKind {
    Positional,
    Named(Symbol),
    Star,
    DoubleStar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassInfo {
    pub name: String,
    pub has_parent: bool,
    pub doc: Option<String>,
}

/// `استورد أ.ب`: تُشغَّل أ ثم ب، ثم توضع `bind` على المكدس.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSite {
    pub targets: Vec<(ModuleId, Symbol)>,
    pub bind: ModuleId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImportedName {
    /// None إن لم يكن قبل الأسماء مسار: من . استورد ب
    pub from: Option<ModuleId>,
    pub name: Symbol,
    /// الاسم وحدة فرعية، لا قيمة.
    pub module: Option<ModuleId>,
}

/// أخطاء يعرفها المترجم ولا تقع إلا عند التنفيذ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// «الأصل» بلا نقطة بعدها.
    BareSuper,
    /// «الأصل» أُعطيت قيمة.
    SuperArgs,
    /// تعبير تداخله أعمق من المسموح.
    TooDeep,
    /// دالة كُتب أنها ترجع قيمة، ووصلت إلى آخرها بلا «أرجع».
    NoReturn,
}

impl Failure {
    pub const ALL: [Failure; 4] = [
        Failure::BareSuper,
        Failure::SuperArgs,
        Failure::TooDeep,
        Failure::NoReturn,
    ];
}

/// نطاق تعليمات محمي. عند خطأ داخله يُقتطع المكدس إلى `depth` ثم يُعمل بـ `action`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TryRange {
    pub start: u32,
    pub end: u32,
    pub depth: u32,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// يصبح الخطأ معلقاً، ونكمل من هذا العنوان.
    Catch(u32),
    /// كنا نطابق أنواع «التقط»: الخطأ الجديد يأخذ المعلق سياقاً له ويكمل صعوده.
    Matching,
    /// كنا في جسم «التقط»: نعيد الخطأ المُعالَج السابق، والجديد يأخذ الحالي سياقاً له.
    Handling,
    /// كنا في «أخيراً»: إن كان وراءها خطأ معلق فهو سياق الجديد.
    Finally,
}

/// من عنوان التعليمة إلى أماكنها في المصدر. لا نضيف سطراً إلا عندما تتغير الأماكن.
///
/// للتعليمة مكان واحد أو أكثر: الجمع مثلاً له مكان الطرف الأول ثم الثاني.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineTable {
    /// (أول عنوان، أول مكان في `spans`).
    pub entries: Vec<(u32, u32)>,
    pub spans: Vec<Span>,
}

impl LineTable {
    pub fn add(&mut self, at: u32, spans: &[Span]) {
        let last = self.entries.last().map(|(_, i)| &self.spans[*i as usize..]);
        if spans.is_empty() || last == Some(spans) {
            return;
        }
        self.entries.push((at, self.spans.len() as u32));
        self.spans.extend_from_slice(spans);
    }

    /// رقم أول مكان للتعليمة في `spans`.
    pub fn find(&self, at: u32) -> u32 {
        let after = self.entries.partition_point(|(start, _)| *start <= at);
        after.checked_sub(1).map_or(0, |i| self.entries[i].1)
    }
}

/// تعليمة مفكوكة، بمعاملها كاملاً.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    /// عنوانها، ومنه عنوان `Extended` التي تسبقها.
    pub at: u32,
    pub next: u32,
    pub op: Op,
    pub arg: u32,
}

impl Instruction {
    /// عنوان الهدف إن كانت قفزة.
    pub fn target(&self) -> Option<u32> {
        match self.op.operand() {
            Operand::Forward => self.next.checked_add(self.arg),
            Operand::Back => self.next.checked_sub(self.arg),
            _ => None,
        }
    }
}

impl CodeObject {
    /// يفك التعليمات بالترتيب. `Err` وفيه العنوان إن كانت البايتات غير صالحة.
    pub fn instructions(&self) -> Result<Vec<Instruction>, u32> {
        let mut all = Vec::with_capacity(self.code.len() / 2);
        let (mut ip, mut at, mut high) = (0usize, 0u32, None);
        while ip < self.code.len() {
            let bad = ip as u32;
            let op = Op::from_byte(self.code[ip]).ok_or(bad)?;
            ip += 1;
            let mut arg = 0;
            if op.operand() != Operand::None {
                let bytes = self.code.get(ip..ip + 2).ok_or(bad)?;
                arg = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
                ip += 2;
            }
            if op == Op::Extended {
                if high.replace(arg).is_some() {
                    return Err(bad);
                }
                continue;
            }
            all.push(Instruction {
                at,
                next: ip as u32,
                op,
                arg: arg | high.take().unwrap_or(0) << 16,
            });
            at = ip as u32;
        }
        match high {
            Some(_) => Err(at),
            None => Ok(all),
        }
    }

    /// هي وكل الدوال داخلها.
    pub fn each(&self, f: &mut impl FnMut(&CodeObject)) {
        f(self);
        self.functions.iter().for_each(|c| c.each(f));
    }
}
