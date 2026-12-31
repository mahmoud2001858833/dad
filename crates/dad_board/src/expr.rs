//! التعابير.
//!
//! ضاد تحسب من اليمين إلى اليسار كما تُقرأ، أي بترتيب الكتابة، وC++ لا تعد بترتيب للمعاملات. فإن كان
//! في واحد منها أثر، مثل قراءة أمر، حسبناها كلها في متغيرات مؤقتة بترتيبها، داخل دالة صغيرة `[&]`.

use crate::natives::{self, Native, Take};
use crate::ty::Ty;
use crate::{Bind, Ex, Library, Made, State, Test, Translator, Var};
use dad_ast::*;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_lexer::normalize_ident;
use dad_span::{Span, Symbol};

const NEED_TYPE: &str = "على اللوحة لكل قيمة نوع واحد نعرفه قبل التشغيل";

impl Translator<'_> {
    /// تعبير له قيمة.
    pub(crate) fn expr(&mut self, e: &Expr) -> Made<Ex> {
        self.typed(e, None)
    }

    /// `want` النوع المكتوب للمكان الذي تذهب إليه القيمة، وبه نعرف نوع القائمة الفارغة.
    pub(crate) fn typed(&mut self, e: &Expr, want: Option<&Ty>) -> Made<Ex> {
        let x = self.any(e, want)?;
        match x.ty {
            Ty::Bad => Err(crate::Failed),
            Ty::Void => self.wrong_type(
                e.span,
                "هذا الاستدعاء لا يرجع قيمة".into(),
                "ونحتاج هنا إلى قيمة".into(),
                "اكتب الاستدعاء في سطر وحده",
            ),
            _ => Ok(x),
        }
    }

    pub(crate) fn condition(&mut self, e: &Expr) -> Made<Ex> {
        let x = self.expr(e)?;
        self.expect(&x, &Ty::Bool, e.span)?;
        Ok(x)
    }

    pub(crate) fn expect(&mut self, x: &Ex, want: &Ty, span: Span) -> Made<()> {
        if x.ty == *want {
            return Ok(());
        }
        let help = match (&x.ty, want) {
            (Ty::Int, Ty::Float) => "اكتب العدد بفاصلة مثل ٥٫٠، أو حوّله: عشري(...)",
            (Ty::Float, Ty::Int) => "حوّله: عدد(...) تحذف الكسر، ورياضيات.قرب(...) تقرّبه",
            (_, Ty::Str) => "حوّله: نص(...)",
            (_, Ty::Bool) => "الشرط صح أو خطأ. قارن القيمة بشيء، مثل: س > ٠",
            _ => NEED_TYPE,
        };
        self.wrong_type(
            span,
            format!("النوع هنا «{want}»، والقيمة «{}»", x.ty),
            format!("هذه من نوع «{}»", x.ty),
            help,
        )
    }

    pub(crate) fn any(&mut self, e: &Expr, want: Option<&Ty>) -> Made<Ex> {
        Ok(match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => Ex::atom(int(*n), Ty::Int, true),
            ExprKind::Int(IntLit::Big(_)) => {
                return self.unsupported(
                    e.span,
                    "الأعداد التي تتجاوز ٦٤ بتاً",
                    "أكبر صحيح على اللوحة ٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧",
                )
            }
            ExprKind::Float(v) => Ex::atom(format!("{v:?}"), Ty::Float, true),
            ExprKind::Bool(b) => Ex::atom(b.to_string(), Ty::Bool, true),
            ExprKind::Str(parts) => self.text(parts)?,
            ExprKind::Name(n) => self.name(n)?,
            ExprKind::Attr { obj, name } => self.attr(obj, name, e.span)?,
            ExprKind::Call { callee, args } => self.call(callee, args, e.span)?,
            ExprKind::Binary { op, lhs, rhs } => {
                let all = vec![self.expr(lhs)?, self.expr(rhs)?];
                self.binary(*op, all, rhs, e.span)?
            }
            ExprKind::Unary { op, expr } => self.unary(*op, expr, e.span)?,
            ExprKind::Logical { op, lhs, rhs } => {
                let (a, b) = (self.condition(lhs)?, self.condition(rhs)?);
                let sign = match op {
                    LogicOp::And => "&&",
                    LogicOp::Or => "||",
                };
                Ex {
                    code: format!("{} {sign} {}", a.operand(), b.operand()),
                    ty: Ty::Bool,
                    pure: a.pure && b.pure,
                    atom: false,
                }
            }
            ExprKind::Compare { first, rest } => self.compare(first, rest)?,
            ExprKind::IfExpr { cond, then, else_ } => {
                let cond = self.condition(cond)?;
                let a = self.typed(then, want)?;
                let b = self.typed(else_, Some(&a.ty))?;
                self.expect(&b, &a.ty, else_.span)?;
                Ex {
                    code: format!("{} ? {} : {}", cond.operand(), a.operand(), b.operand()),
                    pure: cond.pure && a.pure && b.pure,
                    ty: a.ty,
                    atom: false,
                }
            }
            ExprKind::Index { obj, index } => {
                let (list, i) = (self.expr(obj)?, self.expr(index)?);
                self.expect(&i, &Ty::Int, index.span)?;
                let ty = self.element(&list, obj.span)?;
                let line = self.line_of(e.span);
                self.ordered(vec![list, i], ty, |x| {
                    format!("dad::at({}, {}, {line})", x[0], x[1])
                })
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                if let Some(step) = step {
                    return self.unsupported(
                        step.span,
                        "الشريحة ذات الخطوة",
                        "مرّ على العناصر بحلقة: لكل م في مدى(٠، طول(ق)، ٢)",
                    );
                }
                let list = self.expr(obj)?;
                self.element(&list, obj.span)?;
                let ty = list.ty.clone();
                let mut all = vec![list];
                // لا LLONG_MAX: مكتبة ESP32 لا تعرّفه.
                for (edge, missing) in [(start, "0LL"), (end, "9223372036854775807LL")] {
                    all.push(match edge {
                        None => Ex::atom(missing, Ty::Int, true),
                        Some(edge) => {
                            let x = self.expr(edge)?;
                            self.expect(&x, &Ty::Int, edge.span)?;
                            x
                        }
                    });
                }
                self.ordered(all, ty, |x| {
                    format!("dad::slice({}, {}, {})", x[0], x[1], x[2])
                })
            }
            ExprKind::List(items) => self.list(items, want, e.span)?,
            ExprKind::Null => {
                return self.unsupported(
                    e.span,
                    "القيمة «عدم»",
                    "استعمل قيمة من النوع نفسه تدل على الغياب، مثل -١ أو \"\"",
                )
            }
            ExprKind::Dict(_) => {
                return self.unsupported(
                    e.span,
                    "القواميس",
                    "استعمل قائمتين متوازيتين، أو سلسلة إذا ... وإلا إذا",
                )
            }
            ExprKind::Tuple(_) => {
                return self.unsupported(
                    e.span,
                    "الصفوف",
                    "إن كانت العناصر من نوع واحد فاكتبها قائمة: [أ، ب]",
                )
            }
            ExprKind::Comp { .. } => {
                return self.unsupported(
                    e.span,
                    "القائمة المكتوبة بـ «لكل» داخلها",
                    "ابدأ بقائمة فارغة، ثم أضف إليها داخل حلقة",
                )
            }
            ExprKind::Lambda(_) => {
                return self.unsupported(
                    e.span,
                    "الدوال المجهولة",
                    "عرّف دالة عادية في أول البرنامج واستدعها باسمها",
                )
            }
            ExprKind::Super
            | ExprKind::Yield { .. }
            | ExprKind::Await(_)
            | ExprKind::Coalesce { .. }
            | ExprKind::SafeAttr { .. }
            | ExprKind::Safe(_) => {
                return self.unsupported(
                    e.span,
                    "هذه الصيغة",
                    "المتاح على اللوحة: المتغيرات والشروط والحلقات والدوال والقوائم ووحدة متحكم",
                )
            }
            ExprKind::Error => return Err(crate::Failed),
        })
    }

    /// نوع عناصر ما يُفهرس أو يُقطع أو يُمرّ عليه.
    pub(crate) fn element(&mut self, x: &Ex, span: Span) -> Made<Ty> {
        match &x.ty {
            Ty::Str => Ok(Ty::Str),
            Ty::List(t) => Ok((**t).clone()),
            other => {
                let at = format!("هذه من نوع «{other}»");
                self.wrong_type(span, "نحتاج هنا إلى قائمة أو نص".into(), at, NEED_TYPE)
            }
        }
    }

    fn list(&mut self, items: &[Expr], want: Option<&Ty>, span: Span) -> Made<Ex> {
        let inner = match want {
            Some(Ty::List(t)) => Some((**t).clone()),
            _ => None,
        };
        let Some(first) = items.first() else {
            let Some(inner) = inner else {
                return self.wrong_type(
                    span,
                    "لا نعرف نوع عناصر هذه القائمة الفارغة".into(),
                    "ما الذي سيوضع فيها؟".into(),
                    "اكتب النوع: متغير ق: قائمة[صحيح] = []",
                );
            };
            let ty = Ty::List(Box::new(inner));
            return Ok(Ex::atom(format!("{}()", ty.cpp()), ty, true));
        };
        let head = self.typed(first, inner.as_ref())?;
        if head.ty.is_device() {
            return self.unsupported(
                first.span,
                "قائمة من القطع",
                "استعمل كل قطعة باسمها، أو اكتب دالة تأخذ القطعة معاملاً",
            );
        }
        let ty = head.ty.clone();
        let mut all = vec![head];
        for item in &items[1..] {
            let x = self.typed(item, Some(&ty))?;
            self.expect(&x, &ty, item.span)?;
            all.push(x);
        }
        let ty = Ty::List(Box::new(ty));
        // ما بين {} يُحسب بترتيبه في C++ أيضاً.
        let codes: Vec<_> = all.iter().map(|x| x.code.as_str()).collect();
        let code = format!("{}{{{}}}", ty.cpp(), codes.join(", "));
        Ok(Ex::atom(code, ty, all.iter().all(|x| x.pure)))
    }

    fn text(&mut self, parts: &[StrPart]) -> Made<Ex> {
        let mut all = vec![];
        for p in parts {
            all.push(match p {
                StrPart::Text(s) => Ex::atom(quoted(s), Ty::Str, true),
                StrPart::Expr(e) => {
                    let x = self.expr(e)?;
                    self.shown_as_text(x, e.span)?
                }
            });
        }
        Ok(match all.len() {
            0 => Ex::atom(quoted(""), Ty::Str, true),
            1 => all.remove(0),
            _ => {
                let codes: Vec<_> = all.iter().map(|x| x.code.as_str()).collect();
                let code = format!("dad::join({{{}}})", codes.join(", "));
                Ex::atom(code, Ty::Str, all.iter().all(|x| x.pure))
            }
        })
    }

    /// القيمة كما تُطبع.
    fn shown_as_text(&mut self, x: Ex, span: Span) -> Made<Ex> {
        if x.ty.is_device() {
            return self.unsupported(span, "طباعة القطعة نفسها", "اطبع ما تقرؤه منها");
        }
        if x.ty == Ty::Str {
            return Ok(x);
        }
        Ok(Ex::atom(format!("dad::text({})", x.code), Ty::Str, x.pure))
    }

    fn name(&mut self, n: &Ident) -> Made<Ex> {
        if n.res == Res::IsMain {
            return Ok(Ex::atom("true", Ty::Bool, true));
        }
        match self.find(n.sym).cloned() {
            Some(Bind::Var(v)) => Ok(Ex::atom(v.code, v.ty, true)),
            Some(Bind::Item(Library::Maths, item)) if item == "ط" => Ok(pi()),
            Some(Bind::Item(..) | Bind::Library(_)) => self.unsupported(
                n.span,
                "الدالة أو الوحدة قيمةً تُحفظ",
                "استدعها مباشرة، بقوسين بعدها",
            ),
            None if self.functions.contains_key(&n.sym) => self.unsupported(
                n.span,
                "الدالة قيمةً تُحفظ أو تُمرَّر",
                "استدعها مباشرة، بقوسين بعدها",
            ),
            None if self.later.contains_key(&n.sym) => self.too_early(n),
            // اسم فشل تعريفه، أو اسم مدمج بلا استدعاء.
            None if matches!(n.res, Res::Builtin(_)) => self.unsupported(
                n.span,
                "الدالة المدمجة قيمةً تُحفظ",
                "استدعها مباشرة، بقوسين بعدها",
            ),
            None => Err(crate::Failed),
        }
    }

    /// دالة استُدعيت قبل السطر الذي يعطي هذا المتغير قيمته.
    fn too_early<T>(&mut self, n: &Ident) -> Made<T> {
        let name = self.shown(n.sym);
        let mut d = Diagnostic::error(
            ErrorCode::BOARD_ORDER,
            format!("«{name}» يُستعمل قبل السطر الذي يعطيه قيمته"),
        )
        .label(n.span, "تصل الدالة إلى هنا قبل تعريفه");
        if let Some(at) = self.later.get(&n.sym) {
            d = d.secondary(*at, "ويُعرَّف هنا");
        }
        self.fail(d.help(format!(
            "انقل تعريف «{name}» إلى أول البرنامج، قبل أول استدعاء للدالة"
        )))
    }

    fn attr(&mut self, obj: &Expr, name: &Ident, span: Span) -> Made<Ex> {
        if let Some(Library::Maths) = self.library(obj) {
            if self.plain(name.sym) == "ط" {
                return Ok(pi());
            }
        }
        self.unsupported(
            span,
            "هذه الخاصية بلا استدعاء",
            "ما بعد النقطة على اللوحة دالة، بقوسين بعدها",
        )
    }

    fn library(&self, e: &Expr) -> Option<Library> {
        match &e.kind {
            ExprKind::Name(n) => match self.find(n.sym) {
                Some(Bind::Library(l)) => Some(*l),
                _ => None,
            },
            _ => None,
        }
    }

    /// يجمع قيماً في تعبير واحد، ويضمن أن تُحسب بترتيبها.
    pub(crate) fn ordered(
        &mut self,
        all: Vec<Ex>,
        ty: Ty,
        make: impl FnOnce(&[String]) -> String,
    ) -> Ex {
        let pure = all.iter().all(|x| x.pure);
        // ما هو من نوع قطعة اسمها نفسه، فلا يتغير بما يُحسب بعده.
        let moving = all
            .iter()
            .filter(|x| !x.ty.is_device() && !constant(&x.code))
            .count();
        if pure || moving < 2 {
            let codes: Vec<_> = all.into_iter().map(|x| x.code).collect();
            return Ex::atom(make(&codes), ty, pure);
        }
        let mut code = String::from("[&] { ");
        let mut names = vec![];
        for x in all {
            if x.ty.is_device() || constant(&x.code) {
                names.push(x.code);
                continue;
            }
            self.count += 1;
            let t = format!("t{}", self.count);
            code += &format!("const {} {t} = {}; ", x.ty.passed(), x.code);
            names.push(t);
        }
        let last = make(&names);
        let back = if ty == Ty::Void { "" } else { "return " };
        code += &format!("{back}{last}; }}()");
        Ex::atom(code, ty, false)
    }

    fn unary(&mut self, op: UnOp, inner: &Expr, span: Span) -> Made<Ex> {
        if op == UnOp::Not {
            let x = self.condition(inner)?;
            return Ok(Ex::atom(format!("!{}", x.operand()), Ty::Bool, x.pure));
        }
        if let (UnOp::Neg, Some(n)) = (op, crate::literal(inner).and_then(i64::checked_neg)) {
            return Ok(Ex::atom(int(n), Ty::Int, true));
        }
        let x = self.expr(inner)?;
        if !x.ty.is_number() {
            return self.expect(&x, &Ty::Int, inner.span).map(|()| x);
        }
        let line = self.line_of(span);
        Ok(match (op, &inner.kind) {
            (UnOp::Neg, ExprKind::Float(v)) => Ex::atom(format!("{:?}", -v), Ty::Float, true),
            (UnOp::Neg, _) => Ex::atom(format!("dad::negate({}, {line})", x.code), x.ty, x.pure),
            _ => x,
        })
    }

    /// `all` الطرفان بترتيبهما.
    pub(crate) fn binary(&mut self, op: BinOp, all: Vec<Ex>, rhs: &Expr, span: Span) -> Made<Ex> {
        let line = self.line_of(span);
        let (a, b) = (all[0].ty.clone(), all[1].ty.clone());
        let numbers = a.is_number() && b.is_number();
        let name = match op {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::Div => "div",
            BinOp::FloorDiv => "floor_div",
            BinOp::Rem => "rem",
            BinOp::Pow => "power",
            BinOp::Union | BinOp::Intersect => {
                return self.unsupported(span, "المجموعات", "استعمل قائمة، و«في» تفحص ما فيها")
            }
        };
        let make = |x: &[String]| format!("dad::{name}({}, {}, {line})", x[0], x[1]);
        match (&a, &b) {
            (Ty::Int, Ty::Int) => {
                let ty = match op {
                    BinOp::Div => Ty::Float,
                    // الأس السالب يعطي عشرياً، فلا نعرف النوع إلا إن كان الأس مكتوباً.
                    BinOp::Pow if crate::literal(rhs).is_none_or(|n| n < 0) => {
                        return self.wrong_type(
                            rhs.span,
                            "لا نعرف هل الناتج صحيح أم عشري".into(),
                            "أس سالب يعطي كسراً".into(),
                            "اكتب الأس عدداً غير سالب، أو اجعل الأساس عشرياً: عشري(س) ** ن",
                        )
                    }
                    _ => Ty::Int,
                };
                Ok(self.ordered(all, ty, make))
            }
            _ if numbers => {
                let all = all.into_iter().map(as_float).collect();
                Ok(self.ordered(all, Ty::Float, make))
            }
            (Ty::Str, Ty::Str) if op == BinOp::Add => Ok(self.ordered(all, Ty::Str, make)),
            (Ty::List(_), _) if op == BinOp::Add && a == b => Ok(self.ordered(all, a, make)),
            (Ty::List(_), Ty::Int) if op == BinOp::Mul => Ok(self.ordered(all, a, |x| {
                format!("dad::times({}, {}, {line})", x[0], x[1])
            })),
            _ => self.wrong_type(
                span,
                format!("«{}» لا تعمل بين «{a}» و«{b}»", op.text()),
                "الطرفان لا يجتمعان".into(),
                "لوصل قيمة بنص ضعها داخله: \"العدد {س}\"",
            ),
        }
    }

    fn compare(&mut self, first: &Expr, rest: &[(CmpOp, Expr)]) -> Made<Ex> {
        let mut all = vec![self.expr(first)?];
        for (_, e) in rest {
            let want = all.last().map(|x| x.ty.clone());
            all.push(self.typed(e, want.as_ref())?);
        }
        let spans: Vec<_> = std::iter::once(first.span)
            .chain(rest.iter().map(|(_, e)| e.span))
            .collect();
        if let [(op, _)] = rest {
            let (a, b) = (all[0].ty.clone(), all[1].ty.clone());
            let test = self.test(*op, &a, &b, spans[0].to(spans[1]))?;
            for x in &mut all {
                x.code = x.operand();
            }
            let mut x = self.ordered(all, Ty::Bool, |x| test(&x[0], &x[1]));
            x.atom = false;
            return Ok(x);
        }
        // أ < ب < ج: كل طرف يُحسب مرة، ولا يُحسب ما بعد أول «لا».
        let pure = all.iter().all(|x| x.pure);
        let mut code = String::from("[&] { ");
        let mut before = String::new();
        for (i, x) in all.iter().enumerate() {
            self.count += 1;
            let t = format!("t{}", self.count);
            code += &format!("const {} {t} = {}; ", x.ty.passed(), x.code);
            if i > 0 {
                let at = spans[i - 1].to(spans[i]);
                let test = self.test(rest[i - 1].0, &all[i - 1].ty, &x.ty, at)?(&before, &t);
                if i + 1 == all.len() {
                    code += &format!("return {test}; ");
                } else {
                    code += &format!("if (!({test})) return false; ");
                }
            }
            before = t;
        }
        Ok(Ex::atom(code + "}()", Ty::Bool, pure))
    }

    /// كيف تُكتب المقارنة بين هذين النوعين.
    fn test(&mut self, op: CmpOp, a: &Ty, b: &Ty, span: Span) -> Made<Test> {
        let plain = |sign: &'static str| -> Made<Test> {
            Ok(Box::new(move |x, y| format!("{x} {sign} {y}")))
        };
        let numbers = a.is_number() && b.is_number();
        let simple = a == b && matches!(a, Ty::Int | Ty::Float | Ty::Bool | Ty::Str);
        let sign = match op {
            CmpOp::Lt => "<",
            CmpOp::Gt => ">",
            CmpOp::LtEq => "<=",
            CmpOp::GtEq => ">=",
            CmpOp::Eq | CmpOp::NotEq => {
                let no = if op == CmpOp::NotEq { "!" } else { "" };
                if simple {
                    return plain(if op == CmpOp::Eq { "==" } else { "!=" });
                }
                if numbers || a == b && !a.is_device() {
                    return Ok(Box::new(move |x, y| format!("{no}dad::same({x}, {y})")));
                }
                return self.wrong_type(
                    span,
                    format!("مقارنة «{a}» بـ «{b}» جوابها واحد دائماً"),
                    "نوعان مختلفان لا يتساويان".into(),
                    "حوّل أحدهما إلى نوع الآخر: عدد(...) أو نص(...)",
                );
            }
            CmpOp::In | CmpOp::NotIn => {
                let fits = match b {
                    Ty::Str => *a == Ty::Str,
                    Ty::List(t) => **t == *a || t.is_number() && a.is_number(),
                    _ => false,
                };
                if fits {
                    let no = if op == CmpOp::NotIn { "!" } else { "" };
                    return Ok(Box::new(move |x, y| format!("{no}dad::contains({y}, {x})")));
                }
                return self.wrong_type(
                    span,
                    format!("لا يمكن أن يكون «{a}» في «{b}»"),
                    "«في» تبحث في قائمة من النوع نفسه، أو عن نص في نص".into(),
                    NEED_TYPE,
                );
            }
            CmpOp::Is | CmpOp::IsNot if a == b && *a == Ty::Bool => {
                return plain(if op == CmpOp::Is { "==" } else { "!=" })
            }
            CmpOp::Is | CmpOp::IsNot => {
                return self.unsupported(span, "المقارنة بـ «هو»", "قارن بـ == أو !=")
            }
        };
        if numbers && a == b {
            return plain(sign);
        }
        if numbers || a == b && *a == Ty::Str {
            return Ok(Box::new(move |x, y| {
                format!("dad::order({x}, {y}) {sign} 0")
            }));
        }
        self.wrong_type(
            span,
            format!("لا ترتيب بين «{a}» و«{b}»"),
            "أيهما أكبر؟".into(),
            "تُرتَّب الأعداد مع الأعداد، والنصوص مع النصوص",
        )
    }

    fn call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Made<Ex> {
        if let Some(a) = args
            .iter()
            .find(|a| matches!(a.kind, ArgKind::Star | ArgKind::DoubleStar))
        {
            return self.unsupported(
                a.value.span,
                "فك القائمة في الاستدعاء",
                "اكتب المعاملات واحداً واحداً",
            );
        }
        match &callee.kind {
            ExprKind::Name(n) => match self.find(n.sym).cloned() {
                Some(Bind::Item(library, item)) => self.item(library, &item, args, n.span, span),
                Some(_) => self.name(n),
                None if self.functions.contains_key(&n.sym) => self.user(n.sym, n.span, args, span),
                None if matches!(n.res, Res::Builtin(_)) => self.builtin(n, args, span),
                None => self.name(n),
            },
            ExprKind::Attr { obj, name } => {
                let plain = self.plain(name.sym);
                if let Some(library) = self.library(obj) {
                    return self.item(library, plain, args, name.span, span);
                }
                let this = self.expr(obj)?;
                self.method(this, name, args, span)
            }
            _ => self.unsupported(
                callee.span,
                "استدعاء ناتج تعبير",
                "استدع الدالة باسمها مباشرة",
            ),
        }
    }

    fn item(
        &mut self,
        library: Library,
        plain: &str,
        args: &[Arg],
        at: Span,
        span: Span,
    ) -> Made<Ex> {
        if library == Library::Board {
            if let Some(ty) = Ty::device(plain) {
                return self.device(&ty, args, span);
            }
            if let Some(f) = natives::find(natives::BOARD, plain) {
                return self.native(f, None, args, span);
            }
            return self.unsupported(
                at,
                "دوال المحاكاة وأخطاؤها",
                "ضع المشهد في ملف وحده يستورد برنامج اللوحة، ثم ترجم برنامج اللوحة وحده",
            );
        }
        if plain == "مطلق" {
            let x = self.only(args, "مطلق", span)?;
            if !x.ty.is_number() {
                return self.expect(&x, &Ty::Int, span).map(|()| x);
            }
            let line = self.line_of(span);
            let code = format!("dad::magnitude({}, {line})", x.code);
            return Ok(Ex::atom(code, x.ty, x.pure));
        }
        let Some(f) = natives::find(natives::MATHS, plain) else {
            return self.unsupported(
                at,
                "هذه من «رياضيات»",
                "المتاح منها على اللوحة: ط، جذر، مطلق، قرب، سقف، أرضية، جيب، جتا، ظل",
            );
        };
        // الصحيح لا يحتاج رفعاً ولا خفضاً، ولا يمر بالعشري فيفقد خاناته.
        if ["سقف", "أرضية"].contains(&f.name) {
            let x = self.only(args, f.name, span)?;
            if x.ty == Ty::Int {
                return Ok(x);
            }
        }
        if f.name == "قرب" && args.len() > 1 {
            return self.unsupported(
                span,
                "«قرب» بعدد من المنازل",
                "اضرب ثم قرّب ثم اقسم: قرب(س * ١٠٠) / ١٠٠",
            );
        }
        self.native(f, None, args, span)
    }

    /// قطعة جديدة. تبقى ما بقي البرنامج، فمكانها أعلى الملف ولو لم يكن لها اسم.
    fn device(&mut self, ty: &Ty, args: &[Arg], span: Span) -> Made<Ex> {
        if !self.at_top() {
            return self.unsupported(
                span,
                "قطعة تُعرَّف داخل دالة أو حلقة أو شرط",
                "عرّف القطع في أول البرنامج، خارج كل كتلة",
            );
        }
        let (f, name) = match ty {
            Ty::Output => (&natives::NEW_OUTPUT, "mkhrj"),
            Ty::Switch => (&natives::NEW_SWITCH, "mftah"),
            Ty::Sensor => (&natives::NEW_SENSOR, "hsas"),
            _ => (&natives::NEW_STEPPER, "mhrk"),
        };
        // «عدم» لرجل التفعيل هي قيمتها الأصلية.
        let args: Vec<_> = args
            .iter()
            .filter(|a| a.value.kind != ExprKind::Null)
            .cloned()
            .collect();
        self.check_pins(ty, &args)?;
        let name = self.naming.take().unwrap_or_else(|| name.into());
        let code = self.fresh(&name);
        self.statics += &format!("static {} {code};\n", ty.cpp());
        let this = Ex::atom(code, ty.clone(), true);
        let device = this.code.clone();
        let made = self.native(f, Some(this), &args, span)?;
        self.device = device;
        Ok(made)
    }

    /// الأرجل المكتوبة أعداداً نفحصها الآن. وغيرها تفحصه اللوحة حين تبدأ.
    fn check_pins(&mut self, ty: &Ty, args: &[Arg]) -> Made<()> {
        let good = natives::pins(ty);
        for (i, a) in args.iter().enumerate() {
            let named = match a.kind {
                ArgKind::Named(n) => Some(self.plain(n.sym)),
                _ => None,
            };
            let shared = *ty == Ty::Stepper && named.map_or(i == 2, |n| n == "رجل_التفعيل");
            if *ty == Ty::Switch && named.map_or(i == 1, |n| n == "مغلق_عادة") {
                continue;
            }
            let known = match &a.value.kind {
                ExprKind::Name(n) => match self.find(n.sym) {
                    Some(Bind::Var(v)) => v.known,
                    _ => None,
                },
                _ => crate::literal(&a.value),
            };
            let Some(pin) = known else { continue };
            let shown = dad_span::to_eastern(&pin.to_string());
            if !good.contains(&pin) {
                let all: Vec<_> = good
                    .iter()
                    .map(|p| dad_span::to_eastern(&p.to_string()))
                    .collect();
                return self.fail(
                    Diagnostic::error(
                        ErrorCode::BOARD_PIN,
                        format!("الرجل {shown} لا تصلح لـ «{ty}»"),
                    )
                    .label(a.value.span, why_not(pin))
                    .help(format!("الأرجل التي تصلح: {}", all.join("، "))),
                );
            }
            match self.pins.get(&pin) {
                Some((_, true)) if shared => {}
                Some((before, _)) => {
                    let before = *before;
                    return self.fail(
                        Diagnostic::error(
                            ErrorCode::BOARD_PIN,
                            format!("الرجل {shown} مستعملة مرتين"),
                        )
                        .label(a.value.span, "هنا مرة ثانية")
                        .secondary(before, "وهنا أول مرة")
                        .help("لكل قطعة رجل وحدها، إلا رجل التفعيل فتشترك فيها المحركات"),
                    );
                }
                None => {
                    self.pins.insert(pin, (a.value.span, shared));
                }
            }
        }
        Ok(())
    }

    /// معامل واحد بلا اسم.
    fn only(&mut self, args: &[Arg], name: &str, span: Span) -> Made<Ex> {
        match args {
            [a] if a.kind == ArgKind::Positional => self.expr(&a.value),
            _ => self.arity(name, "معاملاً واحداً", span),
        }
    }

    fn arity<T>(&mut self, name: &str, takes: &str, span: Span) -> Made<T> {
        self.wrong_type(
            span,
            format!("«{name}» تأخذ على اللوحة {takes}"),
            "عدد المعاملات أو أسماؤها لا تناسب".into(),
            "انظر: dad find مع اسم الدالة",
        )
    }

    /// يضع كل معامل في مكانه. الناتج بترتيب الكتابة، ومعه رقم المكان.
    fn places(
        &mut self,
        names: &[String],
        args: &[Arg],
        name: &str,
        span: Span,
    ) -> Made<Vec<usize>> {
        let mut out = vec![];
        for (i, a) in args.iter().enumerate() {
            let place = match a.kind {
                ArgKind::Named(n) => {
                    let wanted = self.plain(n.sym);
                    names.iter().position(|p| normalize_ident(p) == wanted)
                }
                _ => (i < names.len()).then_some(i),
            };
            match place {
                Some(p) => out.push(p),
                None => return self.arity(name, &takes(names.len()), span),
            }
        }
        if crate::repeated(&out) {
            return self.arity(name, &takes(names.len()), span);
        }
        Ok(out)
    }

    fn native(&mut self, f: &Native, this: Option<Ex>, args: &[Arg], span: Span) -> Made<Ex> {
        let names: Vec<_> = f.params.iter().map(|p| p.name.to_owned()).collect();
        let places = self.places(&names, args, f.name, span)?;
        let base = usize::from(this.is_some());
        let mut all: Vec<Ex> = this.into_iter().collect();
        for (a, place) in args.iter().zip(&places) {
            let x = self.expr(&a.value)?;
            all.push(self.taken(x, f.params[*place].take, a.value.span)?);
        }
        for (i, p) in f.params.iter().enumerate() {
            if !places.contains(&i) && p.default.is_none() {
                return self.arity(f.name, &takes(f.params.len()), span);
            }
        }
        let line = self.line_of(span).to_string();
        let make = |x: &[String]| {
            let mut code = f.code.replace("$L", &line);
            // من الأخير، فلا يُؤخذ $1 من $10.
            for i in (0..f.params.len()).rev() {
                let value = match places.iter().position(|p| *p == i) {
                    Some(at) => x[at + base].as_str(),
                    None => f.params[i].default.unwrap_or_default(),
                };
                code = code.replace(&format!("${}", i + base), value);
            }
            if base == 1 {
                code = code.replace("$0", &x[0]);
            }
            code
        };
        let mut x = self.ordered(all, f.gives.clone(), make);
        x.pure &= f.pure;
        x.atom = !f.code.contains(" = ");
        Ok(x)
    }

    fn taken(&mut self, x: Ex, take: Take, span: Span) -> Made<Ex> {
        let want = match take {
            Take::Int => Ty::Int,
            Take::Bool => Ty::Bool,
            Take::Str => Ty::Str,
            Take::Switch => Ty::Switch,
            Take::Stepper => Ty::Stepper,
            Take::Number if x.ty.is_number() => return Ok(as_float(x)),
            Take::Number => Ty::Float,
        };
        self.expect(&x, &want, span)?;
        Ok(x)
    }

    fn method(&mut self, this: Ex, name: &Ident, args: &[Arg], span: Span) -> Made<Ex> {
        let plain = self.plain(name.sym);
        let is = |n: &str| normalize_ident(n) == plain;
        if let Some(f) = natives::find(natives::methods(&this.ty), plain) {
            return self.native(f, Some(this), args, span);
        }
        let line = self.line_of(span);
        let strings = Ty::List(Box::new(Ty::Str));
        let mut all = vec![this];
        for a in args {
            if a.kind != ArgKind::Positional {
                return self.arity(self.shown(name.sym), "معاملات بلا أسماء", span);
            }
            let inner = match &all[0].ty {
                Ty::List(t) => Some((**t).clone()),
                _ => None,
            };
            all.push(self.typed(&a.value, inner.as_ref())?);
        }
        let ty = all[0].ty.clone();
        let spans: Vec<_> = args.iter().map(|a| a.value.span).collect();
        match (&ty, args.len()) {
            (Ty::Str, 0) if is("قسّم") => {
                return Ok(self.ordered(all, strings, |x| format!("dad::split({})", x[0])))
            }
            (Ty::Str, 1) if is("قسّم") => {
                self.expect(&all[1].clone(), &Ty::Str, spans[0])?;
                return Ok(self.ordered(all, strings, |x| {
                    format!("dad::split({}, {}, {line})", x[0], x[1])
                }));
            }
            (Ty::Str, 1) if is("اربط") => {
                self.expect(&all[1].clone(), &strings, spans[0])?;
                return Ok(self.ordered(all, Ty::Str, |x| format!("dad::link({}, {})", x[0], x[1])));
            }
            (Ty::List(t), n) => {
                let x = match n {
                    1 if is("أضف") => {
                        self.expect(&all[1].clone(), t, spans[0])?;
                        self.ordered(all, Ty::Void, |x| {
                            format!("dad::append({}, {}, {line})", x[0], x[1])
                        })
                    }
                    0 if is("اسحب") => self.ordered(all, (**t).clone(), |x| {
                        format!("dad::pull({}, -1LL, {line})", x[0])
                    }),
                    1 if is("اسحب") => {
                        self.expect(&all[1].clone(), &Ty::Int, spans[0])?;
                        self.ordered(all, (**t).clone(), |x| {
                            format!("dad::pull({}, {}, {line})", x[0], x[1])
                        })
                    }
                    0 if is("امسح") => {
                        self.ordered(all, Ty::Void, |x| format!("dad::empty({}, {line})", x[0]))
                    }
                    0 if is("انسخ") => {
                        let ty = ty.clone();
                        self.ordered(all, ty, |x| format!("dad::copy({})", x[0]))
                    }
                    _ => return self.no_method(name, &ty),
                };
                // تقرأ القائمة أو تغيّرها، فلا تُقدَّم على ما كُتب قبلها.
                return Ok(Ex { pure: false, ..x });
            }
            _ => {}
        }
        self.no_method(name, &ty)
    }

    fn no_method<T>(&mut self, name: &Ident, ty: &Ty) -> Made<T> {
        let mut all: Vec<_> = natives::methods(ty).iter().map(|f| f.name).collect();
        match ty {
            Ty::Str => all.extend(["قسّم", "اربط"]),
            Ty::List(_) => all.extend(["أضف", "اسحب", "امسح", "انسخ"]),
            _ => {}
        }
        let help = if all.is_empty() {
            format!("لا دوال بعد النقطة لنوع «{ty}» على اللوحة")
        } else {
            format!("المتاح منها لنوع «{ty}»: {}", all.join("، "))
        };
        let what = format!("الدالة «{}»", self.shown(name.sym));
        self.unsupported(name.span, &what, &help)
    }

    fn user(&mut self, name: Symbol, at: Span, args: &[Arg], span: Span) -> Made<Ex> {
        self.function(name, at)?;
        let Some(f) = self.functions.get(&name) else {
            return Err(crate::Failed);
        };
        if matches!(f.state, State::Broken) {
            return Err(crate::Failed);
        }
        let (code, gives, params) = (f.code.clone(), f.gives.clone(), f.params.clone());
        let names: Vec<_> = params
            .iter()
            .map(|(p, _)| self.plain(p.name.sym).to_owned())
            .collect();
        let shown = self.shown(name);
        let places = self.places(&names, args, shown, span)?;
        let mut all = vec![];
        for (a, place) in args.iter().zip(&places) {
            let want = &params[*place].1;
            let x = self.typed(&a.value, Some(want))?;
            self.expect(&x, want, a.value.span)?;
            all.push(x);
        }
        let mut defaults = vec![];
        for (i, (p, ty)) in params.iter().enumerate() {
            if places.contains(&i) {
                continue;
            }
            let Some(d) = &p.default else {
                return self.arity(shown, &takes(params.len()), span);
            };
            let x = self.typed(d, Some(ty))?;
            self.expect(&x, ty, d.span)?;
            defaults.push((i, x.code));
        }
        let mut x = self.ordered(all, gives, |x| {
            let codes: Vec<_> = (0..params.len())
                .map(|i| match places.iter().position(|p| *p == i) {
                    Some(at) => x[at].clone(),
                    None => defaults
                        .iter()
                        .find(|(d, _)| *d == i)
                        .map(|(_, c)| c.clone())
                        .unwrap_or_default(),
                })
                .collect();
            format!("{code}({})", codes.join(", "))
        });
        x.pure = false;
        Ok(x)
    }

    fn builtin(&mut self, n: &Ident, args: &[Arg], span: Span) -> Made<Ex> {
        let plain = self.plain(n.sym);
        let is = |x: &str| normalize_ident(x) == plain;
        let shown = self.shown(n.sym);
        let line = self.line_of(span);
        if is("اطبع") {
            return self.print(args);
        }
        if is("طول") {
            let x = self.only(args, shown, span)?;
            self.element(&x, args[0].value.span)?;
            // طول القائمة يتغير بما يُحسب معه.
            let pure = x.pure && x.ty == Ty::Str;
            return Ok(Ex::atom(format!("dad::length({})", x.code), Ty::Int, pure));
        }
        if is("نص") {
            let x = self.only(args, shown, span)?;
            return self.shown_as_text(x, args[0].value.span);
        }
        for (names, ty, code) in [
            (["عدد", "صحيح"], Ty::Int, "to_int"),
            (["عشري", "عشري"], Ty::Float, "to_float"),
        ] {
            if names.iter().any(|x| is(x)) {
                let x = self.only(args, shown, span)?;
                if !x.ty.is_number() && x.ty != Ty::Str {
                    return self.expect(&x, &Ty::Str, args[0].value.span).map(|()| x);
                }
                let code = format!("dad::{code}({}, {line})", x.code);
                return Ok(Ex::atom(code, ty, x.pure));
            }
        }
        for (name, code) in [("أكبر", "larger"), ("أصغر", "smaller")] {
            if !is(name) {
                continue;
            }
            if args.len() < 2 || args.iter().any(|a| a.kind != ArgKind::Positional) {
                return self.arity(name, "قيمتين أو أكثر، بلا «المفتاح»", span);
            }
            let mut all = vec![];
            for a in args {
                let x = self.expr(&a.value)?;
                all.push(x);
            }
            let ty = all[0].ty.clone();
            if !ty.is_number() && ty != Ty::Str {
                self.expect(&all[0].clone(), &Ty::Int, args[0].value.span)?;
            }
            for (x, a) in all.clone().iter().zip(args) {
                self.expect(x, &ty, a.value.span)?;
            }
            return Ok(self.ordered(all, ty, |x| {
                let rest = x[1..].iter();
                rest.fold(x[0].clone(), |a, b| format!("dad::{code}({a}, {b})"))
            }));
        }
        if is("مجموع") {
            let x = self.only(args, shown, span)?;
            let ty = self.element(&x, args[0].value.span)?;
            if ty != Ty::Int {
                // مجموع عشرية فارغة في ضاد هو ٠ الصحيح، فلا نعرف نوعه.
                return self.unsupported(
                    span,
                    "«مجموع» لغير الأعداد الصحيحة",
                    "اجمع في حلقة: متغير الكل = ٠٫٠، ثم الكل += س",
                );
            }
            let code = format!("dad::total({}, {line})", x.code);
            return Ok(Ex::atom(code, ty, false));
        }
        if is("ضبط_الأرقام") {
            let x = self.only(args, shown, span)?;
            self.expect(&x, &Ty::Str, args[0].value.span)?;
            let code = format!("dad::set_digits({}, {line})", x.code);
            return Ok(Ex::atom(code, Ty::Void, false));
        }
        if is("اخرج") && args.is_empty() {
            return Ok(Ex::atom("dad::halt()", Ty::Void, false));
        }
        let help = if is("اقرأ") {
            "الأمر يصل بسلك USB: متحكم.اقرأ_أمر()"
        } else if is("مدى") {
            "«مدى» على اللوحة بعد «لكل ... في» فقط"
        } else {
            "المتاح: اطبع، طول، نص، عدد، عشري، أكبر، أصغر، مجموع، ضبط_الأرقام، اخرج"
        };
        self.unsupported(n.span, &format!("الدالة «{shown}» هنا"), help)
    }

    fn print(&mut self, args: &[Arg]) -> Made<Ex> {
        let mut parts = vec![];
        let (mut between, mut end) = (None, None);
        for a in args {
            let x = self.expr(&a.value)?;
            let ArgKind::Named(n) = a.kind else {
                if x.ty.is_device() {
                    return self.shown_as_text(x, a.value.span);
                }
                parts.push(x);
                continue;
            };
            self.expect(&x, &Ty::Str, a.value.span)?;
            if !x.pure {
                return self.unsupported(
                    a.value.span,
                    "فاصل أو نهاية تُحسب باستدعاء",
                    "احفظ القيمة في متغير قبل الطباعة",
                );
            }
            match self.plain(n.sym) {
                "فاصل" => between = Some(x.code),
                _ => end = Some(x.code),
            }
        }
        let mut tail = String::new();
        if between.is_some() || end.is_some() {
            tail += &format!(", {}", between.unwrap_or_else(|| quoted(" ")));
        }
        if let Some(end) = end {
            tail += &format!(", {end}");
        }
        let strings: Vec<_> = parts.iter().map(|x| x.ty == Ty::Str).collect();
        let make = |codes: &[String]| {
            let texts: Vec<_> = codes
                .iter()
                .zip(&strings)
                .map(|(c, string)| match string {
                    true => c.clone(),
                    false => format!("dad::text({c})"),
                })
                .collect();
            format!("dad::print({{{}}}{tail})", texts.join(", "))
        };
        // ما بين {} يُحسب بترتيبه. لكن القائمة تُكتب نصاً بعد حساب ما بعدها، وقد يغيّرها.
        if parts.iter().any(|x| matches!(x.ty, Ty::List(_))) {
            let x = self.ordered(parts, Ty::Void, make);
            return Ok(Ex { pure: false, ..x });
        }
        let codes: Vec<_> = parts.into_iter().map(|x| x.code).collect();
        Ok(Ex::atom(make(&codes), Ty::Void, false))
    }

    pub(crate) fn variable(&mut self, name: &Ident, ty: Ty, known: Option<i64>) -> String {
        let code = self.fresh(self.plain(name.sym));
        self.bind(
            name.sym,
            Bind::Var(Var {
                code: code.clone(),
                ty,
                known,
            }),
        );
        code
    }
}

fn takes(n: usize) -> String {
    match n {
        0 => "لا شيء".into(),
        1 => "معاملاً واحداً".into(),
        2 => "معاملين".into(),
        n => format!("{} معاملات", dad_span::eastern(n)),
    }
}

fn why_not(pin: i64) -> &'static str {
    match pin {
        6..=11 => "موصولة بذاكرة اللوحة، واستعمالها يوقفها",
        1 | 3 => "يستعملها سلك USB للحديث مع الحاسوب",
        34..=39 => "تقرأ الجهد فقط، ولا تعطيه، ولا مقاومة داخلها لمفتاح",
        0..=33 => "لا تقيس الجهد، أو ليست على اللوحة",
        _ => "لا رجل بهذا الرقم على اللوحة",
    }
}

fn pi() -> Ex {
    Ex::atom("3.141592653589793", Ty::Float, true)
}

pub(crate) fn as_float(x: Ex) -> Ex {
    if x.ty == Ty::Float {
        return x;
    }
    Ex::atom(format!("dad::Float({})", x.code), Ty::Float, x.pure)
}

fn int(n: i64) -> String {
    if n == i64::MIN {
        // C++ تقرأ العدد قبل إشارته، فلا يسعه النوع.
        return "(-9223372036854775807LL - 1)".into();
    }
    format!("{n}LL")
}

/// عدد أو صح أو خطأ مكتوب كما هو.
fn constant(code: &str) -> bool {
    let number = code.strip_prefix('-').unwrap_or(code);
    number.starts_with(|c: char| c.is_ascii_digit())
        && number
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || ["true", "false"].contains(&code)
}

/// نص C++ فيه البايتات نفسها.
pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::from("dad::Str(\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            // ??= وأخواتها لها معنى في C++ القديمة.
            '?' => out.push_str("\\?"),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:03o}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    if s.contains('\0') {
        out.push_str(&format!(", {}", s.len()));
    }
    out.push(')');
    out
}
