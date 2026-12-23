//! كائن الشيفرة: ناتج ترجمة دالة أو وحدة.

use crate::{Op, Operand};
use dad_ast::{FuncDecl, ModuleId, ParamKind};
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
}

impl FuncInfo {
    pub fn of(f: &FuncDecl) -> FuncInfo {
        let params = f.params.iter().map(|p| ParamInfo {
            name: p.name.sym,
            kind: p.kind,
            default: p.default.as_ref().map(|d| d.span),
        });
        FuncInfo {
            name: f.name.map(|n| n.sym),
            head: f.head,
            doc: f.doc.clone(),
            params: params.collect(),
            kind: FuncKind::Normal,
            flow: match (f.is_async, f.generator) {
                (true, _) => Flow::Async,
                (_, true) => Flow::Generator,
                _ => Flow::Normal,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamInfo {
    pub name: Symbol,
    pub kind: ParamKind,
    /// مكان القيمة الافتراضية إن وُجدت.
    pub default: Option<Span>,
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
}

impl Failure {
    pub const ALL: [Failure; 3] = [Failure::BareSuper, Failure::SuperArgs, Failure::TooDeep];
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
