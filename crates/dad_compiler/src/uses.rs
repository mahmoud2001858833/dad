//! هل تستعمل دالة الصنف «الأصل»؟ إن لم تستعملها فلا داعي لحفظ كائنها.

use dad_ast::*;

pub fn uses_super(f: &FuncDecl) -> bool {
    let defaults = f.params.iter().filter_map(|p| p.default.as_ref());
    defaults.into_iter().any(expr) || block(&f.body)
}

/// هل في التعبير «الأصل»؟
pub fn uses_super_in(e: &Expr) -> bool {
    expr(e)
}

fn block(b: &Block) -> bool {
    b.stmts.iter().any(stmt)
}

fn some(e: &Option<Expr>) -> bool {
    e.as_ref().is_some_and(expr)
}

fn stmt(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::VarDecl { value, .. } | StmtKind::VarUnpack { value, .. } => expr(value),
        StmtKind::Assign { target, value, .. } => expr(target) || expr(value),
        StmtKind::AssignMany { targets, value } => targets.iter().any(expr) || expr(value),
        StmtKind::Expr(e) => expr(e),
        StmtKind::If {
            branches,
            else_block,
        } => {
            branches.iter().any(|(c, b)| expr(c) || block(b))
                || else_block.as_ref().is_some_and(block)
        }
        StmtKind::With { context, body, .. } => expr(context) || block(body),
        StmtKind::Match { subject, cases } => {
            expr(subject)
                || cases.iter().any(|c| {
                    c.pattern.exprs().into_iter().any(expr) || some(&c.guard) || block(&c.body)
                })
        }
        StmtKind::While { cond, body } => expr(cond) || block(body),
        StmtKind::For { iter, body, .. } => expr(iter) || block(body),
        StmtKind::Return(e) => some(e),
        StmtKind::Try {
            body,
            handlers,
            finally,
        } => {
            block(body)
                || handlers.iter().any(|h| expr(&h.error) || block(&h.body))
                || finally.as_ref().is_some_and(block)
        }
        StmtKind::Raise { value, cause } => some(value) || some(cause),
        StmtKind::Assert { cond, message } => expr(cond) || some(message),
        StmtKind::Del(list) => list.iter().any(expr),
        StmtKind::ClassDecl(c) => {
            let mut values = c.body.stmts.iter();
            some(&c.parent)
                || c.decorators.iter().any(expr)
                || values.any(|s| matches!(&s.kind, StmtKind::VarDecl { value, .. } if expr(value)))
        }
        // الدالة الداخلية ليست دالة صنف، فلا تعمل فيها «الأصل».
        StmtKind::FuncDecl(f) => f.decorators.iter().any(expr),
        StmtKind::Import(_)
        | StmtKind::Break
        | StmtKind::Continue
        | StmtKind::Pass
        | StmtKind::Nonlocal(_)
        | StmtKind::Global(_)
        | StmtKind::Error => false,
    }
}

fn expr(e: &Expr) -> bool {
    let boxed = |e: &Option<Box<Expr>>| e.as_deref().is_some_and(expr);
    match &e.kind {
        ExprKind::Super => true,
        ExprKind::Yield { value, .. } => boxed(value),
        ExprKind::Await(e) | ExprKind::Safe(e) => expr(e),
        ExprKind::Coalesce { lhs, rhs } => expr(lhs) || expr(rhs),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Lambda(_)
        | ExprKind::Error => false,
        ExprKind::Str(parts) => parts
            .iter()
            .any(|p| matches!(p, StrPart::Expr(e) if expr(e))),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
            expr(lhs) || expr(rhs)
        }
        ExprKind::Unary { expr: e, .. } => expr(e),
        ExprKind::Compare { first, rest } => expr(first) || rest.iter().any(|(_, e)| expr(e)),
        ExprKind::Call { callee, args } => expr(callee) || args.iter().any(|a| expr(&a.value)),
        ExprKind::Attr { obj, .. } | ExprKind::SafeAttr { obj, .. } => expr(obj),
        ExprKind::Index { obj, index } => expr(obj) || expr(index),
        ExprKind::Slice {
            obj,
            start,
            end,
            step,
        } => expr(obj) || boxed(start) || boxed(end) || boxed(step),
        ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().any(expr),
        ExprKind::Dict(pairs) => pairs.iter().any(|(k, v)| expr(k) || expr(v)),
        ExprKind::Comp {
            element,
            value,
            clauses,
            ..
        } => {
            expr(element)
                || boxed(value)
                || clauses.iter().any(|c| match c {
                    CompClause::For { iter, .. } => expr(iter),
                    CompClause::If(e) => expr(e),
                })
        }
        ExprKind::IfExpr { cond, then, else_ } => expr(cond) || expr(then) || expr(else_),
    }
}
