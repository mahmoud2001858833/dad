//! يفسد مدخلاً صحيحاً بطرق عشوائية، والبذرة نفسها تعطي الإفساد نفسه.
//!
//! تستعمله اختبارات عدة صناديق، وكل منها يحتاج جزءاً منه.
#![allow(dead_code)]

/// مولّد أعداد يعطي التسلسل نفسه للبذرة نفسها.
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }

    /// قطعة عشوائية قصيرة من طول `n`.
    fn piece(&mut self, n: usize) -> std::ops::Range<usize> {
        let start = self.below(n + 1);
        let long = 1 + self.below(24);
        start..(start + long).min(n)
    }
}

/// بايتات تكثر عندها الأخطاء: الأطراف، والأطوال الكبيرة، وUTF-8 مقطوع.
const EDGES: [&[u8]; 9] = [
    &[0],
    &[0xFF],
    &[0x7F],
    &[0x80],
    &[0xFF, 0xFF, 0xFF, 0xFF],
    &[0, 0, 0, 0x80],
    &[0xD8],
    &[0xE2, 0x80, 0x8F],
    &[0xFF; 8],
];

pub fn bytes(d: &mut Dice, all: &[Vec<u8>]) -> Vec<u8> {
    let mut out = d.pick(all).clone();
    for _ in 0..1 + d.below(4) {
        let at = d.piece(out.len());
        match d.below(6) {
            0 if !at.is_empty() => out[at.start] ^= 1 << d.below(8),
            1 => drop(out.drain(at)),
            2 => {
                let copy = out[at].to_vec();
                let to = d.below(out.len() + 1);
                out.splice(to..to, copy);
            }
            3 => drop(out.splice(at, d.pick(&EDGES).iter().copied())),
            4 => {
                let other = d.pick(all);
                let from = other[d.piece(other.len())].to_vec();
                out.splice(at.start..at.start, from);
            }
            _ => out.truncate(out.len() - d.below(out.len() + 1) / 4),
        }
    }
    out
}

/// مثل `bytes` ولا يقطع حرفاً. `words` قطع لها معنى في هذه الصيغة.
pub fn text(d: &mut Dice, all: &[String], words: &[&str]) -> String {
    let mut out: Vec<char> = d.pick(all).chars().collect();
    for _ in 0..1 + d.below(4) {
        let at = d.piece(out.len());
        match d.below(6) {
            0 => drop(out.drain(at)),
            1 => {
                let copy = out[at].to_vec();
                let to = d.below(out.len() + 1);
                out.splice(to..to, copy);
            }
            2 => {
                let other: Vec<char> = d.pick(all).chars().collect();
                let from = other[d.piece(other.len())].to_vec();
                out.splice(at.start..at.start, from);
            }
            3 => out.truncate(out.len() - d.below(out.len() + 1) / 4),
            _ => drop(out.splice(at.start..at.start, d.pick(words).chars())),
        }
    }
    out.into_iter().collect()
}
