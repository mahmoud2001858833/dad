//! حساب الأعداد الصغيرة. يستعمله المترجم لطي الثوابت، ووقت التشغيل مساراً سريعاً، فلا يختلفان.

use dad_ast::BinOp;
use num_integer::Integer;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Float(f64),
}

/// None عند الفيضان أو القسمة على صفر أو ما لا يُحسب بدقة هنا، فيُترك للحالة العامة.
///
/// يُدمج في حلقة التنفيذ دائماً، فلا يبقى فيه إلا الشائع القصير: الاستدعاء هنا أبطأ الحلقات ٣٠٪.
#[inline(always)]
pub fn ints(op: BinOp, x: i64, y: i64) -> Option<Num> {
    match op {
        BinOp::Add => x.checked_add(y),
        BinOp::Sub => x.checked_sub(y),
        BinOp::Mul => x.checked_mul(y),
        BinOp::Rem if y > 0 => Some(x.rem_euclid(y)),
        _ => return rare(op, x, y),
    }
    .map(Num::Int)
}

#[inline(never)]
fn rare(op: BinOp, x: i64, y: i64) -> Option<Num> {
    // تحويل العددين إلى عشري دقيق فقط ضمن ٥٣ بتاً.
    const EXACT: u64 = 1 << 53;
    if y == 0 && matches!(op, BinOp::Div | BinOp::FloorDiv | BinOp::Rem) {
        return None;
    }
    match op {
        BinOp::Div if x.unsigned_abs() <= EXACT && y.unsigned_abs() <= EXACT => {
            return Some(Num::Float(x as f64 / y as f64));
        }
        BinOp::FloorDiv => (y != -1).then(|| Integer::div_floor(&x, &y)),
        BinOp::Rem if y == -1 => Some(0),
        BinOp::Rem => Some(Integer::mod_floor(&x, &y)),
        BinOp::Pow => u32::try_from(y).ok().and_then(|e| x.checked_pow(e)),
        _ => None,
    }
    .map(Num::Int)
}

/// الجمع والطرح والضرب، والقسمة على غير الصفر. الباقي فيه حالات خاصة تُترك لوقت التشغيل.
#[inline(always)]
pub fn floats(op: BinOp, x: f64, y: f64) -> Option<f64> {
    let v = match op {
        BinOp::Add => x + y,
        BinOp::Sub => x - y,
        BinOp::Mul => x * y,
        BinOp::Div if y != 0.0 => x / y,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_edges_do_not_overflow() {
        assert_eq!(ints(BinOp::Add, i64::MAX, 1), None);
        assert_eq!(ints(BinOp::FloorDiv, i64::MIN, -1), None);
        assert_eq!(ints(BinOp::Rem, i64::MIN, -1), Some(Num::Int(0)));
        assert_eq!(ints(BinOp::FloorDiv, -7, 2), Some(Num::Int(-4)));
        assert_eq!(ints(BinOp::Rem, -7, 2), Some(Num::Int(1)));
        assert_eq!(ints(BinOp::Div, 1, 0), None);
    }
}
