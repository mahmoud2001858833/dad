use crate::*;
use dad_span::{Interner, SourceMap};
use std::fmt::Write;

/// يطبع الشجرة بشكل مقروء: عقدة في كل سطر، والأبناء مزاحون، ومدى كل عقدة (سطر:عمود) في آخره.
pub fn print_program(p: &Program, sm: &SourceMap, names: &Interner) -> String {
    let mut pr = Printer {
        sm,
        names,
        out: String::from("برنامج\n"),
        level: 1,
    };
    pr.stmts(&p.stmts);
    pr.out
}

struct Printer<'a> {
    sm: &'a SourceMap,
    names: &'a Interner,
    out: String,
    level: usize,
}

impl Printer<'_> {
    fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "{}{text}", "  ".repeat(self.level));
    }

    fn node(&mut self, text: &str, span: Span) {
        let a = self.sm.line_col(span.file, span.start as usize);
        let b = self.sm.line_col(span.file, span.end as usize);
        self.line(&format!(
            "{text}  [{}:{}-{}:{}]",
            a.line, a.col, b.line, b.col
        ));
    }

    fn nest(&mut self, f: impl FnOnce(&mut Self)) {
        self.level += 1;
        f(self);
        self.level -= 1;
    }

    /// عنوان فرعي مثل «الشرط:» تحته عقدة أو أكثر.
    fn part(&mut self, title: &str, f: impl FnOnce(&mut Self)) {
        self.line(&format!("{title}:"));
        self.nest(f);
    }

    fn name(&self, i: Ident) -> String {
        format!("«{}»", self.names.resolve(i.sym))
    }

    fn name_list(&self, list: &[Ident], sep: &str) -> String {
        list.iter()
            .map(|i| self.names.resolve(i.sym))
            .collect::<Vec<_>>()
            .join(sep)
    }

    fn ty(&self, t: &TypeExpr) -> String {
        if t.union {
            let all: Vec<_> = t.args.iter().map(|a| self.ty(a)).collect();
            return all.join(" | ");
        }
        let mut s = t.name.map_or("عدم".to_owned(), |n| {
            self.names.resolve(n.sym).to_owned()
        });
        if !t.args.is_empty() {
            let _ = write!(
                s,
                "[{}]",
                t.args
                    .iter()
                    .map(|a| self.ty(a))
                    .collect::<Vec<_>>()
                    .join("، ")
            );
        }
        s
    }

    fn typed(&self, name: Ident, ty: &Option<TypeExpr>) -> String {
        match ty {
            Some(t) => format!("{} : {}", self.name(name), self.ty(t)),
            None => self.name(name),
        }
    }

    fn stmts(&mut self, list: &[Stmt]) {
        for s in list {
            self.stmt(s);
        }
    }

    fn block(&mut self, title: &str, b: &Block) {
        self.part(title, |p| p.stmts(&b.stmts));
    }

    fn stmt(&mut self, s: &Stmt) {
        let at = s.span;
        match &s.kind {
            StmtKind::VarDecl {
                name,
                ty,
                value,
                is_const,
            } => {
                let kind = if *is_const { "ثابت" } else { "متغير" };
                self.node(&format!("{kind} {}", self.typed(*name, ty)), at);
                self.nest(|p| p.expr(value));
            }
            StmtKind::VarUnpack {
                pattern,
                value,
                is_const,
            } => {
                let kind = if *is_const { "ثابت" } else { "متغير" };
                self.node(
                    &format!("{kind} «{}»", self.name_list(&pattern.names, "، ")),
                    at,
                );
                self.nest(|p| p.expr(value));
            }
            StmtKind::AssignMany { targets, value } => {
                self.node("إسناد متعدد", at);
                self.nest(|p| {
                    p.part("إلى", |p| targets.iter().for_each(|t| p.expr(t)));
                    p.expr(value);
                });
            }
            StmtKind::Assign { target, op, value } => {
                self.node(&format!("إسناد {}=", op.map_or("", BinOp::text)), at);
                self.nest(|p| {
                    p.expr(target);
                    p.expr(value);
                });
            }
            StmtKind::Expr(e) => {
                self.node("تعبير", at);
                self.nest(|p| p.expr(e));
            }
            StmtKind::If {
                branches,
                else_block,
            } => {
                self.node("إذا", at);
                self.nest(|p| {
                    for (cond, body) in branches {
                        p.part("الشرط", |p| p.expr(cond));
                        p.block("عندها", body);
                    }
                    if let Some(b) = else_block {
                        p.block("وإلا", b);
                    }
                });
            }
            StmtKind::While { cond, body } => {
                self.node("طالما", at);
                self.nest(|p| {
                    p.part("الشرط", |p| p.expr(cond));
                    p.block("الجسم", body);
                });
            }
            StmtKind::For {
                pattern,
                iter,
                body,
                is_async,
            } => {
                let word = if *is_async {
                    "لكل غير_متزامن"
                } else {
                    "لكل"
                };
                self.node(
                    &format!("{word} «{}»", self.name_list(&pattern.names, "، ")),
                    at,
                );
                self.nest(|p| {
                    p.part("في", |p| p.expr(iter));
                    p.block("الجسم", body);
                });
            }
            StmtKind::Break => self.node("توقف", at),
            StmtKind::Continue => self.node("تابع", at),
            StmtKind::Pass => self.node("تجاوز", at),
            StmtKind::Return(e) => self.optional("أرجع", e, at),
            StmtKind::Raise { value, cause } => {
                self.optional("ارفع", value, at);
                if let Some(c) = cause {
                    self.nest(|p| p.part("بسبب", |p| p.expr(c)));
                }
            }
            StmtKind::FuncDecl(f) => {
                let ret = f
                    .ret
                    .as_ref()
                    .map_or(String::new(), |t| format!(" -> {}", self.ty(t)));
                let name = f.name.map_or(String::new(), |n| self.name(n));
                self.decorators(&f.decorators);
                let word = if f.is_async {
                    "غير_متزامن دالة"
                } else {
                    "دالة"
                };
                self.node(&format!("{word} {name}{ret}"), at);
                self.nest(|p| {
                    p.params(&f.params);
                    p.block("الجسم", &f.body);
                });
            }
            StmtKind::ClassDecl(c) => {
                self.decorators(&c.decorators);
                self.node(&format!("صنف {}", self.name(c.name)), at);
                self.nest(|p| {
                    if let Some(e) = &c.parent {
                        p.part("يرث", |p| p.expr(e));
                    }
                    p.block("الجسم", &c.body);
                });
            }
            StmtKind::Try {
                body,
                handlers,
                finally,
            } => {
                self.node("حاول", at);
                self.nest(|p| {
                    p.block("الجسم", body);
                    for h in handlers {
                        let name = h
                            .name
                            .map_or(String::new(), |n| format!(" باسم {}", p.name(n)));
                        p.node(&format!("التقط{name}"), h.span);
                        p.nest(|p| {
                            p.part("النوع", |p| p.expr(&h.error));
                            p.block("الجسم", &h.body);
                        });
                    }
                    if let Some(b) = finally {
                        p.block("أخيراً", b);
                    }
                });
            }
            StmtKind::With {
                context,
                name,
                body,
                is_async,
            } => {
                let name = name.map_or(String::new(), |n| format!(" باسم {}", self.name(n)));
                let word = if *is_async {
                    "مع غير_متزامن"
                } else {
                    "مع"
                };
                self.node(&format!("{word}{name}"), at);
                self.nest(|p| {
                    p.part("المورد", |p| p.expr(context));
                    p.block("الجسم", body);
                });
            }
            StmtKind::Match { subject, cases } => {
                self.node("طابق", at);
                self.nest(|p| {
                    p.expr(subject);
                    for c in cases {
                        p.node("حالة", c.span);
                        p.nest(|p| {
                            p.case(&c.pattern);
                            if let Some(g) = &c.guard {
                                p.part("إذا", |p| p.expr(g));
                            }
                            p.block("الجسم", &c.body);
                        });
                    }
                });
            }
            StmtKind::Import(ImportStmt::Module { path, alias, .. }) => {
                let alias = alias.map_or(String::new(), |a| format!(" باسم {}", self.name(a)));
                self.node(
                    &format!("استورد «{}»{alias}", self.name_list(path, ".")),
                    at,
                );
            }
            StmtKind::Import(ImportStmt::Names {
                level, path, names, ..
            }) => {
                let list: Vec<String> = names
                    .iter()
                    .map(|n| match n.alias {
                        Some(a) => format!("{} باسم {}", self.name(n.name), self.name(a)),
                        None => self.name(n.name),
                    })
                    .collect();
                let from = format!("{}{}", ".".repeat(*level), self.name_list(path, "."));
                self.node(&format!("من «{from}» استورد {}", list.join("، ")), at);
            }
            StmtKind::Nonlocal(n) => self.node(&format!("خارجي «{}»", self.name_list(n, "، ")), at),
            StmtKind::Global(n) => self.node(&format!("عام «{}»", self.name_list(n, "، ")), at),
            StmtKind::Assert { cond, message } => {
                self.node("أكد", at);
                self.nest(|p| {
                    p.expr(cond);
                    if let Some(m) = message {
                        p.part("الرسالة", |p| p.expr(m));
                    }
                });
            }
            StmtKind::Del(targets) => {
                self.node("احذف", at);
                self.nest(|p| targets.iter().for_each(|t| p.expr(t)));
            }
            StmtKind::Error => self.node("جملة خاطئة", at),
        }
    }

    fn decorators(&mut self, all: &[Expr]) {
        for d in all {
            match &d.kind {
                ExprKind::Name(n) => self.line(&format!("@{}", self.names.resolve(n.sym))),
                _ => self.part("@", |p| p.expr(d)),
            }
        }
    }

    fn case(&mut self, c: &CasePattern) {
        let at = c.span;
        match &c.kind {
            CaseKind::Any => self.node("أي شيء", at),
            CaseKind::Capture(n) => self.node(&format!("التقاط {}", self.name(*n)), at),
            CaseKind::Value(e) => self.expr(e),
            CaseKind::List { items, star } => {
                self.node("نمط قائمة", at);
                self.nest(|p| {
                    for (i, c) in items.iter().enumerate() {
                        if *star == Some(i) {
                            p.part("*", |p| p.case(c));
                        } else {
                            p.case(c);
                        }
                    }
                });
            }
            CaseKind::Dict { pairs, rest } => {
                self.node("نمط قاموس", at);
                self.nest(|p| {
                    for (k, c) in pairs {
                        p.part("مفتاح", |p| p.expr(k));
                        p.part("قيمة", |p| p.case(c));
                    }
                    if let Some(n) = rest {
                        p.line(&format!("** {}", p.name(*n)));
                    }
                });
            }
            CaseKind::Class {
                class,
                positional,
                named,
            } => {
                self.node("نمط صنف", at);
                self.nest(|p| {
                    p.expr(class);
                    positional.iter().for_each(|c| p.case(c));
                    for (n, c) in named {
                        p.part(&format!("{} =", p.name(*n)), |p| p.case(c));
                    }
                });
            }
            CaseKind::Or(all) => {
                self.node("بدائل", at);
                self.nest(|p| all.iter().for_each(|c| p.case(c)));
            }
        }
    }

    fn optional(&mut self, title: &str, e: &Option<Expr>, at: Span) {
        self.node(title, at);
        if let Some(e) = e {
            self.nest(|p| p.expr(e));
        }
    }

    fn params(&mut self, params: &[Param]) {
        for q in params {
            let star = match q.kind {
                ParamKind::Normal => "",
                ParamKind::Star => "*",
                ParamKind::DoubleStar => "**",
            };
            self.node(
                &format!("معامل {star}{}", self.typed(q.name, &q.ty)),
                q.name.span,
            );
            if let Some(d) = &q.default {
                self.nest(|p| p.part("افتراضياً", |p| p.expr(d)));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let at = e.span;
        match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => self.node(&format!("صحيح {n}"), at),
            ExprKind::Int(IntLit::Big(s)) => self.node(&format!("صحيح {s}"), at),
            ExprKind::Float(v) => self.node(&format!("عشري {v:?}"), at),
            ExprKind::Str(parts) => match parts.as_slice() {
                [] => self.node("نص \"\"", at),
                [StrPart::Text(t)] => self.node(&format!("نص {t:?}"), at),
                _ => {
                    self.node("نص مركّب", at);
                    self.nest(|p| {
                        for part in parts {
                            match part {
                                StrPart::Text(t) => p.line(&format!("جزء {t:?}")),
                                StrPart::Expr(e) => p.part("قيمة", |p| p.expr(e)),
                            }
                        }
                    });
                }
            },
            ExprKind::Bool(b) => self.node(if *b { "صح" } else { "خطأ" }, at),
            ExprKind::Null => self.node("عدم", at),
            ExprKind::Name(i) => self.node(&format!("اسم {}", self.name(*i)), at),
            ExprKind::Super => self.node("الأصل", at),
            ExprKind::Binary { op, lhs, rhs } => {
                self.pair(&format!("عملية {}", op.text()), lhs, rhs, at)
            }
            ExprKind::Logical { op, lhs, rhs } => {
                self.pair(&format!("منطق {}", op.text()), lhs, rhs, at)
            }
            ExprKind::Unary { op, expr } => {
                self.node(&format!("أحادي {}", op.text()), at);
                self.nest(|p| p.expr(expr));
            }
            ExprKind::Compare { first, rest } => {
                let ops: Vec<&str> = rest.iter().map(|(o, _)| o.text()).collect();
                self.node(&format!("مقارنة {}", ops.join(" ثم ")), at);
                self.nest(|p| {
                    p.expr(first);
                    rest.iter().for_each(|(_, e)| p.expr(e));
                });
            }
            ExprKind::Call { callee, args } => {
                self.node("استدعاء", at);
                self.nest(|p| {
                    p.expr(callee);
                    for a in args {
                        match a.kind {
                            ArgKind::Positional => p.expr(&a.value),
                            ArgKind::Named(n) => {
                                p.part(&format!("{} =", p.name(n)), |p| p.expr(&a.value))
                            }
                            ArgKind::Star => p.part("*", |p| p.expr(&a.value)),
                            ArgKind::DoubleStar => p.part("**", |p| p.expr(&a.value)),
                        }
                    }
                });
            }
            ExprKind::Attr { obj, name } => {
                self.node(&format!("خاصية {}", self.name(*name)), at);
                self.nest(|p| p.expr(obj));
            }
            ExprKind::Index { obj, index } => self.pair("فهرسة", obj, index, at),
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                self.node("شريحة", at);
                self.nest(|p| {
                    p.expr(obj);
                    for (title, e) in [("من", start), ("إلى", end), ("خطوة", step)] {
                        if let Some(e) = e {
                            p.part(title, |p| p.expr(e));
                        }
                    }
                });
            }
            ExprKind::List(items) => self.items("قائمة", items, at),
            ExprKind::Tuple(items) => self.items("صف", items, at),
            ExprKind::Dict(pairs) => {
                self.node("قاموس", at);
                self.nest(|p| {
                    for (k, v) in pairs {
                        p.part("مفتاح", |p| p.expr(k));
                        p.part("قيمة", |p| p.expr(v));
                    }
                });
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                let kind = match kind {
                    CompKind::List => "تعبير قائمة",
                    CompKind::Dict => "تعبير قاموس",
                    CompKind::Generator => "تعبير مولّد",
                };
                self.node(kind, at);
                self.nest(|p| {
                    p.expr(element);
                    if let Some(v) = value {
                        p.expr(v);
                    }
                    for c in clauses {
                        match c {
                            CompClause::For { pattern, iter } => {
                                let names = p.name_list(&pattern.names, "، ");
                                p.part(&format!("لكل «{names}» في"), |p| p.expr(iter));
                            }
                            CompClause::If(e) => p.part("إذا", |p| p.expr(e)),
                        }
                    }
                });
            }
            ExprKind::Lambda(f) => {
                self.node("دالة مجهولة", at);
                self.nest(|p| {
                    p.params(&f.params);
                    for s in &f.body.stmts {
                        if let StmtKind::Return(Some(e)) = &s.kind {
                            p.expr(e);
                        }
                    }
                });
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                self.node("تعبير شرطي", at);
                self.nest(|p| {
                    p.part("الشرط", |p| p.expr(cond));
                    p.part("عندها", |p| p.expr(then));
                    p.part("وإلا", |p| p.expr(else_));
                });
            }
            ExprKind::Yield { value, from } => {
                self.node(if *from { "أنتج من" } else { "أنتج" }, at);
                self.nest(|p| value.iter().for_each(|e| p.expr(e)));
            }
            ExprKind::Await(e) => {
                self.node("انتظر", at);
                self.nest(|p| p.expr(e));
            }
            ExprKind::Coalesce { lhs, rhs } => self.pair("بديل ؟؟", lhs, rhs, at),
            ExprKind::Safe(e) => {
                self.node("سلسلة آمنة", at);
                self.nest(|p| p.expr(e));
            }
            ExprKind::SafeAttr { obj, name } => {
                let name = self.name_list(std::slice::from_ref(name), "");
                self.node(&format!("خاصية ؟. «{name}»"), at);
                self.nest(|p| p.expr(obj));
            }
            ExprKind::Error => self.node("تعبير خاطئ", at),
        }
    }

    fn pair(&mut self, title: &str, a: &Expr, b: &Expr, at: Span) {
        self.node(title, at);
        self.nest(|p| {
            p.expr(a);
            p.expr(b);
        });
    }

    fn items(&mut self, title: &str, items: &[Expr], at: Span) {
        self.node(title, at);
        self.nest(|p| items.iter().for_each(|e| p.expr(e)));
    }
}
