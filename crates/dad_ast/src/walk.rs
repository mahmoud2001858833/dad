//! المرور على كل جملة وتعبير في الشجرة.

use crate::*;

pub trait Visitor {
    fn stmt(&mut self, s: &Stmt) {
        walk_stmt(self, s);
    }
    fn expr(&mut self, e: &Expr) {
        walk_expr(self, e);
    }
    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }
}

pub fn walk_stmt<V: Visitor + ?Sized>(v: &mut V, s: &Stmt) {
    match &s.kind {
        StmtKind::VarDecl { value, .. } | StmtKind::VarUnpack { value, .. } => v.expr(value),
        StmtKind::AssignMany { targets, value } => {
            targets.iter().for_each(|t| v.expr(t));
            v.expr(value);
        }
        StmtKind::Assign { target, value, .. } => {
            v.expr(target);
            v.expr(value);
        }
        StmtKind::Expr(e) => v.expr(e),
        StmtKind::If {
            branches,
            else_block,
        } => {
            for (cond, body) in branches {
                v.expr(cond);
                v.block(body);
            }
            else_block.iter().for_each(|b| v.block(b));
        }
        StmtKind::While { cond, body } => {
            v.expr(cond);
            v.block(body);
        }
        StmtKind::For { iter, body, .. } => {
            v.expr(iter);
            v.block(body);
        }
        StmtKind::With { context, body, .. } => {
            v.expr(context);
            v.block(body);
        }
        StmtKind::Return(e) => e.iter().for_each(|e| v.expr(e)),
        StmtKind::FuncDecl(f) => walk_func(v, f),
        StmtKind::ClassDecl(c) => {
            c.decorators.iter().for_each(|e| v.expr(e));
            c.parent.iter().for_each(|e| v.expr(e));
            v.block(&c.body);
        }
        StmtKind::Match { subject, cases } => {
            v.expr(subject);
            for c in cases {
                c.pattern.exprs().into_iter().for_each(|e| v.expr(e));
                c.guard.iter().for_each(|e| v.expr(e));
                v.block(&c.body);
            }
        }
        StmtKind::Try {
            body,
            handlers,
            finally,
        } => {
            v.block(body);
            for h in handlers {
                v.expr(&h.error);
                v.block(&h.body);
            }
            finally.iter().for_each(|b| v.block(b));
        }
        StmtKind::Raise { value, cause } => {
            value.iter().chain(cause).for_each(|e| v.expr(e));
        }
        StmtKind::Assert { cond, message } => {
            v.expr(cond);
            message.iter().for_each(|e| v.expr(e));
        }
        StmtKind::Del(all) => all.iter().for_each(|e| v.expr(e)),
        StmtKind::Break
        | StmtKind::Continue
        | StmtKind::Pass
        | StmtKind::Import(_)
        | StmtKind::Nonlocal(_)
        | StmtKind::Global(_)
        | StmtKind::Error => {}
    }
}

pub fn walk_func<V: Visitor + ?Sized>(v: &mut V, f: &FuncDecl) {
    f.decorators.iter().for_each(|e| v.expr(e));
    for p in &f.params {
        p.default.iter().for_each(|e| v.expr(e));
    }
    v.block(&f.body);
}

pub fn walk_expr<V: Visitor + ?Sized>(v: &mut V, e: &Expr) {
    match &e.kind {
        ExprKind::Str(parts) => {
            for p in parts {
                if let StrPart::Expr(e) = p {
                    v.expr(e);
                }
            }
        }
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
            v.expr(lhs);
            v.expr(rhs);
        }
        ExprKind::Unary { expr, .. } => v.expr(expr),
        ExprKind::Compare { first, rest } => {
            v.expr(first);
            rest.iter().for_each(|(_, e)| v.expr(e));
        }
        ExprKind::Call { callee, args } => {
            v.expr(callee);
            args.iter().for_each(|a| v.expr(&a.value));
        }
        ExprKind::Attr { obj, .. } | ExprKind::SafeAttr { obj, .. } => v.expr(obj),
        ExprKind::Index { obj, index } => {
            v.expr(obj);
            v.expr(index);
        }
        ExprKind::Slice {
            obj,
            start,
            end,
            step,
        } => {
            v.expr(obj);
            for e in [start, end, step].into_iter().flatten() {
                v.expr(e);
            }
        }
        ExprKind::List(all) | ExprKind::Tuple(all) => all.iter().for_each(|e| v.expr(e)),
        ExprKind::Dict(all) => {
            for (k, x) in all {
                v.expr(k);
                v.expr(x);
            }
        }
        ExprKind::Comp {
            element,
            value,
            clauses,
            ..
        } => {
            for c in clauses {
                match c {
                    CompClause::For { iter, .. } => v.expr(iter),
                    CompClause::If(e) => v.expr(e),
                }
            }
            v.expr(element);
            value.iter().for_each(|e| v.expr(e));
        }
        ExprKind::Yield { value, .. } => value.iter().for_each(|e| v.expr(e)),
        ExprKind::Await(e) | ExprKind::Safe(e) => v.expr(e),
        ExprKind::Coalesce { lhs, rhs } => {
            v.expr(lhs);
            v.expr(rhs);
        }
        ExprKind::Lambda(f) => walk_func(v, f),
        ExprKind::IfExpr { cond, then, else_ } => {
            v.expr(cond);
            v.expr(then);
            v.expr(else_);
        }
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Super
        | ExprKind::Error => {}
    }
}
