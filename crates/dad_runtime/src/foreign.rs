//! كائنات تملكها لغة أخرى: القيمة هناك، وعندنا مقبض يشير إليها.
//!
//! كل عملية على المقبض سؤال واحد نرسله إلى صاحبها. وقت التشغيل لا يعرف من هو، والجسر إلى بايثون
//! في `dad_std::python`. العمليات كلها تمر من هنا، فيتصرف المحركان بالطريقة نفسها.

use crate::ops::error;
use crate::raise::Raise;
use crate::value::{Args, Value};
use crate::{Eval, Runtime};
use dad_ast::{BinOp, CmpOp};
use dad_diagnostics::{closest, ErrorCode};
use dad_span::{Span, Symbol};

/// اسم الصنف الذي يعرضه نوع() لهذه الكائنات.
pub const FOREIGN: &str = "كائن_بايثون";

/// صاحب الكائنات.
pub trait Foreign {
    /// ينفذ عملية على كائناته. أول القيم هو الكائن غالباً.
    fn ask(&self, rt: &mut Runtime, what: &str, values: &[Value], span: Span) -> Eval<Value>;
    /// قيم ضاد التي ما زال يحتاجها، فلا يحررها الجامع.
    fn held(&self) -> Vec<Value>;
    /// انتهى البرنامج.
    fn close(&self, rt: &mut Runtime);
}

pub fn is_foreign(v: &Value) -> bool {
    matches!(v, Value::Handle(h) if h.kind() == FOREIGN)
}

impl Runtime {
    pub fn ask(&mut self, what: &str, values: &[Value], span: Span) -> Eval<Value> {
        let Some(f) = self.foreign.clone() else {
            return Err(error(ErrorCode::BAD_ARGUMENT, "انتهى عمل صاحب هذا الكائن")
                .label(span, "لا يمكن استعماله الآن")
                .into());
        };
        // من يستدعينا يحمل قيماً لا يعرفها الجامع، وقد تعمل دوال ضاد قبل أن يأتي الجواب.
        self.heap.trust(false);
        let _hold = self.heap.hold();
        self.deeper(span, |rt| f.ask(rt, what, values, span))
    }

    fn ask_bool(&mut self, what: &str, values: &[Value], span: Span) -> Eval<bool> {
        Ok(matches!(self.ask(what, values, span)?, Value::Bool(true)))
    }

    pub(crate) fn foreign_text(&mut self, what: &str, v: &Value, span: Span) -> Eval<String> {
        let made = self.ask(what, &[*v], span)?;
        Ok(made.as_str().map(|s| s.to_owned()).unwrap_or_default())
    }

    pub(crate) fn foreign_call(&mut self, f: &Value, a: &Args) -> Eval<Value> {
        let named = a.named.iter().flat_map(|(name, v, _)| {
            let name = Value::text(self.names.shown(*name));
            [name, *v]
        });
        let named = Value::tuple(named.collect());
        let given = Value::tuple(a.positional.to_vec());
        self.ask("call", &[*f, given, named], a.span)
    }

    /// None إن لم توجد.
    pub(crate) fn foreign_attr(
        &mut self,
        o: &Value,
        name: Symbol,
        at: Span,
    ) -> Eval<Option<Value>> {
        let name = Value::text(self.names.shown(name));
        let found = self.ask("attr", &[*o, name], at)?;
        Ok(match found {
            Value::Tuple(t) => t.get().first().copied(),
            _ => None,
        })
    }

    pub(crate) fn no_foreign_attr(&mut self, o: &Value, name: Symbol, at: Span) -> Box<Raise> {
        let shown = self.names.shown(name).to_owned();
        let all = match self.foreign_names(o, at) {
            Ok(all) => all,
            Err(r) => return r,
        };
        let mut d = error(
            ErrorCode::NO_ATTRIBUTE,
            format!("لا يوجد «{shown}» في {}", o.described()),
        )
        .label(at, "خاصية غير موجودة");
        d = match closest(&shown, all.iter().map(String::as_str)) {
            Some(best) => {
                let best = best.to_owned();
                d.help(format!("هل تقصد «{best}»؟"))
                    .fix(format!("استبدل بـ «{best}»"), at, best)
            }
            None => d.help(
                "هذا كائن من بايثون، فأسماء دواله إنجليزية. ولتحويل قائمة أو قاموس منه إلى ضاد: بايثون.إلى_ضاد(...)",
            ),
        };
        Box::<Raise>::from(d).with("الخاصية", Value::text(shown))
    }

    /// الأسماء الموجودة بعد النقطة.
    pub(crate) fn foreign_names(&mut self, o: &Value, at: Span) -> Eval<Vec<String>> {
        let all = self.ask("dir", &[*o], at)?;
        let Value::Tuple(all) = all else {
            return Ok(vec![]);
        };
        let names = all.get();
        Ok(names
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_owned()))
            .collect())
    }

    pub(crate) fn foreign_binary(
        &mut self,
        op: BinOp,
        a: &Value,
        b: &Value,
        span: Span,
    ) -> Eval<Value> {
        self.ask("binary", &[Value::text(op.text()), *a, *b], span)
    }

    fn foreign_compare(&mut self, op: CmpOp, a: &Value, b: &Value, span: Span) -> Eval<Value> {
        self.ask("binary", &[Value::text(op.text()), *a, *b], span)
    }

    /// المقارنة كما يراها البرنامج. مقارنة مصفوفة من بايثون تعطي مصفوفة، وغيرها صح أو خطأ.
    pub fn compared(
        &mut self,
        op: CmpOp,
        a: &Value,
        b: &Value,
        lhs: Span,
        rhs: Span,
    ) -> Eval<Value> {
        use CmpOp::{Eq, Gt, GtEq, Lt, LtEq, NotEq};
        // كائن من صنف في ضاد على اليسار يُسأل أولاً، كما في بقية العوامل.
        let ours = is_foreign(a) || is_foreign(b) && !matches!(a, Value::Instance(_));
        if ours && matches!(op, Eq | NotEq | Lt | Gt | LtEq | GtEq) {
            return self.foreign_compare(op, a, b, lhs.to(rhs));
        }
        self.compare(op, a, b, lhs, rhs).map(Value::Bool)
    }

    /// المقارنة نفسها حين نحتاج جواباً واحداً، كما في الترتيب.
    pub(crate) fn foreign_test(
        &mut self,
        op: CmpOp,
        a: &Value,
        b: &Value,
        span: Span,
    ) -> Eval<bool> {
        match self.foreign_compare(op, a, b, span)? {
            Value::Bool(v) => Ok(v),
            v => self.ask_bool("bool", &[v], span),
        }
    }

    pub(crate) fn foreign_contains(&mut self, o: &Value, item: &Value, span: Span) -> Eval<bool> {
        self.ask_bool("contains", &[*o, *item], span)
    }

    /// العنصر التالي من مكرر هناك.
    pub(crate) fn foreign_next(&mut self, it: &Value, span: Span) -> Eval<Option<Value>> {
        Ok(match self.ask("next", &[*it], span)? {
            Value::Tuple(t) => t.get().first().copied(),
            _ => None,
        })
    }
}
