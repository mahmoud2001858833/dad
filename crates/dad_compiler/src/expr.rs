//! ترجمة التعابير. كل تعبير يترك قيمة واحدة على المكدس.

use crate::assemble::Label;
use crate::func::Mark;
use crate::Compiler;
use dad_ast::*;
use dad_bytecode::arith::{floats, ints, Num};
use dad_bytecode::{ArgKind as SiteKind, ArgSite, Constant, Failure, Op};
use dad_span::Span;

pub fn binary(op: BinOp) -> Op {
    match op {
        BinOp::Add => Op::Add,
        BinOp::Sub => Op::Sub,
        BinOp::Mul => Op::Mul,
        BinOp::Div => Op::Div,
        BinOp::FloorDiv => Op::FloorDiv,
        BinOp::Rem => Op::Mod,
        BinOp::Pow => Op::Pow,
        BinOp::Union => Op::Union,
        BinOp::Intersect => Op::Intersect,
    }
}

fn compare(op: CmpOp) -> Op {
    match op {
        CmpOp::Eq => Op::Eq,
        CmpOp::NotEq => Op::NotEq,
        CmpOp::Lt => Op::Lt,
        CmpOp::Gt => Op::Gt,
        CmpOp::LtEq => Op::LtEq,
        CmpOp::GtEq => Op::GtEq,
        CmpOp::In => Op::In,
        CmpOp::NotIn => Op::NotIn,
        CmpOp::Is => Op::Is,
        CmpOp::IsNot => Op::IsNot,
    }
}

/// التعبير ينتج صح أو خطأ دائماً، فلا داعي لفحصه.
fn is_bool(e: &Expr) -> bool {
    match &e.kind {
        // مقارنة مصفوفة من بايثون تعطي مصفوفة، أما السؤال عن الوجود والهوية فلا.
        ExprKind::Compare { rest, .. } => matches!(
            rest.last(),
            Some((CmpOp::In | CmpOp::NotIn | CmpOp::Is | CmpOp::IsNot, _))
        ),
        ExprKind::Bool(_) | ExprKind::Logical { .. } => true,
        ExprKind::Unary { op, .. } => *op == UnOp::Not,
        _ => false,
    }
}

impl Compiler<'_> {
    pub fn fail(&mut self, why: Failure, at: Span) {
        self.emit(Op::Fail, why as u32, &[at]);
        // المكدس كأن التعبير حُسب، وإن كان ما بعده لا يُنفَّذ.
        self.op(Op::LoadNull, &[at]);
    }

    /// يترجم التعبير. يرجع قيمته إن كان كله ثابتاً عددياً، ليطويه من حوله.
    pub fn expr(&mut self, e: &Expr) -> Option<Num> {
        match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => {
                self.constant(Constant::Int(*n), e.span);
                return Some(Num::Int(*n));
            }
            ExprKind::Int(IntLit::Big(s)) => self.constant(Constant::Big(s.clone()), e.span),
            ExprKind::Float(v) => {
                self.constant(Constant::Float(*v), e.span);
                return Some(Num::Float(*v));
            }
            ExprKind::Bool(true) => self.op(Op::LoadTrue, &[e.span]),
            ExprKind::Bool(false) => self.op(Op::LoadFalse, &[e.span]),
            ExprKind::Null => self.op(Op::LoadNull, &[e.span]),
            ExprKind::Name(n) => self.load(n),
            ExprKind::Lambda(f) => {
                let i = self.function(f, None);
                self.emit(Op::MakeClosure, i, &[e.span]);
            }
            _ => return self.deeper(e, |c| c.compound(e)),
        }
        None
    }

    /// يحسب التداخل كما يحسبه المفسّر الشجري، ويضع خطأ مكان التعبير الأعمق من الحد.
    fn deeper(&mut self, e: &Expr, f: impl FnOnce(&mut Self) -> Option<Num>) -> Option<Num> {
        if self.f().depth >= self.max_depth {
            self.fail(Failure::TooDeep, e.span);
            return None;
        }
        self.f().depth += 1;
        let r = f(self);
        self.f().depth -= 1;
        r
    }

    /// يستبدل ما تُرجم منذ العلامة بناتجه.
    fn fold(&mut self, start: Mark, n: Num, span: Span) -> Option<Num> {
        self.rewind(start);
        self.constant(
            match n {
                Num::Int(n) => Constant::Int(n),
                Num::Float(v) => Constant::Float(v),
            },
            span,
        );
        Some(n)
    }

    fn compound(&mut self, e: &Expr) -> Option<Num> {
        match &e.kind {
            ExprKind::Str(parts) => self.string(parts, e.span),
            ExprKind::Binary { op, lhs, rhs } => {
                let start = self.mark();
                let a = self.expr(lhs);
                let b = self.expr(rhs);
                let folded = match (a, b) {
                    (Some(Num::Int(x)), Some(Num::Int(y))) => ints(*op, x, y),
                    (Some(Num::Float(x)), Some(Num::Float(y))) => floats(*op, x, y).map(Num::Float),
                    _ => None,
                };
                if let Some(n) = folded {
                    return self.fold(start, n, e.span);
                }
                self.op(binary(*op), &[lhs.span, rhs.span]);
            }
            ExprKind::Unary {
                op: UnOp::Not,
                expr,
            } => {
                self.expr(expr);
                self.op(Op::Not, &[expr.span]);
            }
            ExprKind::Unary { op, expr } => {
                let start = self.mark();
                let v = self.expr(expr);
                let negative = *op == UnOp::Neg;
                let folded = match v {
                    Some(Num::Int(n)) if negative => n.checked_neg().map(Num::Int),
                    Some(Num::Float(x)) if negative => Some(Num::Float(-x)),
                    v => v,
                };
                if let Some(n) = folded {
                    return self.fold(start, n, e.span);
                }
                self.op(
                    if negative { Op::Neg } else { Op::Pos },
                    &[expr.span, e.span],
                );
            }
            ExprKind::Logical { op, lhs, rhs } => {
                let end = self.label();
                self.expr(lhs);
                let jump = match op {
                    LogicOp::And => Op::JumpIfFalseOrPop,
                    LogicOp::Or => Op::JumpIfTrueOrPop,
                };
                self.jump(jump, end, &[lhs.span]);
                self.expr(rhs);
                if !is_bool(rhs) {
                    self.op(Op::CheckBool, &[rhs.span]);
                }
                self.place(end);
            }
            ExprKind::Compare { first, rest } => self.compare(first, rest),
            ExprKind::IfExpr { cond, then, else_ } => {
                let (other, end) = (self.label(), self.label());
                self.unless(cond, other);
                self.expr(then);
                self.jump(Op::Jump, end, &[]);
                self.place(other);
                self.expr(else_);
                self.place(end);
            }
            ExprKind::Call { callee, args } => self.call(callee, args, e.span),
            ExprKind::Super => self.fail(Failure::BareSuper, e.span),
            ExprKind::Attr { obj, name } => {
                if !self.super_attr(Op::GetSuper, obj, name) {
                    self.expr(obj);
                    self.named(Op::GetAttr, name.sym, &[name.span, obj.span]);
                }
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
                self.op(Op::GetIndex, &[obj.span, index.span]);
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                self.expr(obj);
                let step = self.bounds([start, end, step], e.span);
                self.op(Op::GetSlice, &[obj.span, step]);
            }
            ExprKind::List(items) => self.items(items, Op::BuildList, e.span),
            ExprKind::Tuple(items) => self.items(items, Op::BuildTuple, e.span),
            ExprKind::Dict(pairs) => {
                self.op(Op::BuildDict, &[e.span]);
                for (k, v) in pairs {
                    self.expr(k);
                    self.op(Op::DictKey, &[k.span]);
                    self.expr(v);
                    self.emit(Op::DictInsert, 0, &[k.span]);
                }
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                let start = match kind {
                    CompKind::Dict => Op::BuildDict,
                    CompKind::List => Op::BuildList,
                    CompKind::Generator => {
                        self.lazy(element, clauses, e.span);
                        return None;
                    }
                };
                self.op(start, &[e.span]);
                let (base, before) = (self.f().next_local, self.captured());
                let make = match value.as_deref() {
                    Some(v) => Element::Pair(element, v),
                    None => Element::Item(element),
                };
                self.clauses(clauses, &make, 0, None);
                self.clear(base, before);
            }
            ExprKind::Yield { value, from } => {
                match value {
                    Some(v) => {
                        self.expr(v);
                    }
                    None => self.op(Op::LoadNull, &[e.span]),
                }
                if *from {
                    let at = value.as_ref().map_or(e.span, |v| v.span);
                    self.op(Op::GetSource, &[at]);
                    self.delegate(at);
                } else {
                    self.op(Op::Yield, &[e.span]);
                }
            }
            ExprKind::Await(inner) => {
                self.expr(inner);
                self.wait(inner.span);
            }
            ExprKind::Coalesce { lhs, rhs } => {
                let end = self.label();
                self.expr(lhs);
                self.jump(Op::JumpIfValueOrPop, end, &[lhs.span]);
                self.expr(rhs);
                self.place(end);
            }
            ExprKind::Safe(chain) => {
                let end = self.label();
                self.f().safe.push(end);
                self.expr(chain);
                self.f().safe.pop();
                self.place(end);
            }
            ExprKind::SafeAttr { obj, name } => {
                self.guarded(obj);
                self.named(Op::GetAttr, name.sym, &[name.span, obj.span]);
            }
            _ => self.op(Op::LoadNull, &[e.span]),
        }
        None
    }

    /// الكائن الذي قبل `؟.`: إن كان عدماً فهو ناتج السلسلة كلها. لا شيء من السلسلة تحته على المكدس.
    fn guarded(&mut self, obj: &Expr) {
        self.expr(obj);
        if let Some(end) = self.f().safe.last().copied() {
            self.jump(Op::JumpIfNull, end, &[obj.span]);
        }
    }

    fn items(&mut self, items: &[Expr], op: Op, span: Span) {
        items.iter().for_each(|e| {
            self.expr(e);
        });
        self.emit(op, items.len() as u32, &[span]);
    }

    fn string(&mut self, parts: &[StrPart], span: Span) {
        if let [] | [StrPart::Text(_)] = parts {
            let text = match parts.first() {
                Some(StrPart::Text(t)) => t.clone(),
                _ => String::new(),
            };
            return self.constant(Constant::Str(text), span);
        }
        for p in parts {
            match p {
                StrPart::Text(t) => self.constant(Constant::Str(t.clone()), span),
                StrPart::Expr(e) => {
                    self.expr(e);
                    self.op(Op::Show, &[e.span]);
                }
            }
        }
        self.emit(Op::BuildString, parts.len() as u32, &[span]);
    }

    /// أ < ب < ج: كل طرف يُحسب مرة، ولا يُحسب ما بعد أول مقارنة خاطئة.
    fn compare(&mut self, first: &Expr, rest: &[(CmpOp, Expr)]) {
        self.expr(first);
        let mut left = first.span;
        if let [(op, right)] = rest {
            self.expr(right);
            return self.op(compare(*op), &[left, right.span]);
        }
        let (stop, end) = (self.label(), self.label());
        for (i, (op, right)) in rest.iter().enumerate() {
            let at = [left, right.span];
            self.expr(right);
            if i + 1 == rest.len() {
                self.op(compare(*op), &at);
                break;
            }
            self.op(Op::Dup, &[]);
            self.op(Op::RotThree, &[]);
            self.op(compare(*op), &at);
            self.jump(Op::JumpIfFalse, stop, &at);
            left = right.span;
        }
        self.jump(Op::Jump, end, &[]);
        self.place(stop);
        self.op(Op::Pop, &[]);
        self.op(Op::LoadFalse, &[]);
        self.place(end);
    }

    /// يقفز إلى `to` إن كان الشرط خطأ. «و» و«أو» و«ليس» تصبح قفزات بلا قيم وسيطة.
    pub fn unless(&mut self, cond: &Expr, to: Label) {
        self.branch(cond, to, false);
    }

    /// يقفز إلى `to` إن كان الشرط صح.
    pub fn when(&mut self, cond: &Expr, to: Label) {
        self.branch(cond, to, true);
    }

    fn branch(&mut self, cond: &Expr, to: Label, on: bool) {
        match &cond.kind {
            ExprKind::Logical { op, lhs, rhs } => {
                self.deeper_branch(cond, |c| {
                    // «و» تُحسم بأول خطأ، و«أو» بأول صح.
                    if (*op == LogicOp::And) == on {
                        let skip = c.label();
                        c.branch(lhs, skip, !on);
                        c.branch(rhs, to, on);
                        c.place(skip);
                    } else {
                        c.branch(lhs, to, on);
                        c.branch(rhs, to, on);
                    }
                });
            }
            ExprKind::Unary {
                op: UnOp::Not,
                expr,
            } => self.deeper_branch(cond, |c| c.branch(expr, to, !on)),
            _ => {
                self.expr(cond);
                let op = if on { Op::JumpIfTrue } else { Op::JumpIfFalse };
                self.jump(op, to, &[cond.span]);
            }
        }
    }

    fn deeper_branch(&mut self, e: &Expr, f: impl FnOnce(&mut Self)) {
        if self.f().depth >= self.max_depth {
            self.fail(Failure::TooDeep, e.span);
            return self.op(Op::Pop, &[]);
        }
        self.f().depth += 1;
        f(self);
        self.f().depth -= 1;
    }

    /// حدود التقطيع الثلاثة، والغائب منها عدم. يرجع مكان الخطوة لرسالة الخطأ.
    pub fn bounds(&mut self, parts: [&Option<Box<Expr>>; 3], whole: Span) -> Span {
        for e in parts {
            match e {
                Some(e) => {
                    self.expr(e);
                    self.op(Op::CheckBound, &[e.span]);
                }
                None => self.op(Op::LoadNull, &[]),
            }
        }
        parts[2].as_ref().map_or(whole, |e| e.span)
    }

    // ───── «الأصل» ─────

    /// `الأصل().س`. يرجع خطأ إن كان `obj` شيئاً آخر.
    fn super_attr(&mut self, op: Op, obj: &Expr, name: &Ident) -> bool {
        let why = match &obj.kind {
            ExprKind::Super => Some(Failure::BareSuper),
            ExprKind::Call { callee, args } if callee.kind == ExprKind::Super => {
                (!args.is_empty()).then_some(Failure::SuperArgs)
            }
            _ => return false,
        };
        if let Some(why) = why {
            self.fail(why, obj.span);
            if op == Op::GetSuperMethod {
                self.op(Op::LoadNull, &[]);
            }
            return true;
        }
        match self.f().this {
            Some(slot) => self.emit(Op::LoadParam, slot, &[obj.span]),
            None => self.op(Op::LoadUnset, &[obj.span]),
        }
        self.named(op, name.sym, &[name.span, obj.span]);
        true
    }

    // ───── الاستدعاء ─────

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) {
        // الدالة الملحقة تُستدعى مباشرة بلا إنشاء دالة مربوطة.
        let method = match &callee.kind {
            ExprKind::Super => return self.fail(Failure::BareSuper, callee.span),
            ExprKind::Attr { obj, name } => {
                if !self.super_attr(Op::GetSuperMethod, obj, name) {
                    self.expr(obj);
                    self.named(Op::GetMethod, name.sym, &[name.span, obj.span]);
                }
                true
            }
            ExprKind::SafeAttr { obj, name } => {
                self.guarded(obj);
                self.named(Op::GetMethod, name.sym, &[name.span, obj.span]);
                true
            }
            _ => {
                self.expr(callee);
                false
            }
        };
        let plain = args.iter().all(|a| a.kind == ArgKind::Positional);
        if !plain && !method {
            self.op(Op::LoadUnset, &[]);
        }
        let mut sites = Vec::with_capacity(args.len());
        for a in args {
            self.expr(&a.value);
            let mut at = a.value.span;
            let kind = match a.kind {
                ArgKind::Positional => SiteKind::Positional,
                ArgKind::Named(n) => {
                    at = n.span;
                    SiteKind::Named(n.sym)
                }
                ArgKind::Star => {
                    self.op(Op::SpreadList, &[at]);
                    SiteKind::Star
                }
                ArgKind::DoubleStar => {
                    self.op(Op::SpreadDict, &[at]);
                    SiteKind::DoubleStar
                }
            };
            sites.push(ArgSite { kind, span: at });
        }
        let site = self.f().site(span, callee.span, sites);
        let op = match (plain, method) {
            (true, false) => Op::Call,
            (true, true) => Op::CallMethod,
            (false, _) => Op::CallKw,
        };
        self.emit(op, site, &[span]);
    }

    // ───── الاستيعاب ─────

    /// `next` علامة الدورة التالية للحلقة المحيطة، و`inside` عدد المكررات فوق المجموعة.
    fn clauses(
        &mut self,
        clauses: &[CompClause],
        make: &Element<'_>,
        inside: u32,
        next: Option<Label>,
    ) {
        match clauses.split_first() {
            None => {
                let (Element::Item(e) | Element::Pair(e, _) | Element::Yield(e)) = make;
                self.expr(e);
                let at = [e.span];
                match make {
                    Element::Pair(_, v) => {
                        self.op(Op::DictKey, &at);
                        self.expr(v);
                        self.emit(Op::DictInsert, inside, &at);
                    }
                    Element::Item(_) => self.emit(Op::ListAppend, inside, &at),
                    Element::Yield(_) => {
                        self.op(Op::Yield, &at);
                        self.op(Op::Pop, &[]);
                    }
                }
            }
            Some((CompClause::If(cond), rest)) => {
                let skip = next.unwrap_or_else(|| self.label());
                self.unless(cond, skip);
                self.clauses(rest, make, inside, Some(skip));
                if next.is_none() {
                    self.place(skip);
                }
            }
            Some((CompClause::For { pattern, iter }, rest)) => {
                self.expr(iter);
                self.each(pattern, iter.span, rest, make, inside);
            }
        }
    }

    /// حلقة على القيمة التي على القمة.
    pub fn each(
        &mut self,
        pattern: &Pattern,
        at: Span,
        rest: &[CompClause],
        make: &Element<'_>,
        inside: u32,
    ) {
        self.op(Op::GetIter, &[at]);
        let (base, before) = (self.f().next_local, self.captured());
        let top = self.here();
        let (step, end) = (self.label(), self.label());
        self.jump(Op::ForIter, end, &[at]);
        let count = pattern.names.len() as u32;
        self.open(count);
        self.unpack(pattern, at);
        self.clauses(rest, make, inside + 1, Some(step));
        self.close(count);
        self.place(step);
        if self.captured_since(before, base) {
            self.emit(Op::CloseUpvalue, base, &[]);
        }
        self.jump(Op::Loop, top, &[at]);
        self.place(end);
        self.op(Op::EndIter, &[]);
    }
}

/// ما نفعله في كل دورة.
pub enum Element<'a> {
    Item(&'a Expr),
    Pair(&'a Expr, &'a Expr),
    Yield(&'a Expr),
}
