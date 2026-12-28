//! تمثيل الأنواع، ومتى تصلح قيمة نوع مكان نوع آخر.

use dad_ast::ModuleId;
use dad_span::Symbol;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ty {
    /// لم نصل إلى قيمته بعد في هذا المرور. لا يظهر في المرور الأخير إلا لما لا يُنفَّذ.
    Unknown,
    /// «أي»: لا نعرف نوعه، فلا نحكم عليه.
    Any,
    Null,
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    Range,
    List(Box<Ty>),
    Set(Box<Ty>),
    Dict(Box<Ty>, Box<Ty>),
    /// None: صف لا نعرف عدد عناصره.
    Tuple(Option<Vec<Ty>>),
    Iter(Box<Ty>),
    /// ناتج دالة غير متزامنة قبل «انتظر».
    Task(Box<Ty>),
    Func(Rc<Sig>),
    /// كائن من صنف.
    Object(usize),
    /// الصنف نفسه.
    Class(usize),
    Module(ModuleId),
    Union(Vec<Ty>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sig {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Ty,
    /// رأس دالة لم يُكتب نوع ناتجها، فنستنتجه من جسمها: [`crate::Key::Return`].
    pub infer: Option<dad_span::Span>,
    /// من المكتبة: ناتجها [`Ty::expected`].
    pub standard: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Param {
    pub sym: Symbol,
    pub name: String,
    pub ty: Ty,
    pub optional: bool,
    pub kind: dad_ast::ParamKind,
    pub at: dad_span::Span,
}

impl Ty {
    /// ما يبقى له معنى في وحدة أخرى. أرقام الأصناف تخص من فحصها، عدا الأخطاء المدمجة وهي الأولى.
    pub fn portable(&self, builtin: usize) -> Ty {
        let one = |t: &Ty| Box::new(t.portable(builtin));
        match self {
            Ty::Object(id) | Ty::Class(id) if *id >= builtin => Ty::Any,
            Ty::Unknown | Ty::Func(_) | Ty::Module(_) => Ty::Any,
            Ty::List(t) => Ty::List(one(t)),
            Ty::Set(t) => Ty::Set(one(t)),
            Ty::Iter(t) => Ty::Iter(one(t)),
            Ty::Task(t) => Ty::Task(one(t)),
            Ty::Dict(k, v) => Ty::Dict(one(k), one(v)),
            Ty::Tuple(Some(all)) => {
                Ty::Tuple(Some(all.iter().map(|t| t.portable(builtin)).collect()))
            }
            Ty::Union(all) => Ty::union(all.iter().map(|t| t.portable(builtin))),
            t => t.clone(),
        }
    }

    /// ناتج دالة من المكتبة كما يتوقعه من لم يكتب نوعه: بلا «عدم»، والاتحاد «أي».
    /// صاحب البرنامج قد يعرف أن النمط موجود في النص، فلا نعترض على ما يعمل.
    pub fn expected(&self) -> Ty {
        let one = |t: &Ty| Box::new(t.expected());
        match self {
            Ty::List(t) => Ty::List(one(t)),
            Ty::Set(t) => Ty::Set(one(t)),
            Ty::Iter(t) => Ty::Iter(one(t)),
            Ty::Task(t) => Ty::Task(one(t)),
            Ty::Dict(k, v) => Ty::Dict(one(k), one(v)),
            Ty::Tuple(Some(all)) => Ty::Tuple(Some(all.iter().map(Ty::expected).collect())),
            Ty::Union(all) => {
                let mut some = all.iter().filter(|t| **t != Ty::Null);
                match (some.next(), some.next()) {
                    (Some(t), None) => t.expected(),
                    _ => Ty::Any,
                }
            }
            t => t.clone(),
        }
    }

    pub fn list(t: Ty) -> Ty {
        Ty::List(Box::new(t))
    }

    pub fn iter(t: Ty) -> Ty {
        Ty::Iter(Box::new(t))
    }

    pub fn is_open(&self) -> bool {
        matches!(self, Ty::Any | Ty::Unknown)
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    /// أطراف الاتحاد، أو النوع وحده.
    pub fn parts(&self) -> &[Ty] {
        match self {
            Ty::Union(all) => all,
            one => std::slice::from_ref(one),
        }
    }

    /// اتحاد بلا تكرار. «أي» تبتلع البقية.
    pub fn union(all: impl IntoIterator<Item = Ty>) -> Ty {
        let mut out: Vec<Ty> = vec![];
        for t in all {
            for p in t.parts() {
                match p {
                    Ty::Any => return Ty::Any,
                    Ty::Unknown => {}
                    p if out.contains(p) => {}
                    p => out.push(p.clone()),
                }
            }
        }
        match out.len() {
            0 => Ty::Unknown,
            1 => out.remove(0),
            _ => Ty::Union(out),
        }
    }

    /// نوع واحد يصف القيمتين، أو «أي». لما لم يصرّح به المبرمج، فلا نبني عليه اتحاداً يفاجئه.
    pub fn join(self, other: Ty) -> Ty {
        match (self, other) {
            (Ty::Unknown, t) | (t, Ty::Unknown) => t,
            (a, b) if a == b => a,
            (a, b) if a.is_number() && b.is_number() => Ty::Float,
            (Ty::List(a), Ty::List(b)) => Ty::list(a.join(*b)),
            (Ty::Set(a), Ty::Set(b)) => Ty::Set(Box::new(a.join(*b))),
            (Ty::Dict(a, x), Ty::Dict(b, y)) => {
                Ty::Dict(Box::new(a.join(*b)), Box::new(x.join(*y)))
            }
            (Ty::Tuple(_), Ty::Tuple(_)) => Ty::Tuple(None),
            _ => Ty::Any,
        }
    }

    /// نوع متغير بلا تلميح من أول قيمة له. ما لا يكفي للحكم يصبح «أي»: عدم، والمجموعة الفارغة.
    pub fn settled(self) -> Ty {
        match self {
            Ty::Null => Ty::Any,
            Ty::List(t) => Ty::list(t.element()),
            Ty::Set(t) => Ty::Set(Box::new(t.element())),
            Ty::Dict(k, v) => Ty::Dict(Box::new(k.element()), Box::new(v.element())),
            t => t,
        }
    }

    fn element(self) -> Ty {
        match self {
            Ty::Unknown | Ty::Union(_) => Ty::Any,
            t => t.settled(),
        }
    }

    /// ما تعطيه حلقة «لكل». None: لا تمر عليه الحلقة.
    pub fn item(&self) -> Option<Ty> {
        Some(match self {
            Ty::Null | Ty::Bool | Ty::Int | Ty::Float | Ty::Func(_) | Ty::Class(_) => return None,
            Ty::Task(_) | Ty::Module(_) => return None,
            Ty::Str => Ty::Str,
            Ty::Bytes | Ty::Range => Ty::Int,
            Ty::List(t) | Ty::Set(t) | Ty::Iter(t) | Ty::Dict(t, _) => (**t).clone(),
            Ty::Tuple(Some(all)) => {
                let one = all.iter().cloned().reduce(Ty::join);
                one.unwrap_or(Ty::Unknown)
            }
            Ty::Union(all) => {
                let mut out = Ty::Unknown;
                for t in all {
                    out = out.join(t.item()?);
                }
                out
            }
            Ty::Unknown => Ty::Unknown,
            Ty::Any | Ty::Object(_) | Ty::Tuple(None) => Ty::Any,
        })
    }
}
