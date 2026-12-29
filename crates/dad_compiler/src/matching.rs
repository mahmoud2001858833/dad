//! «طابق»: القيمة وأجزاؤها في خانات مخفية، وكل فحص يقفز عند فشله إلى الحالة التالية.
//!
//! لا يبقى على المكدس شيء بين فحص وآخر، فالقفز من أي عمق في النمط لا يحتاج تنظيفاً. والمقارنة
//! بثابت أربع تعليمات تنفذها الآلة معاً إن كانت القيمة عدداً صغيراً.

use crate::assemble::Label;
use crate::Compiler;
use dad_ast::*;
use dad_bytecode::Op;
use dad_span::Span;

impl Compiler<'_> {
    pub fn match_stmt(&mut self, subject: &Expr, cases: &[Case]) {
        let (first, before) = (self.f().next_local, self.captured());
        self.expr(subject);
        let slot = self.hidden();
        self.emit(Op::StoreLocal, slot, &[subject.span]);
        let end = self.label();
        for c in cases {
            let base = self.f().next_local;
            let next = self.label();
            self.open(c.body.slots);
            self.pattern(&c.pattern, slot, next);
            if let Some(g) = &c.guard {
                self.unless(g, next);
            }
            self.stmts(&c.body.stmts);
            self.close(c.body.slots);
            // فشل النمط بعد أن التقط: تُفرَّغ خاناته أيضاً، فلا تراها الحالة التالية.
            let captured = self.captured_since(before, base);
            if captured {
                self.emit(Op::CloseUpvalue, base, &[]);
            }
            self.jump(Op::Jump, end, &[]);
            self.place(next);
            self.f().next_local = base;
            if captured {
                self.emit(Op::CloseUpvalue, base, &[]);
            } else if !matches!(c.pattern.kind, CaseKind::Value(_)) {
                self.emit(Op::ClearLocals, base, &[]);
            }
        }
        let whole = |c: &Case| c.guard.is_none() && c.pattern.always();
        if !cases.iter().any(whole) {
            self.emit(Op::LoadLocal, slot, &[subject.span]);
            self.op(Op::MatchFail, &[subject.span]);
        }
        self.place(end);
        self.f().next_local = first;
        self.emit(Op::ClearLocals, first, &[]);
    }

    /// خانة ليس لها اسم، فلا تدخل في حساب عمق الأسماء.
    fn hidden(&mut self) -> u32 {
        let slot = self.f().next_local;
        self.open(1);
        self.f().scopes.pop();
        slot
    }

    /// يفحص القيمة التي في الخانة `slot`، ويقفز إلى `fail` إن لم تطابق.
    fn pattern(&mut self, p: &CasePattern, slot: u32, fail: Label) {
        let at = p.span;
        match &p.kind {
            CaseKind::Any => {}
            CaseKind::Capture(n) => {
                self.emit(Op::LoadLocal, slot, &[at]);
                self.store(n);
            }
            CaseKind::Value(e) => {
                self.emit(Op::LoadLocal, slot, &[at]);
                self.expr(e);
                // صح وخطأ وعدم قيم وحيدة، ولا يُسأل عنها عامل == في صنف المستخدم.
                let same = matches!(e.kind, ExprKind::Bool(_) | ExprKind::Null);
                self.op(if same { Op::Is } else { Op::Eq }, &[at, e.span]);
                self.jump(Op::JumpIfFalse, fail, &[at]);
            }
            CaseKind::List { items, star } => self.list_case(items, *star, at, slot, fail),
            CaseKind::Dict { pairs, rest } => {
                self.emit(Op::LoadLocal, slot, &[at]);
                self.op(Op::MatchDict, &[at]);
                self.jump(Op::JumpIfFalse, fail, &[at]);
                for (k, p) in pairs {
                    self.emit(Op::LoadLocal, slot, &[at]);
                    self.expr(k);
                    self.op(Op::MatchKey, &[at, k.span]);
                    self.part(p, fail);
                }
                if let Some(n) = rest {
                    self.emit(Op::LoadLocal, slot, &[at]);
                    pairs.iter().for_each(|(k, _)| {
                        self.expr(k);
                    });
                    self.emit(Op::MatchRest, pairs.len() as u32, &[at]);
                    self.store(n);
                }
            }
            CaseKind::Class {
                class,
                positional,
                named,
            } => {
                self.emit(Op::LoadLocal, slot, &[at]);
                self.expr(class);
                self.op(Op::MatchClass, &[class.span]);
                self.jump(Op::JumpIfFalse, fail, &[at]);
                for (i, p) in positional.iter().enumerate() {
                    self.emit(Op::LoadLocal, slot, &[at]);
                    self.expr(class);
                    self.emit(Op::MatchPosition, i as u32, &[p.span, class.span]);
                    self.part(p, fail);
                }
                for (n, p) in named {
                    self.emit(Op::LoadLocal, slot, &[at]);
                    self.named(Op::MatchAttr, n.sym, &[n.span]);
                    self.part(p, fail);
                }
            }
            CaseKind::Or(all) => {
                let done = self.label();
                for (i, p) in all.iter().enumerate() {
                    if i + 1 == all.len() {
                        self.pattern(p, slot, fail);
                    } else {
                        let next = self.label();
                        self.pattern(p, slot, next);
                        self.jump(Op::Jump, done, &[]);
                        self.place(next);
                    }
                }
                self.place(done);
            }
        }
    }

    /// على القمة جزء من القيمة، أو فراغ إن لم يوجد.
    fn part(&mut self, p: &CasePattern, fail: Label) {
        let slot = self.hidden();
        self.emit(Op::StoreLocal, slot, &[p.span]);
        self.emit(Op::LoadParam, slot, &[p.span]);
        let found = self.label();
        self.jump(Op::JumpIfSet, found, &[]);
        self.jump(Op::Jump, fail, &[]);
        self.place(found);
        self.pattern(p, slot, fail);
    }

    fn list_case(
        &mut self,
        items: &[CasePattern],
        star: Option<usize>,
        at: Span,
        slot: u32,
        fail: Label,
    ) {
        let fixed = items.len() as u32 - u32::from(star.is_some());
        self.emit(Op::LoadLocal, slot, &[at]);
        self.emit(Op::MatchLen, fixed | u32::from(star.is_some()) << 16, &[at]);
        self.jump(Op::JumpIfFalse, fail, &[at]);
        if items.iter().all(|p| p.kind == CaseKind::Any) {
            return;
        }
        let split = items.len() as u32 | star.map_or(0, |i| i as u32 + 1) << 16;
        self.emit(Op::LoadLocal, slot, &[at]);
        self.emit(Op::MatchSplit, split, &[at]);
        let slots: Vec<u32> = items.iter().map(|_| self.hidden()).collect();
        for s in &slots {
            self.emit(Op::StoreLocal, *s, &[at]);
        }
        for (p, s) in items.iter().zip(slots) {
            self.pattern(p, s, fail);
        }
    }
}
