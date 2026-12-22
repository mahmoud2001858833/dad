//! يفحص البرنامج قبل تشغيله، ويخبر عن كل ميزة لا يعرفها المفسّر بعد.
//!
//! الفحص قبل التشغيل، حتى لا ينفَّذ نصف البرنامج ثم يتوقف.

use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::Span;

const SOON: &str = "الصياغة صحيحة، لكن التنفيذ قادم في المحطة (ب): لغة كاملة";

pub fn unsupported(p: &Program) -> Vec<Diagnostic> {
    let mut c = Check { diags: vec![] };
    c.stmts(&p.stmts);
    c.diags
}

struct Check {
    diags: Vec<Diagnostic>,
}

impl Check {
    fn no(&mut self, what: &str, span: Span) {
        self.diags.push(
            Diagnostic::error(ErrorCode::NOT_YET, format!("{what} غير مدعومة بعد"))
                .label(span, "ميزة قادمة")
                .note(SOON),
        );
    }

    fn stmts(&mut self, list: &[Stmt]) {
        list.iter().for_each(|s| self.stmt(s));
    }

    fn pattern(&mut self, p: &Pattern) {
        if p.names.len() > 1 {
            self.no("الحلقة بأكثر من متغير", p.span);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl { value, .. } => self.expr(value),
            StmtKind::Assign { target, value, .. } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::If {
                branches,
                else_block,
            } => {
                for (cond, body) in branches {
                    self.expr(cond);
                    self.stmts(&body.stmts);
                }
                if let Some(b) = else_block {
                    self.stmts(&b.stmts);
                }
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.stmts(&body.stmts);
            }
            StmtKind::For {
                pattern,
                iter,
                body,
            } => {
                self.pattern(pattern);
                self.expr(iter);
                self.stmts(&body.stmts);
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Pass | StmtKind::Error => {}
            // نشير إلى الاسم لا إلى الجسم كله، ولا نفحص الجسم لأن خطأً واحداً يكفي.
            StmtKind::FuncDecl(f) => self.no("الدوال التي تعرّفها بنفسك", f.name.span),
            StmtKind::ClassDecl(c) => self.no("الأصناف", c.name.span),
            StmtKind::Return(_) => self.no("جملة «أرجع»", s.span),
            StmtKind::Try { body, .. } => {
                let start = Span {
                    end: s.span.start + "حاول".len() as u32,
                    ..s.span
                };
                self.no("كتلة «حاول»", start);
                self.stmts(&body.stmts);
            }
            StmtKind::Raise(_) => self.no("جملة «ارفع»", s.span),
            StmtKind::Import(_) => self.no("الوحدات والاستيراد", s.span),
            StmtKind::Nonlocal(_) => self.no("جملة «خارجي»", s.span),
            StmtKind::Global(_) => self.no("جملة «عام»", s.span),
            StmtKind::Assert { .. } => self.no("جملة «أكد»", s.span),
            StmtKind::Del(_) => self.no("جملة «احذف»", s.span),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Name(_)
            | ExprKind::Error => {}
            ExprKind::Str(parts) => {
                for p in parts {
                    if let StrPart::Expr(e) = p {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Unary { expr, .. } => self.expr(expr),
            ExprKind::Compare { first, rest } => {
                self.expr(first);
                rest.iter().for_each(|(_, e)| self.expr(e));
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                self.expr(cond);
                self.expr(then);
                self.expr(else_);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                for a in args {
                    if matches!(a.kind, ArgKind::Star | ArgKind::DoubleStar) {
                        self.no("تمرير القيم بـ * و**", a.value.span);
                    }
                    self.expr(&a.value);
                }
            }
            ExprKind::Super => self.no("كلمة «الأصل»", e.span),
            ExprKind::Attr { .. } => self.no("الخصائص بعد النقطة", e.span),
            ExprKind::Index { .. } | ExprKind::Slice { .. } => {
                self.no("الفهرسة بالأقواس المربعة", e.span)
            }
            ExprKind::List(_) => self.no("القوائم", e.span),
            ExprKind::Dict(_) => self.no("القواميس", e.span),
            ExprKind::Tuple(_) => self.no("الصفوف", e.span),
            ExprKind::Comp { .. } => self.no("تعابير القوائم", e.span),
            ExprKind::Lambda { .. } => self.no("الدوال المجهولة", e.span),
        }
    }
}
