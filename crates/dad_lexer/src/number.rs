use crate::IntLit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigitSystem {
    /// ٠١٢٣٤٥٦٧٨٩، ومعها الأرقام الفارسية.
    Eastern,
    /// 0123456789
    Western,
}

/// قيمة الرقم ونظامه، أو None إن لم يكن المحرف رقماً نقبله.
pub fn digit_value(c: char) -> Option<(u8, DigitSystem)> {
    let c32 = c as u32;
    match c {
        '0'..='9' => Some(((c32 - 0x30) as u8, DigitSystem::Western)),
        '٠'..='٩' => Some(((c32 - 0x0660) as u8, DigitSystem::Eastern)),
        '۰'..='۹' => Some(((c32 - 0x06F0) as u8, DigitSystem::Eastern)),
        _ => None,
    }
}

/// `digits` أرقام عشرية غربية فقط.
pub(crate) fn int_literal(digits: &str) -> IntLit {
    match digits.parse::<i64>() {
        Ok(n) => IntLit::Small(n),
        Err(_) => {
            let trimmed = digits.trim_start_matches('0');
            IntLit::Big(if trimmed.is_empty() {
                "0".into()
            } else {
                trimmed.into()
            })
        }
    }
}

/// `digits` أرقام ست عشرية بلا بادئة.
pub(crate) fn hex_literal(digits: &str) -> IntLit {
    if let Ok(n) = i64::from_str_radix(digits, 16) {
        return IntLit::Small(n);
    }
    // تحويل يدوي إلى العشري: خانات معكوسة، نضرب في ١٦ ونجمع.
    let mut dec: Vec<u32> = vec![0];
    for d in digits.chars().filter_map(|c| c.to_digit(16)) {
        let mut carry = d;
        for x in dec.iter_mut() {
            let v = *x * 16 + carry;
            *x = v % 10;
            carry = v / 10;
        }
        while carry > 0 {
            dec.push(carry % 10);
            carry /= 10;
        }
    }
    int_literal(
        &dec.iter()
            .rev()
            .filter_map(|d| char::from_digit(*d, 10))
            .collect::<String>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digit_systems() {
        assert_eq!(digit_value('٧'), Some((7, DigitSystem::Eastern)));
        assert_eq!(digit_value('۴'), Some((4, DigitSystem::Eastern)));
        assert_eq!(digit_value('9'), Some((9, DigitSystem::Western)));
        assert_eq!(digit_value('س'), None);
    }

    #[test]
    fn big_and_hex() {
        assert_eq!(int_literal("9223372036854775807"), IntLit::Small(i64::MAX));
        assert_eq!(
            int_literal("9223372036854775808"),
            IntLit::Big("9223372036854775808".into())
        );
        assert_eq!(hex_literal("1F"), IntLit::Small(31));
        assert_eq!(
            hex_literal("10000000000000000"),
            IntLit::Big("18446744073709551616".into())
        );
    }
}
