//! ما نعرفه بعد شرط: داخل «إذا س هو ليس عدم» لا يكون س عدماً.

use crate::ty::Ty;
use crate::Checker;
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::*;
use dad_span::Symbol;

/// هل تنتهي الكتلة دائماً بخروج منها، فلا يصل التنفيذ إلى ما بعدها؟
pub(crate) fn leaves(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(_) | StmtKind::Raise { .. } | StmtKind::Break | StmtKind::Continue => true,
        StmtKind::If {
            branches,
            else_block: Some(e),
        } => leaves(e) && branches.iter().all(|(_, b)| leaves(b)),
        StmtKind::While { cond, body } => cond.kind == ExprKind::Bool(true) && !breaks(body),
        StmtKind::With { body, .. } => leaves(body),
        StmtKind::Try {
            body,
            handlers,
            finally,
        } => {
            finally.as_ref().is_some_and(leaves)
                || leaves(body) && handlers.iter().all(|h| leaves(&h.body))
        }
        StmtKind::Match { cases, .. } => {
            let all = cases
                .iter()
                .any(|c| c.guard.is_none() && c.pattern.always());
            all && cases.iter().all(|c| leaves(&c.body))
        }
        _ => false,
    })
}

/// هل فيها «توقف» تخص هذه الحلقة؟
fn breaks(b: &Block) -> bool {
    struct Find(bool);
    impl Visitor for Find {
        fn stmt(&mut self, s: &Stmt) {
            match s.kind {
                StmtKind::Break => self.0 = true,
                StmtKind::While { .. } | StmtKind::For { .. } | StmtKind::FuncDecl(_) => {}
                _ => walk_stmt(self, s),
            }
        }
    }
    let mut find = Find(false);
    find.block(b);
    find.0
}

/// الأسماء التي يُسند إليها داخل الكتلة.
struct Assigned(Vec<Symbol>);

impl Visitor for Assigned {
    fn stmt(&mut self, s: &Stmt) {
        let mut add = |e: &Expr| {
            if let ExprKind::Name(n) = &e.kind {
                self.0.push(n.sym);
            }
        };
        match &s.kind {
            StmtKind::Assign { target, .. } => add(target),
            StmtKind::AssignMany { targets, .. } => targets.iter().for_each(add),
            _ => {}
        }
        walk_stmt(self, s);
    }
}

impl Checker<'_> {
    /// ما أُسند إليه داخل حلقة أو «حاول» لا نعرف نوعه المضيّق قبلها وبعدها.
    pub(crate) fn forget(&mut self, blocks: &[&Block]) {
        let mut found = Assigned(vec![]);
        blocks.iter().for_each(|b| found.block(b));
        for sym in found.0 {
            if let Some(key) = self.var(sym).map(|v| v.key) {
                self.narrowed.remove(&key);
            }
        }
    }

    fn name_type(&self, e: &Expr) -> Option<(dad_span::Span, Ty)> {
        let ExprKind::Name(n) = &e.kind else {
            return None;
        };
        let v = self.var(n.sym)?;
        Some((v.key, self.var_type(v)))
    }

    /// يضيّق الأنواع بافتراض أن الشرط صح أو خطأ.
    pub(crate) fn assume(&mut self, cond: &Expr, truth: bool) {
        match &cond.kind {
            ExprKind::Unary {
                op: UnOp::Not,
                expr,
            } => self.assume(expr, !truth),
            // «أ و ب» صح: كلاهما صح. «أ أو ب» خطأ: كلاهما خطأ. وغير ذلك لا نعرف أيهما.
            ExprKind::Logical { op, lhs, rhs } if (*op == LogicOp::And) == truth => {
                self.assume(lhs, truth);
                self.assume(rhs, truth);
            }
            ExprKind::Compare { first, rest } => {
                let [(op, right)] = &rest[..] else { return };
                let is = match op {
                    CmpOp::Is | CmpOp::Eq => truth,
                    CmpOp::IsNot | CmpOp::NotEq => !truth,
                    _ => return,
                };
                let other = match (&first.kind, &right.kind) {
                    (_, ExprKind::Null) => first,
                    (ExprKind::Null, _) => right,
                    _ => return,
                };
                let Some((key, t)) = self.name_type(other) else {
                    return;
                };
                let keep = t
                    .parts()
                    .iter()
                    .filter(|p| (**p == Ty::Null) == is)
                    .cloned();
                let kept = Ty::union(keep);
                if !t.is_open() && kept != Ty::Unknown {
                    self.narrowed.insert(key, kept);
                }
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Name(n) = &callee.kind else {
                    return;
                };
                let [value, kind] = &args[..] else { return };
                if self.plain(n.sym) != "هو_من" || self.var(n.sym).is_some() {
                    return;
                }
                let Some((key, t)) = self.name_type(&value.value) else {
                    return;
                };
                self.is_instance(key, t, &kind.value, truth);
            }
            _ => {}
        }
    }

    fn is_instance(&mut self, key: dad_span::Span, t: Ty, kind: &Expr, truth: bool) {
        let kinds = match &kind.kind {
            ExprKind::Tuple(all) => all.iter().map(|e| self.named_type(e)).collect(),
            _ => vec![self.named_type(kind)],
        };
        let kinds: Option<Vec<Ty>> = kinds.into_iter().collect();
        let Some(kinds) = kinds else {
            // صنف لا نعرفه: قد يكون أي شيء بعد هذا الشرط.
            self.narrowed.insert(key, Ty::Any);
            return;
        };
        let matches = |c: &Self, t: &Ty| {
            kinds
                .iter()
                .any(|k| t == k || !t.is_number() && c.fits(t, k))
        };
        let kept: Vec<Ty> = t
            .parts()
            .iter()
            .filter(|p| p.is_open() || matches(self, p) == truth)
            .cloned()
            .collect();
        let narrow = match (truth, kept.is_empty()) {
            // متغير بلا تلميح: الشرط نفسه يخبرنا.
            (true, true) => Ty::union(kinds),
            (true, false) if t.is_open() => Ty::union(kinds),
            (false, true) => return,
            _ => Ty::union(kept),
        };
        self.narrowed.insert(key, narrow);
    }

    /// النوع الذي يسمّيه تعبير في «هو_من».
    fn named_type(&mut self, e: &Expr) -> Option<Ty> {
        let ExprKind::Name(n) = &e.kind else {
            return None;
        };
        if let Some(v) = self.var(n.sym).cloned() {
            return match self.var_type(&v) {
                Ty::Class(id) => Some(Ty::Object(id)),
                _ => None,
            };
        }
        Some(match self.plain(n.sym) {
            "صحيح" => Ty::Int,
            "عشري" => Ty::Float,
            "نص" => Ty::Str,
            "منطقي" => Ty::Bool,
            "مدى" => Ty::Range,
            "بايتات" => Ty::Bytes,
            "قائمة" => Ty::list(Ty::Any),
            "مجموعة" => Ty::Set(Box::new(Ty::Any)),
            "قاموس" => Ty::Dict(Box::new(Ty::Any), Box::new(Ty::Any)),
            "صف" => Ty::Tuple(None),
            name => Ty::Object(*self.error_ids.get(name)?),
        })
    }
}
