//! الأعداد التي تُحسب بها الموترات (٦٤ بت و٣٢ بت)، ونواة ضرب المصفوفات، وتوزيع العمل على الخيوط.
//!
//! القاعدة: ٦٤ بت تعطي الناتج نفسه بالحرف على كل جهاز، و٣٢ بت تعطي أسرع ما في الجهاز، فقد
//! تختلف خانتها الأخيرة من جهاز إلى آخر. انظر `docs/DECISIONS/0041-single-precision.md`.

use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, DivAssign, Mul, Neg, Sub, SubAssign};
use std::sync::Mutex;

/// عدد يُخزَّن في موتر.
pub trait Num:
    Copy
    + PartialOrd
    + Send
    + Sync
    + 'static
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Neg<Output = Self>
    + AddAssign
    + SubAssign
    + DivAssign
    + Sum
{
    const ZERO: Self;
    const ONE: Self;
    /// كم عملية ضرب تستحق أن نوقظ لها الخيوط.
    const WORTH_THREADS: usize;

    fn of(x: f64) -> Self;
    fn wide(self) -> f64;
    fn powf(self, by: Self) -> Self;
    fn max(self, other: Self) -> Self;
    fn min(self, other: Self) -> Self;
    fn abs(self) -> Self;
    fn signum(self) -> Self;
    fn sqrt(self) -> Self;
    fn exp(self) -> Self;
    fn ln(self) -> Self;
    fn ln_1p(self) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
    fn atan(self) -> Self;
    fn tanh(self) -> Self;

    /// `out += a · b` بعد رصّ المصفوفتين. للكبير وحده، فالرص له ثمن.
    fn multiply_packed(a: Grid<Self>, b: Grid<Self>, out: &mut [Self], size: Size, hands: usize);
}

/// ما هو نفسه في النوعين.
macro_rules! same_in_both {
    ($t:ident) => {
        const ZERO: $t = 0.0;
        const ONE: $t = 1.0;
        same_in_both!($t: powf(by), max(other), min(other));
        same_in_both!($t: abs(), signum(), sqrt(), ln(), ln_1p(), sin(), cos(), atan());
    };
    ($t:ident: $($name:ident($($other:ident)?)),*) => {
        $(#[inline(always)]
        fn $name(self $(, $other: $t)?) -> $t {
            $t::$name(self $(, $other)?)
        })*
    };
}

impl Num for f64 {
    same_in_both!(f64);
    const WORTH_THREADS: usize = 1 << 20;

    #[inline(always)]
    fn of(x: f64) -> f64 {
        x
    }

    #[inline(always)]
    fn wide(self) -> f64 {
        self
    }

    fn exp(self) -> f64 {
        f64::exp(self)
    }

    fn tanh(self) -> f64 {
        f64::tanh(self)
    }

    fn multiply_packed(a: Grid<f64>, b: Grid<f64>, out: &mut [f64], size: Size, hands: usize) {
        packed::<f64, 2, 8>(a, b, out, size, hands, by_fours);
    }
}

impl Num for f32 {
    same_in_both!(f32);
    const WORTH_THREADS: usize = 1 << 22;

    #[inline(always)]
    fn of(x: f64) -> f32 {
        x as f32
    }

    #[inline(always)]
    fn wide(self) -> f64 {
        f64::from(self)
    }

    #[inline(always)]
    fn exp(self) -> f32 {
        exp32(self)
    }

    #[inline(always)]
    fn tanh(self) -> f32 {
        tanh32(self)
    }

    fn multiply_packed(a: Grid<f32>, b: Grid<f32>, out: &mut [f32], size: Size, hands: usize) {
        if FUSED {
            packed::<f32, 4, 16>(a, b, out, size, hands, one_by_one);
        } else {
            packed::<f32, 2, 8>(a, b, out, size, hands, by_fours);
        }
    }
}

/// الأسية بدقة ٣٢ بت، بلا تفرع ولا استدعاء، فيحسب المعالج منها أربعة معاً أو أكثر.
/// تختلف عن الصحيح بخانة أو خانتين من آخر العدد.
#[inline(always)]
fn exp32(x: f32) -> f32 {
    // إضافة هذا العدد تقرّب إلى أقرب صحيح، ويظهر الصحيح في آخر بتاته.
    const ROUND: f32 = 12_582_912.0;
    // ما بعد هذين فيضان إلى ما لا نهاية أو إلى الصفر.
    let near = if x > 89.0 { 89.0 } else { x };
    let near = if near < -104.0 { -104.0 } else { near };
    let moved = near * std::f32::consts::LOG2_E + ROUND;
    let whole = moved - ROUND;
    // نطرح لوغاريتم ٢ على جزأين، فلا تضيع خانات.
    let r = near - whole * 0.693_359_4 + whole * 2.121_944_4e-4;
    let p = 1.987_569_1e-4;
    let p = p * r + 1.398_199_9e-3;
    let p = p * r + 8.333_452e-3;
    let p = p * r + 4.166_579_6e-2;
    let p = p * r + 1.666_666_5e-1;
    let p = p * r + 0.5;
    let p = p * r * r + r + 1.0;
    // ٢ مرفوعة إلى الصحيح على ضربتين، فالواحدة لا تصل إلى أصغر الأعداد.
    let power = (moved.to_bits() as i32).wrapping_sub(ROUND.to_bits() as i32);
    let half = power >> 1;
    let up = |n: i32| f32::from_bits((n.wrapping_add(127) as u32) << 23);
    p * up(half) * up(power.wrapping_sub(half))
}

/// الظل الزائدي بدقة ٣٢ بت، بلا تفرع.
#[inline(always)]
fn tanh32(x: f32) -> f32 {
    let far = x.abs();
    let s = x * x;
    // قرب الصفر متسلسلة، فالطرح من ١ يضيع الخانات.
    let p = -5.704_988_7e-3;
    let p = p * s + 2.063_909e-2;
    let p = p * s - 5.373_971_6e-2;
    let p = p * s + 1.333_144_2e-1;
    let p = p * s - 3.333_328e-1;
    let near = (p * s * x + x).copysign(x);
    let big = (1.0 - 2.0 / (exp32(2.0 * far) + 1.0)).copysign(x);
    if far < 0.625 {
        near
    } else {
        big
    }
}

/// كم خيطاً نستعمل. وفي المتصفح خيط واحد.
pub fn hands() -> usize {
    if cfg!(web) {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(16))
}

/// يوزع أعمالاً على الخيوط: من ينتهي يأخذ التالي، فلا ينتظر السريع البطيء.
/// كل عمل يكتب في مكانه وحده، فالناتج لا يتغير بعدد الخيوط.
pub fn share<J: Send>(jobs: impl Iterator<Item = J> + Send, hands: usize, work: impl Fn(J) + Sync) {
    if hands < 2 {
        return jobs.for_each(work);
    }
    let jobs = Mutex::new(jobs);
    let turn = || loop {
        // لا يُمسك القفل إلا لأخذ العمل. ومن مات وهو يمسكه مات البرنامج معه.
        let job = jobs.lock().map_or(None, |mut jobs| jobs.next());
        match job {
            Some(job) => work(job),
            None => return,
        }
    };
    std::thread::scope(|s| {
        for _ in 1..hands {
            s.spawn(turn);
        }
        turn();
    });
}

/// مصفوفة تُقرأ من أعداد متتابعة: كم نتحرك للصف التالي، وللعمود التالي. فالمنقول قراءة أخرى لا نسخ.
#[derive(Clone, Copy)]
pub struct Grid<'a, T> {
    pub data: &'a [T],
    pub row: usize,
    pub column: usize,
}

/// مقاس الضرب: `rows × inside` في `inside × columns`.
#[derive(Clone, Copy)]
pub struct Size {
    pub rows: usize,
    pub inside: usize,
    pub columns: usize,
}

/// كم صفاً من الثانية نمر عليه معاً. من مضاعفات ٤، فلا يتغير ترتيب الجمع في ٦٤ بت.
const DEEP: usize = 256;

/// الضرب المرصوص: أعمدة الثانية شرائح عرضها `C`، وصفوف الأولى شرائح ارتفاعها `R`،
/// وكل شريحتين تلتقيان في ذاكرة المعالج القريبة.
fn packed<T: Num, const R: usize, const C: usize>(
    a: Grid<T>,
    b: Grid<T>,
    out: &mut [T],
    size: Size,
    hands: usize,
    kernel: impl Fn(&[[T; R]], &[[T; C]], &mut [[T; C]; R]) + Sync,
) {
    let Size {
        rows,
        inside,
        columns,
    } = size;
    let strips = columns.div_ceil(C);
    // شرائح الثانية كلها: لكل عمق، ثم لكل شريحة أعمدة، صفوفها بالترتيب.
    let mut tight = vec![[T::ZERO; C]; strips * inside];
    let packing = tight
        .chunks_mut(strips * DEEP)
        .enumerate()
        .flat_map(|(d, block)| {
            let deep = block.len() / strips;
            block
                .chunks_mut(deep)
                .enumerate()
                .map(move |(s, strip)| (d * DEEP, s * C, strip))
        });
    share(
        packing,
        if inside * columns < 1 << 18 { 1 } else { hands },
        |(top, left, strip): (usize, usize, &mut [[T; C]])| {
            let wide = C.min(columns - left);
            for (p, to) in strip.iter_mut().enumerate() {
                let from = &b.data[(top + p) * b.row + left * b.column..];
                if b.column == 1 {
                    to[..wide].copy_from_slice(&from[..wide]);
                } else {
                    for (to, x) in to[..wide].iter_mut().zip(from.iter().step_by(b.column)) {
                        *to = *x;
                    }
                }
            }
        },
    );
    // قطع صغيرة تكفي ليبقى لكل خيط ما يعمله، وكبيرة تكفي ليستحق رصها.
    let each = rows.div_ceil(hands * 3).next_multiple_of(R).clamp(R, 64);
    share(
        out.chunks_mut(each * columns).enumerate(),
        hands,
        |(at, out): (usize, &mut [T])| {
            let (first, here) = (at * each, out.len() / columns);
            let mut lines = vec![[T::ZERO; R]; here.div_ceil(R) * DEEP.min(inside)];
            for (d, block) in tight.chunks(strips * DEEP).enumerate() {
                let deep = block.len() / strips;
                for (s, strip) in lines.chunks_mut(deep).take(here.div_ceil(R)).enumerate() {
                    let high = R.min(here - s * R);
                    for (p, to) in strip.iter_mut().enumerate() {
                        for (r, to) in to[..high].iter_mut().enumerate() {
                            *to = a.data[(first + s * R + r) * a.row + (d * DEEP + p) * a.column];
                        }
                    }
                }
                for (c, strip) in block.chunks(deep).enumerate() {
                    let left = c * C;
                    let wide = C.min(columns - left);
                    for (s, out) in out.chunks_mut(R * columns).enumerate() {
                        let mut sums = [[T::ZERO; C]; R];
                        for (sums, out) in sums.iter_mut().zip(out.chunks(columns)) {
                            sums[..wide].copy_from_slice(&out[left..left + wide]);
                        }
                        kernel(&lines[s * deep..(s + 1) * deep], strip, &mut sums);
                        for (sums, out) in sums.iter().zip(out.chunks_mut(columns)) {
                            out[left..left + wide].copy_from_slice(&sums[..wide]);
                        }
                    }
                }
            }
        },
    );
}

/// تجمع أربعة صفوف معاً بترتيب [`multiply_rows`] نفسه، فالناتج هو هو بالحرف.
#[inline(always)]
fn by_fours<T: Num, const R: usize, const C: usize>(
    a: &[[T; R]],
    b: &[[T; C]],
    sums: &mut [[T; C]; R],
) {
    let ((fa, la), (fb, lb)) = (a.as_chunks::<4>(), b.as_chunks::<4>());
    let mut all = *sums;
    for (a, b) in fa.iter().zip(fb) {
        for (r, all) in all.iter_mut().enumerate() {
            for (c, to) in all.iter_mut().enumerate() {
                *to +=
                    a[0][r] * b[0][c] + a[1][r] * b[1][c] + a[2][r] * b[2][c] + a[3][r] * b[3][c];
            }
        }
    }
    for (a, b) in la.iter().zip(lb) {
        for (all, a) in all.iter_mut().zip(a) {
            for (to, b) in all.iter_mut().zip(b) {
                *to += *a * *b;
            }
        }
    }
    *sums = all;
}

/// هل يضرب المعالج ويجمع بتقريب واحد؟ حيث لا يعرف ذلك يُحسب ببرنامج بطيء جداً.
const FUSED: bool = cfg!(any(target_arch = "aarch64", target_feature = "fma"));

/// صفاً صفاً، بضرب وجمع في تقريب واحد. أسرع ما في ٣٢ بت حيث [`FUSED`].
#[inline(always)]
fn one_by_one<const R: usize, const C: usize>(
    a: &[[f32; R]],
    b: &[[f32; C]],
    sums: &mut [[f32; C]; R],
) {
    let mut all = *sums;
    for (a, b) in a.iter().zip(b) {
        for r in 0..R {
            for c in 0..C {
                all[r][c] = a[r].mul_add(b[c], all[r][c]);
            }
        }
    }
    *sums = all;
}

/// `out += a · b` لمصفوفات متتابعة، بلا رص: n×k في k×m.
fn multiply_rows<T: Num>(a: &[T], b: &[T], out: &mut [T], k: usize, m: usize) {
    for (row, out) in a.chunks_exact(k).zip(out.chunks_exact_mut(m)) {
        // أربعة صفوف معاً: قراءة وكتابة أقل للصف الناتج.
        let (fours, left) = row.as_chunks::<4>();
        let mut at = 0;
        for x in fours {
            let (b0, rest) = b[at..at + 4 * m].split_at(m);
            let (b1, rest) = rest.split_at(m);
            let (b2, b3) = rest.split_at(m);
            for ((((o, b0), b1), b2), b3) in out.iter_mut().zip(b0).zip(b1).zip(b2).zip(b3) {
                *o += x[0] * *b0 + x[1] * *b1 + x[2] * *b2 + x[3] * *b3;
            }
            at += 4 * m;
        }
        for x in left {
            for (o, b) in out.iter_mut().zip(&b[at..at + m]) {
                *o += *x * *b;
            }
            at += m;
        }
    }
}

/// هل يستحق هذا الضرب رص مصفوفتيه؟
pub fn worth_packing(size: Size) -> bool {
    size.rows >= 8 && size.columns >= 8 && size.rows * size.inside * size.columns >= 1 << 15
}

/// `out += a · b` لمصفوفتين متتابعتين.
pub fn multiply<T: Num>(a: &[T], b: &[T], out: &mut [T], size: Size, hands: usize) {
    let Size {
        rows,
        inside,
        columns,
    } = size;
    let work = rows * inside * columns;
    if work == 0 {
        return;
    }
    let hands = if work < T::WORTH_THREADS { 1 } else { hands };
    if worth_packing(size) {
        let a = Grid {
            data: a,
            row: inside,
            column: 1,
        };
        let b = Grid {
            data: b,
            row: columns,
            column: 1,
        };
        return T::multiply_packed(a, b, out, size, hands);
    }
    if hands < 2 || rows < 2 {
        return multiply_rows(a, b, out, inside, columns);
    }
    let each = rows.div_ceil(hands);
    share(
        a.chunks(each * inside).zip(out.chunks_mut(each * columns)),
        hands,
        |(a, out): (&[T], &mut [T])| multiply_rows(a, b, out, inside, columns),
    );
}

/// دالة ثقيلة على كل عنصر، تتوزع على الخيوط إن كثرت العناصر.
pub fn each<T: Num>(from: &[T], f: impl Fn(T) -> T + Sync) -> Vec<T> {
    const PART: usize = 1 << 14;
    if from.len() < 1 << 17 || hands() < 2 {
        return from.iter().map(|x| f(*x)).collect();
    }
    let mut out = vec![T::ZERO; from.len()];
    share(
        from.chunks(PART).zip(out.chunks_mut(PART)),
        hands(),
        |(from, out): (&[T], &mut [T])| {
            for (o, x) in out.iter_mut().zip(from) {
                *o = f(*x);
            }
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// أعداد متفرقة بين -١ و١، نفسها كل مرة.
    fn some<T: Num>(n: usize, seed: u64) -> Vec<T> {
        let mut at = seed;
        (0..n)
            .map(|_| {
                at = at
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                T::of((at >> 11) as f64 / (1u64 << 52) as f64 - 1.0)
            })
            .collect()
    }

    const SIZES: [(usize, usize, usize); 9] = [
        (8, 64, 64),
        (9, 257, 17),
        (33, 5, 300),
        (31, 1, 1100),
        (64, 259, 8),
        (70, 513, 23),
        (129, 130, 131),
        (200, 256, 40),
        (1, 600, 90),
    ];

    #[test]
    fn packing_does_not_change_a_single_bit_of_doubles() {
        for (rows, inside, columns) in SIZES {
            let (a, b) = (some(rows * inside, 1), some(inside * columns, 2));
            let mut plain: Vec<f64> = some(rows * columns, 3);
            let begin = plain.clone();
            multiply_rows(&a, &b, &mut plain, inside, columns);
            let size = Size {
                rows,
                inside,
                columns,
            };
            for hands in [1, 3, 8] {
                let mut out = begin.clone();
                let grid = |data, row| Grid {
                    data,
                    row,
                    column: 1,
                };
                f64::multiply_packed(grid(&a, inside), grid(&b, columns), &mut out, size, hands);
                let same = out
                    .iter()
                    .zip(&plain)
                    .all(|(x, y)| x.to_bits() == y.to_bits());
                assert!(same, "{rows}×{inside}×{columns} على {hands}");
            }
        }
    }

    #[test]
    fn singles_agree_with_doubles_and_with_any_number_of_threads() {
        for (rows, inside, columns) in SIZES {
            let (a, b) = (some::<f32>(rows * inside, 1), some(inside * columns, 2));
            let size = Size {
                rows,
                inside,
                columns,
            };
            let mut one = vec![0.0f32; rows * columns];
            multiply(&a, &b, &mut one, size, 1);
            let mut many = vec![0.0f32; rows * columns];
            multiply(&a, &b, &mut many, size, 5);
            assert_eq!(one, many);
            let up = |x: &[f32]| x.iter().map(|x| f64::from(*x)).collect::<Vec<_>>();
            let mut exact = vec![0.0f64; rows * columns];
            multiply_rows(&up(&a), &up(&b), &mut exact, inside, columns);
            for (x, y) in one.iter().zip(&exact) {
                assert!((f64::from(*x) - y).abs() < 1e-4, "{x} و{y}");
            }
        }
    }

    #[test]
    fn quick_functions_are_close_to_the_slow_ones() {
        for i in -110_000..=95_000 {
            let x = i as f32 / 1000.0;
            let (quick, slow) = (exp32(x), (f64::from(x)).exp() as f32);
            // قرب أصغر الأعداد تقل الخانات نفسها، فنقيس الفرق نفسه.
            let near = (quick - slow).abs() <= (slow * 3e-7).max(3e-45) || quick == slow;
            assert!(near, "أس {x}: {quick} و{slow}");
            let (quick, slow) = (tanh32(x), f64::from(x).tanh() as f32);
            assert!(
                (quick - slow).abs() <= slow.abs() * 4e-7,
                "ظل {x}: {quick} و{slow}"
            );
        }
        assert_eq!(exp32(f32::INFINITY), f32::INFINITY);
        assert_eq!(exp32(f32::NEG_INFINITY), 0.0);
        assert!(exp32(f32::NAN).is_nan() && tanh32(f32::NAN).is_nan());
        assert_eq!(tanh32(f32::INFINITY), 1.0);
        assert_eq!(tanh32(f32::NEG_INFINITY), -1.0);
        assert!(tanh32(-0.0).is_sign_negative());
    }
}
