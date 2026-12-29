//! نوع كل تعبير.

use crate::classes::Member;
use crate::ty::Ty;
use crate::{library, Checker, Key};
use dad_ast::*;
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_span::Span;

impl Checker<'_> {
    pub(crate) fn expr(&mut self, e: &Expr) -> Ty {
        self.expr_as(e, &Ty::Any)
    }

    /// يحسب النوع، ويبلغ إن لم يصلح في مكانه. يرجع ما نعرفه عن القيمة بعد ذلك.
    pub(crate) fn expect(&mut self, e: &Expr, want: &Ty, place: &str) -> Ty {
        let got = self.expr_as(e, want);
        if self.fits(&got, want) {
            return got;
        }
        let (g, w) = (self.show(&got), self.show(want));
        let mut d = Diagnostic::error(ErrorCode::WRONG_TYPE, format!("«{g}» ليس «{w}»"))
            .label(e.span, format!("{place} نوعه {w}"));
        if let Ty::Union(all) = &got {
            let rest = all.iter().filter(|t| **t != Ty::Null).cloned();
            if all.contains(&Ty::Null) && self.fits(&Ty::union(rest), want) {
                d = d.help("القيمة قد تكون عدم. افحصها أولاً: إذا القيمة هو ليس عدم");
            }
        }
        if let Ty::Task(inner) = &got {
            if self.fits(inner, want) {
                d = d.help("أضف «انتظر» قبل الاستدعاء");
            }
        }
        if got == Ty::Null && !want.parts().contains(&Ty::Null) {
            d = d.help(format!("إن كان «عدم» مقبولاً هنا فاكتب النوع: اختياري[{w}]"));
        }
        self.emit(d);
        want.clone()
    }

    /// `want` ما نتوقعه في هذا المكان. يفيد في القوائم المكتوبة: [١، ٢] تصلح قائمة[عشري].
    fn expr_as(&mut self, e: &Expr, want: &Ty) -> Ty {
        let ty = self.type_of(e, want);
        if self.seen.is_some() {
            let known = ty.clone();
            self.see(|s| s.exprs.push((e.span, known)));
        }
        ty
    }

    fn type_of(&mut self, e: &Expr, want: &Ty) -> Ty {
        match &e.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Float(_) => Ty::Float,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Null => Ty::Null,
            ExprKind::Str(parts) => {
                for p in parts {
                    if let StrPart::Expr(e) = p {
                        self.expr(e);
                    }
                }
                Ty::Str
            }
            ExprKind::Name(n) => match self.var(n.sym).cloned() {
                Some(v) => self.var_type(&v),
                None => match self.error_ids.get(self.plain(n.sym)) {
                    Some(id) => Ty::Class(*id),
                    None => Ty::Any,
                },
            },
            ExprKind::Super => Ty::Any,
            ExprKind::Binary { op, lhs, rhs } => {
                let (a, b) = (self.expr(lhs), self.expr(rhs));
                self.binary(*op, &a, &b, e.span)
            }
            ExprKind::Unary { op, expr } => {
                let t = self.expr(expr);
                match op {
                    UnOp::Not => {
                        self.must_be_bool(&t, expr.span, "ليس");
                        Ty::Bool
                    }
                    UnOp::Neg | UnOp::Pos => {
                        let bad = |t: &Ty| !(t.is_open() || t.is_number() || is_object(t));
                        if t.parts().iter().any(bad) {
                            let shown = self.show(&t);
                            let m = format!("«{}» قبل {shown} لا معنى له", op.text());
                            self.error(ErrorCode::BAD_OPERANDS, m, expr.span, "يحتاج عدداً");
                            return Ty::Any;
                        }
                        if is_object(&t) {
                            Ty::Any
                        } else {
                            t
                        }
                    }
                }
            }
            ExprKind::Logical { op, lhs, rhs } => {
                let a = self.expr(lhs);
                self.must_be_bool(&a, lhs.span, op.text());
                let before = self.narrowed.clone();
                self.assume(lhs, *op == LogicOp::And);
                let b = self.expr(rhs);
                self.must_be_bool(&b, rhs.span, op.text());
                self.narrowed = before;
                Ty::Bool
            }
            ExprKind::Compare { first, rest } => {
                let mut left = self.expr(first);
                let mut left_span = first.span;
                for (op, right) in rest {
                    let t = self.expr(right);
                    self.compare(*op, &left, &t, left_span.to(right.span));
                    (left, left_span) = (t, right.span);
                }
                Ty::Bool
            }
            ExprKind::Call { callee, args } => self.call(callee, args, e.span),
            ExprKind::Attr { obj, name } => {
                let on = self.expr(obj);
                self.see_super(obj, *name);
                self.attr(&on, *name, obj.span)
            }
            ExprKind::Index { obj, index } => {
                let (on, i) = (self.expr(obj), self.expr(index));
                self.index(&on, &i, obj, index)
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                let on = self.expr(obj);
                for e in [start, end, step].into_iter().flatten() {
                    self.expect(e, &Ty::Union(vec![Ty::Int, Ty::Null]), "حد الشريحة");
                }
                match on {
                    Ty::List(_) | Ty::Str | Ty::Bytes => on,
                    Ty::Tuple(_) => Ty::Tuple(None),
                    _ => Ty::Any,
                }
            }
            ExprKind::List(all) => {
                let item = match want {
                    Ty::List(t) => (**t).clone(),
                    _ => Ty::Any,
                };
                Ty::list(self.items(all, &item))
            }
            ExprKind::Tuple(all) => {
                let wanted = match want {
                    Ty::Tuple(Some(w)) if w.len() == all.len() => w.clone(),
                    _ => vec![Ty::Any; all.len()],
                };
                let types = all.iter().zip(&wanted).map(|(e, w)| self.literal(e, w));
                Ty::Tuple(Some(types.collect()))
            }
            ExprKind::Dict(all) => {
                let (k, v) = match want {
                    Ty::Dict(k, v) => ((**k).clone(), (**v).clone()),
                    _ => (Ty::Any, Ty::Any),
                };
                let (keys, values): (Vec<_>, Vec<_>) =
                    all.iter().map(|(k, v)| (k.clone(), v.clone())).unzip();
                let keys = self.items(&keys, &k);
                Ty::Dict(Box::new(keys), Box::new(self.items(&values, &v)))
            }
            ExprKind::Comp {
                kind,
                element,
                value,
                clauses,
            } => {
                self.scopes.push(Default::default());
                let before = self.narrowed.clone();
                for c in clauses {
                    match c {
                        CompClause::For { pattern, iter } => self.loop_names(pattern, iter),
                        CompClause::If(cond) => {
                            let t = self.expr(cond);
                            self.must_be_bool(&t, cond.span, "إذا");
                            self.assume(cond, true);
                        }
                    }
                }
                let (first, second) = match want {
                    Ty::List(t) | Ty::Iter(t) => ((**t).clone(), Ty::Any),
                    Ty::Dict(k, v) => ((**k).clone(), (**v).clone()),
                    _ => (Ty::Any, Ty::Any),
                };
                let one = self.literal(element, &first);
                let two = value.as_ref().map(|v| self.literal(v, &second));
                self.narrowed = before;
                self.scopes.pop();
                match (kind, two) {
                    (CompKind::List, _) => Ty::list(one),
                    (CompKind::Generator, _) => Ty::iter(one),
                    (CompKind::Dict, two) => {
                        Ty::Dict(Box::new(one), Box::new(two.unwrap_or(Ty::Any)))
                    }
                }
            }
            ExprKind::Lambda(f) => {
                self.function(f, None);
                self.func_type(f, false)
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                let t = self.expr(cond);
                self.must_be_bool(&t, cond.span, "إذا");
                let before = self.narrowed.clone();
                self.assume(cond, true);
                let a = self.literal(then, want);
                self.narrowed.clone_from(&before);
                self.assume(cond, false);
                let b = self.literal(else_, want);
                self.narrowed = before;
                match want {
                    Ty::Any => a.join(b),
                    _ => Ty::union([a, b]),
                }
            }
            ExprKind::Yield { value, .. } => {
                value.iter().for_each(|e| {
                    self.expr(e);
                });
                Ty::Any
            }
            ExprKind::Await(inner) => {
                let t = self.expr(inner);
                match t {
                    Ty::Task(t) => *t,
                    Ty::Unknown => Ty::Unknown,
                    Ty::Null
                    | Ty::Bool
                    | Ty::Int
                    | Ty::Float
                    | Ty::Str
                    | Ty::Bytes
                    | Ty::Range
                    | Ty::List(_)
                    | Ty::Set(_)
                    | Ty::Dict(..)
                    | Ty::Tuple(_) => {
                        let m = format!("لا يمكن انتظار {}", self.show(&t));
                        let label = "«انتظر» تأخذ عملية أو مهمة";
                        self.error(ErrorCode::BAD_OPERANDS, m, inner.span, label);
                        Ty::Any
                    }
                    _ => Ty::Any,
                }
            }
            ExprKind::Coalesce { lhs, rhs } => {
                let a = self.expr_as(lhs, want);
                let b = self.literal(rhs, want);
                let known = a.parts().iter().filter(|t| **t != Ty::Null).cloned();
                match a.is_open() {
                    true => Ty::Any,
                    false => Ty::union(known.chain([b])),
                }
            }
            ExprKind::Safe(chain) => {
                self.expr(chain);
                Ty::Any
            }
            // قد يكون «عدماً»، وهذا ما كُتبت «؟.» من أجله، فلا نحكم على الخاصية.
            ExprKind::SafeAttr { obj, .. } => {
                self.expr(obj);
                Ty::Any
            }
            ExprKind::Error => Ty::Any,
        }
    }

    /// نوع جزء من قيمة مكتوبة. إن صلح في مكانه أخذ نوع المكان: الـ ١ في قائمة[عشري] عشري.
    fn literal(&mut self, e: &Expr, want: &Ty) -> Ty {
        let got = self.expr_as(e, want);
        match !want.is_open() && !got.is_open() && self.fits(&got, want) {
            true => want.clone(),
            false => got,
        }
    }

    fn items(&mut self, all: &[Expr], want: &Ty) -> Ty {
        let types: Vec<_> = all.iter().map(|e| self.literal(e, want)).collect();
        match want.is_open() {
            true => types.into_iter().fold(Ty::Unknown, Ty::join),
            false => Ty::union(types),
        }
    }

    /// أسماء «لكل» وقيمها.
    pub(crate) fn loop_names(&mut self, pattern: &Pattern, iter: &Expr) {
        let t = self.expr(iter);
        let item = match t.item() {
            Some(t) => t,
            None => {
                let shown = self.show(&t);
                let m = format!("لا يمكن المرور على {shown} بـ «لكل»");
                self.error(ErrorCode::BAD_OPERANDS, m, iter.span, "ليس فيه عناصر");
                Ty::Any
            }
        };
        self.unpack(pattern, item);
    }

    pub(crate) fn unpack(&mut self, pattern: &Pattern, value: Ty) {
        if let [one] = pattern.names[..] {
            return self.declare_as(one, value);
        }
        let parts = match value {
            Ty::Tuple(Some(all)) if all.len() == pattern.names.len() => all,
            Ty::Unknown => vec![Ty::Unknown; pattern.names.len()],
            t => vec![t.item().unwrap_or(Ty::Any); pattern.names.len()],
        };
        for (n, t) in pattern.names.iter().zip(parts) {
            self.declare_as(*n, t);
        }
    }

    // ───── العوامل ─────

    pub(crate) fn must_be_bool(&mut self, t: &Ty, at: Span, word: &str) {
        if self.fits(t, &Ty::Bool) {
            return;
        }
        let m = format!("«{word}» تحتاج صح أو خطأ، وهذا {}", self.show(t));
        self.emit(
            Diagnostic::error(ErrorCode::BAD_OPERANDS, m)
                .label(at, "ليس قيمة منطقية")
                .help("اكتب السؤال كاملاً، مثل: طول(القائمة) > ٠ أو القيمة هو ليس عدم"),
        );
    }

    pub(crate) fn binary(&mut self, op: BinOp, a: &Ty, b: &Ty, at: Span) -> Ty {
        let mut out = Ty::Unknown;
        for x in a.parts() {
            for y in b.parts() {
                let Some(t) = operate(op, x, y) else {
                    let (x, y) = (self.show(a), self.show(b));
                    let m = format!("العملية {} لا تعمل بين {x} و{y}", op.text());
                    let mut d = Diagnostic::error(ErrorCode::BAD_OPERANDS, m)
                        .label(at, "هذا سيفشل عند التشغيل");
                    if op == BinOp::Add && (*a == Ty::Str) != (*b == Ty::Str) {
                        d = d.help("لوضع قيمة داخل نص: \"العمر {العمر}\"");
                    }
                    self.emit(d);
                    return Ty::Any;
                };
                out = out.join(t);
            }
        }
        out
    }

    fn compare(&mut self, op: CmpOp, a: &Ty, b: &Ty, at: Span) {
        let bad = match op {
            CmpOp::In | CmpOp::NotIn => b.item().is_none(),
            CmpOp::Lt | CmpOp::Gt | CmpOp::LtEq | CmpOp::GtEq => {
                let ordered = |x: &Ty, y: &Ty| match (x, y) {
                    (x, y) if x.is_open() || y.is_open() || is_object(x) || is_object(y) => true,
                    (x, y) if x.is_number() && y.is_number() => true,
                    (Ty::Str, Ty::Str)
                    | (Ty::Bytes, Ty::Bytes)
                    | (Ty::List(_), Ty::List(_))
                    | (Ty::Tuple(_), Ty::Tuple(_)) => true,
                    // مجموعة فرعية من أخرى، ونترك الحكم للتنفيذ.
                    (Ty::Set(_), Ty::Set(_)) => true,
                    _ => false,
                };
                let pairs = a.parts().iter();
                let mut pairs = pairs.flat_map(|x| b.parts().iter().map(move |y| (x, y)));
                pairs.any(|(x, y)| !ordered(x, y))
            }
            _ => false,
        };
        if bad {
            let (x, y) = (self.show(a), self.show(b));
            let m = format!("المقارنة {} لا تعمل بين {x} و{y}", op.text());
            self.error(ErrorCode::BAD_OPERANDS, m, at, "هذا سيفشل عند التشغيل");
        }
    }

    fn index(&mut self, on: &Ty, i: &Ty, obj: &Expr, index: &Expr) -> Ty {
        let mut out = Ty::Unknown;
        for t in on.parts() {
            let (item, want) = match t {
                Ty::List(t) => ((**t).clone(), Ty::Int),
                Ty::Str => (Ty::Str, Ty::Int),
                Ty::Bytes | Ty::Range => (Ty::Int, Ty::Int),
                Ty::Tuple(all) => {
                    let known = match (all, &index.kind) {
                        (Some(all), ExprKind::Int(IntLit::Small(n))) => {
                            usize::try_from(*n).ok().and_then(|n| all.get(n)).cloned()
                        }
                        _ => None,
                    };
                    (known.unwrap_or(Ty::Any), Ty::Int)
                }
                Ty::Dict(_, v) => ((**v).clone(), Ty::Any),
                Ty::Null
                | Ty::Bool
                | Ty::Int
                | Ty::Float
                | Ty::Func(_)
                | Ty::Set(_)
                | Ty::Task(_)
                | Ty::Iter(_) => {
                    let shown = self.show(on);
                    let m = format!("لا يمكن أخذ عنصر من {shown} بالقوسين []");
                    self.error(ErrorCode::BAD_OPERANDS, m, obj.span, "ليس فيه عناصر مرقمة");
                    return Ty::Any;
                }
                Ty::Unknown => (Ty::Unknown, Ty::Any),
                _ => (Ty::Any, Ty::Any),
            };
            if !self.fits(i, &want) {
                let (x, y) = (self.show(on), self.show(i));
                let m = format!("عناصر {x} مرقمة بأعداد، وهذا {y}");
                self.error(
                    ErrorCode::BAD_OPERANDS,
                    m,
                    index.span,
                    "يجب أن يكون عدداً صحيحاً",
                );
                return item;
            }
            out = out.join(item);
        }
        out
    }

    // ───── ما بعد النقطة ─────

    pub(crate) fn attr(&mut self, on: &Ty, name: Ident, obj: Span) -> Ty {
        self.see(|s| s.attrs.push((name, on.clone())));
        let mut out = Ty::Unknown;
        for t in on.parts() {
            let found = match t {
                Ty::Unknown => Some(Ty::Unknown),
                Ty::Object(id) => match self.member(*id, name.sym) {
                    Some(Member::Method(t) | Member::Value(t)) => Some(t),
                    None if self.is_open_class(*id) => {
                        Some(self.field(*id, name.sym).unwrap_or(Ty::Any))
                    }
                    None => self.field(*id, name.sym),
                },
                Ty::Class(id) => match self.member(*id, name.sym) {
                    // الدالة من الصنف نفسه تأخذ الكائن معاملاً أول.
                    Some(Member::Method(_)) => Some(Ty::Any),
                    Some(Member::Value(t)) => Some(t),
                    None if self.is_open_class(*id) => Some(Ty::Any),
                    None => self.field(*id, name.sym).map(|_| Ty::Any),
                },
                Ty::Module(id) => {
                    let module = &self.cx.modules[id.0 as usize];
                    let all = module.exports.as_ref();
                    if all.is_some_and(|all| !all.contains(&name.sym)) {
                        self.not_exported(*id, name);
                        return Ty::Any;
                    }
                    Some(self.member_of(*id, name.sym))
                }
                Ty::Null => None,
                Ty::Str
                | Ty::Bytes
                | Ty::List(_)
                | Ty::Dict(..)
                | Ty::Set(_)
                | Ty::Tuple(_)
                | Ty::Int
                | Ty::Float
                | Ty::Bool
                | Ty::Range => {
                    let plain = self.plain(name.sym);
                    let (ty, _) = method_owner(t);
                    let known = self.cx.methods.iter().find(|m| m.ty == ty);
                    let has = known.is_none_or(|m| m.names.iter().any(|n| n == plain));
                    has.then_some(Ty::Any)
                }
                _ => Some(Ty::Any),
            };
            let Some(found) = found else {
                self.no_member(on, t, name, obj);
                return Ty::Any;
            };
            out = out.join(found);
        }
        out
    }

    /// الوحدة لا تُضاف إليها أسماء من خارجها، فما ليس في قائمتها لن يوجد عند التشغيل.
    fn not_exported(&mut self, id: ModuleId, name: Ident) {
        let module = &self.cx.modules[id.0 as usize];
        let all = module.exports.as_deref().unwrap_or_default();
        let shown = self.text(name);
        let m = format!("الوحدة «{}» ليس فيها «{shown}»", module.name);
        let d = Diagnostic::error(ErrorCode::NAME_NOT_EXPORTED, m)
            .label(name.span, "اسم غير موجود فيها");
        let options = all.iter().map(|s| self.plain(*s));
        self.emit(match closest(self.plain(name.sym), options) {
            Some(best) => {
                let best = self.cx.names.find(best);
                let best = best.map_or(shown, |s| self.cx.names.shown(s));
                d.help(format!("هل تقصد «{best}»؟")).fix(
                    format!("استبدل بـ «{best}»"),
                    name.span,
                    best,
                )
            }
            None if all.is_empty() => d,
            None => {
                let first = all.iter().take(8).map(|s| self.cx.names.shown(*s));
                d.help(format!("فيها: {}", first.collect::<Vec<_>>().join("، ")))
            }
        });
    }

    fn no_member(&mut self, on: &Ty, part: &Ty, name: Ident, obj: Span) {
        let shown = self.text(name).to_owned();
        let owner = self.show(on);
        let d = Diagnostic::error(ErrorCode::NO_MEMBER, format!("لا يوجد «{shown}» في {owner}"));
        self.emit(match part {
            Ty::Null if on != part => d.label(obj, "قد يكون عدم هنا").help(format!(
                "افحصه أولاً: إذا القيمة هو ليس عدم، أو اكتب: القيمة؟.{shown}"
            )),
            _ => d.label(name.span, "اسم غير موجود فيه"),
        });
    }

    pub(crate) fn new_field(&mut self, on: &Ty, name: Ident) {
        let shown = self.text(name).to_owned();
        let owner = self.show(on);
        let m = format!("«{owner}» ليس فيه حقل اسمه «{shown}»");
        let mut d = Diagnostic::error(ErrorCode::NO_MEMBER, m)
            .label(name.span, "هذا الإسناد يضيف حقلاً جديداً من خارج الصنف");
        let Ty::Object(id) = on else { return };
        let line = self.line(*id);
        let known = line.iter().flat_map(|c| self.classes[*c].fields.iter());
        let near = closest(self.plain(name.sym), known.map(|s| self.plain(*s)));
        let near = near.and_then(|n| self.cx.names.find(n));
        if let Some(near) = near.map(|s| self.cx.names.shown(s)) {
            let title = format!("استبدل بـ «{near}»");
            d = d
                .help(format!("هل تقصد «{near}»؟"))
                .fix(title, name.span, near);
        }
        self.emit(d.help(format!(
            "الحقول تُعرَّف داخل الصنف، في «بناء»: ذات.{shown} = ..."
        )));
    }

    /// ناتج دالة ملحقة بنوع مدمج. None: ليس نوعاً مدمجاً.
    pub(crate) fn builtin_method(&mut self, on: &Ty, name: Ident) -> Option<Ty> {
        let (ty, real) = method_owner(on);
        if !real {
            return None;
        }
        let plain = self.plain(name.sym);
        let m = self.cx.methods.iter().find(|m| m.ty == ty)?;
        let known = m.names.iter().any(|n| n == plain);
        if known {
            self.see(|s| s.attrs.push((name, on.clone())));
        }
        known.then(|| library::method(on, plain))
    }

    pub(crate) fn note_var(&mut self, at: Span, ty: Ty) {
        self.note(Key::Var(at), ty);
    }
}

pub(crate) fn is_object(t: &Ty) -> bool {
    matches!(t, Ty::Object(_))
}

pub(crate) fn method_owner(t: &Ty) -> (&'static str, bool) {
    match t {
        Ty::Str => ("نص", true),
        Ty::List(_) => ("قائمة", true),
        Ty::Dict(..) => ("قاموس", true),
        Ty::Set(_) => ("مجموعة", true),
        Ty::Tuple(_) => ("صف", true),
        Ty::Int => ("صحيح", true),
        Ty::Float => ("عشري", true),
        Ty::Bool => ("منطقي", true),
        Ty::Range => ("مدى", true),
        Ty::Bytes => ("بايتات", true),
        _ => ("", false),
    }
}

/// ناتج العملية بين نوعين. None: تفشل دائماً.
fn operate(op: BinOp, a: &Ty, b: &Ty) -> Option<Ty> {
    use BinOp::*;
    // الكائن على اليسار يعرّف عمله، وعلى اليمين لا يُسأل، لكن أصله قد يكون نوعاً مدمجاً.
    if is_object(a) || is_object(b) {
        return Some(Ty::Any);
    }
    if matches!((a, b), (Ty::Unknown, _) | (_, Ty::Unknown)) {
        return Some(Ty::Unknown);
    }
    if a.is_open() || b.is_open() {
        return Some(Ty::Any);
    }
    Some(match (op, a, b) {
        (Div, a, b) if a.is_number() && b.is_number() => Ty::Float,
        // ٢ ** -١ عشري
        (Pow, Ty::Int, Ty::Int) => Ty::Any,
        (Add | Sub | Mul | FloorDiv | Rem, Ty::Int, Ty::Int) => Ty::Int,
        (Add | Sub | Mul | FloorDiv | Rem | Pow, a, b) if a.is_number() && b.is_number() => {
            Ty::Float
        }
        (Add, Ty::Str, Ty::Str) | (Mul, Ty::Str, Ty::Int) | (Mul, Ty::Int, Ty::Str) => Ty::Str,
        (Add, Ty::Bytes, Ty::Bytes) => Ty::Bytes,
        (Add, Ty::List(x), Ty::List(y)) => Ty::list((**x).clone().join((**y).clone())),
        (Mul, Ty::List(_), Ty::Int) => a.clone(),
        (Add, Ty::Tuple(_), Ty::Tuple(_)) | (Mul, Ty::Tuple(_), Ty::Int) => Ty::Tuple(None),
        (Union | Intersect | Sub, Ty::Set(x), Ty::Set(y)) => {
            Ty::Set(Box::new((**x).clone().join((**y).clone())))
        }
        _ => return None,
    })
}
