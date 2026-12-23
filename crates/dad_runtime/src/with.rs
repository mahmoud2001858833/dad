//! ما تحتاجه جملة «مع» في المحركين.

use crate::foreign::is_foreign;
use crate::ops::error;
use crate::raise::Raise;
use crate::value::Value;
use crate::{Eval, Runtime};
use dad_diagnostics::ErrorCode;
use dad_span::Span;

impl Runtime {
    /// دالتا «دخول» و«خروج» مربوطتين بالكائن. نتأكد من الاثنتين قبل استدعاء أي منهما.
    pub fn managed(&mut self, v: &Value, at: Span) -> Eval<(Value, Value)> {
        if is_foreign(v) {
            if let Value::Tuple(t) = self.ask("managed", &[*v], at)? {
                if let [enter, exit] = t.get()[..] {
                    return Ok((enter, exit));
                }
            }
        }
        let class = self.class_of(v);
        let (enter, exit) = (class.find(self.syms.enter), class.find(self.syms.exit));
        let missing = match (enter, exit) {
            (Some(enter), Some(exit)) => {
                return Ok((Value::bound(*v, enter), Value::bound(*v, exit)))
            }
            (None, None) => "الدالتان «دخول» و«خروج»",
            (None, _) => "الدالة «دخول»",
            (_, None) => "الدالة «خروج»",
        };
        let d = error(
            ErrorCode::NOT_MANAGED,
            format!("{} لا يصلح بعد «مع»", v.described()),
        )
        .label(at, format!("ناقص هنا: {missing}"));
        Err(match v {
            Value::Instance(_) => {
                d.help("عرّف في الصنف: دالة دخول(ذات)، ودالة خروج(ذات، النوع، الخطأ، الأثر)")
            }
            Value::Class(_) => d.help("هذا صنف لا كائن منه. أضف قوسين بعد اسمه لتنشئ كائناً"),
            _ => d.help("لإعطاء القيمة اسماً استخدم: متغير الاسم = ..."),
        }
        .into())
    }

    /// ما تأخذه «خروج» عند الخطأ: نوعه، وكائنه، وأثره. والخطأ يرجع كما كان، جاهزاً ليكمل طريقه.
    pub fn exit_values(&mut self, r: Raise) -> (Box<Raise>, [Value; 3]) {
        let i = self.to_instance(r);
        let r = self.again(&i);
        // الدوال التي خرج منها الخطأ قبل أن يصل إلى «مع»، الأعمق أولاً.
        let trace = r.trace.iter().map(|(name, at)| {
            let line = self.sm.file(at.file).line_col(at.start as usize).line;
            let name = name.trim_matches(['«', '»']);
            Value::tuple(vec![Value::text(name), Value::Int(line as i64)])
        });
        let trace = Value::list(trace.collect());
        let values = [Value::Class(i.class()), Value::Instance(i), trace];
        (r, values)
    }
}
