//! الأنواع المكتوبة في رأس الدالة، كما يقارن بها وقت التشغيل القيم.

use dad_ast::{Basic, Expr, ExprKind, Res, TypeExpr};
use dad_span::{Span, Symbol};

#[derive(Clone, Debug, PartialEq)]
pub struct TypeSpec {
    pub kind: TypeKind,
    /// كما كُتب. None للاتحاد و«عدم».
    pub name: Option<Symbol>,
    pub args: Vec<TypeSpec>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeKind {
    /// لا نتحقق منه: «أي»، أو اسم لا نعرفه.
    Open,
    Null,
    Basic(Basic),
    /// صنف في هذه الخانة من متغيرات الوحدة.
    Global(u32),
    /// صنف مدمج، مثل خطأ_قيمة.
    Builtin(u32),
    /// أحد `args`.
    Union,
}

impl TypeSpec {
    pub fn of(t: &TypeExpr) -> TypeSpec {
        let kind = match (&t.name, t.basic) {
            _ if t.union => TypeKind::Union,
            (None, _) => TypeKind::Null,
            (_, Some(Basic::Any)) => TypeKind::Open,
            (_, Some(b)) => TypeKind::Basic(b),
            (Some(n), None) => match n.res {
                Res::Global(slot) => TypeKind::Global(slot),
                Res::Builtin(i) => TypeKind::Builtin(i),
                _ => TypeKind::Open,
            },
        };
        TypeSpec {
            kind,
            name: t.name.map(|n| n.sym),
            args: t.args.iter().map(TypeSpec::of).collect(),
            span: t.span,
        }
    }

    /// نوع المعامل. `س: نص = عدم` يقبل «عدم» وإن لم يُكتب.
    pub fn of_param(t: &TypeExpr, default: Option<&Expr>) -> TypeSpec {
        let spec = TypeSpec::of(t);
        if default.is_none_or(|d| d.kind != ExprKind::Null) || spec.allows_null() {
            return spec;
        }
        let null = TypeSpec {
            kind: TypeKind::Null,
            name: None,
            args: vec![],
            span: t.span,
        };
        TypeSpec {
            kind: TypeKind::Union,
            name: None,
            args: vec![spec, null],
            span: t.span,
        }
    }

    /// كل قيمة تصلح.
    pub fn is_open(&self) -> bool {
        match self.kind {
            TypeKind::Open => true,
            TypeKind::Union => self.args.iter().any(TypeSpec::is_open),
            TypeKind::Basic(Basic::Optional) => self.args.first().is_none_or(TypeSpec::is_open),
            _ => false,
        }
    }

    pub fn allows_null(&self) -> bool {
        match self.kind {
            TypeKind::Open | TypeKind::Null | TypeKind::Basic(Basic::Optional) => true,
            TypeKind::Union => self.args.iter().any(TypeSpec::allows_null),
            _ => false,
        }
    }
}
