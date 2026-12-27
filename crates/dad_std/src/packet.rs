//! نسخة من قيمة ضاد تعبر من خيط إلى خيط. لا تشارك القيمة الأصلية شيئاً.

use dad_diagnostics::ErrorCode;
use dad_runtime::{error, from_big, Eval, KeySet, Map, NativeFn, Range, Runtime, Shared, Value};
use dad_span::Span;
use num_bigint::BigInt;

/// أعمق تداخل ننسخه. القائمة التي تحتوي نفسها تتجاوزه.
const DEEPEST: usize = 200;

pub enum Packet {
    Null,
    Bool(bool),
    Int(i64),
    Big(BigInt),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    Range(Range),
    List(Vec<Packet>),
    Tuple(Vec<Packet>),
    Set(Vec<Packet>),
    Dict(Vec<(Packet, Packet)>),
    Native(&'static NativeFn),
}

/// ينسخ القيمة، أو يشرح لماذا لا تُنسخ. `what` ما ننسخه: «القيمة» أو «الناتج».
pub fn pack(v: &Value, what: &str, at: Span) -> Eval<Packet> {
    copy(v, what, at, 0)
}

fn copy(v: &Value, what: &str, at: Span, depth: usize) -> Eval<Packet> {
    let refuse = |why: String, help: &str| {
        Err(error(
            ErrorCode::BAD_ARGUMENT,
            format!("{what} لا يمكن نسخها إلى خيط آخر: {why}"),
        )
        .label(at, "العمّال لا يشاركون البرنامج ذاكرته، فكل ما يعبر يُنسخ")
        .help(help)
        .into())
    };
    if depth > DEEPEST {
        return refuse("تداخلها عميق جداً، أو تحتوي نفسها".into(), "أرسل قيمة أبسط");
    }
    let all = |items: &[Value]| -> Eval<Vec<Packet>> {
        items.iter().map(|v| copy(v, what, at, depth + 1)).collect()
    };
    Ok(match v {
        Value::Null | Value::Unset => Packet::Null,
        Value::Bool(b) => Packet::Bool(*b),
        Value::Int(n) => Packet::Int(*n),
        Value::BigInt(n) => Packet::Big(n.get().clone()),
        Value::Float(n) => Packet::Float(*n),
        Value::Str(s) => Packet::Text(s.as_str().to_owned()),
        Value::Bytes(b) => Packet::Bytes(b.get().clone()),
        Value::Range(r) => Packet::Range(r.get()),
        Value::List(l) => Packet::List(all(&l.data.borrow())?),
        Value::Tuple(t) => Packet::Tuple(all(&t.get())?),
        Value::Set(s) => {
            let items: Vec<Value> = s.data.borrow().iter().map(|k| k.value).collect();
            Packet::Set(all(&items)?)
        }
        Value::Dict(d) => {
            let pairs: Vec<_> = d.data.borrow().iter().map(|(k, v)| (k.value, *v)).collect();
            let pairs = pairs
                .iter()
                .map(|(k, v)| Ok((copy(k, what, at, depth + 1)?, copy(v, what, at, depth + 1)?)));
            Packet::Dict(pairs.collect::<Eval<Vec<_>>>()?)
        }
        Value::Native(f) => Packet::Native(f),
        Value::Instance(i) => {
            let name = i.class().info().name.clone();
            return refuse(
                format!("فيها كائن من الصنف «{name}»"),
                "أرسل حقوله في قاموس، وابنِ الكائن من جديد في الطرف الآخر",
            );
        }
        Value::Function(_) | Value::Bound(_) => {
            return refuse(
                "فيها دالة".into(),
                "الدالة التي ينفذها العامل تُعطى أولاً، قبل القيم",
            )
        }
        Value::Iter(_) => return refuse("فيها مكرر".into(), "حوّله إلى قائمة أولاً: قائمة(...)"),
        v => {
            return refuse(
                format!("فيها {}", v.described()),
                "أرسل أعداداً أو نصوصاً أو قوائم وقواميس منها، وافتح الموارد داخل العامل",
            )
        }
    })
}

impl Packet {
    pub fn unpack(self, rt: &mut Runtime, at: Span) -> Eval<Value> {
        let all = |rt: &mut Runtime, items: Vec<Packet>| -> Eval<Vec<Value>> {
            items.into_iter().map(|p| p.unpack(rt, at)).collect()
        };
        Ok(match self {
            Packet::Null => Value::Null,
            Packet::Bool(b) => Value::Bool(b),
            Packet::Int(n) => Value::Int(n),
            Packet::Big(n) => from_big(n),
            Packet::Float(n) => Value::Float(n),
            Packet::Text(s) => Value::text(s),
            Packet::Bytes(b) => Value::bytes(b),
            Packet::Range(r) => Value::range(r),
            Packet::List(items) => Value::list(all(rt, items)?),
            Packet::Tuple(items) => Value::tuple(all(rt, items)?),
            Packet::Set(items) => {
                let mut set = KeySet::default();
                for v in all(rt, items)? {
                    set.insert(rt.key(&v, at)?);
                }
                Value::Set(Shared::new(set))
            }
            Packet::Dict(pairs) => {
                let mut map = Map::default();
                for (k, v) in pairs {
                    let (k, v) = (k.unpack(rt, at)?, v.unpack(rt, at)?);
                    map.insert(rt.key(&k, at)?, v);
                }
                Value::Dict(Shared::new(map))
            }
            Packet::Native(f) => Value::Native(f),
        })
    }
}
