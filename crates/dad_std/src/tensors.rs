//! حساب الموترات: مصفوفات بأي عدد من المحاور، أعدادها عشرية متتابعة في الذاكرة.
//!
//! الأعداد بدقة ٦٤ بت أو ٣٢ بت. والدوال هنا للنوعين، ونواة الضرب في `tensor_math.rs`.
//! الموتر لا يتغير بعد صنعه، إلا في دوال التدريب التي تعدّل الأوزان في مكانها.
//! تتبّع التدرج وما يراه المستخدم في `std/موترات.dad`.

use crate::tensor_math::{each, hands, multiply, share, worth_packing, Grid, Num, Size};
use dad_macros::dad_module;
use dad_span::{eastern, to_eastern};
use std::rc::Rc;

#[derive(Clone)]
pub struct Tensor<T = f64> {
    pub shape: Vec<usize>,
    pub data: Rc<Vec<T>>,
}

/// موتر كما يراه البرنامج: بإحدى الدقتين.
#[derive(Clone)]
pub enum Any {
    Wide(Tensor<f64>),
    Small(Tensor<f32>),
}

impl From<Tensor<f64>> for Any {
    fn from(t: Tensor<f64>) -> Any {
        Any::Wide(t)
    }
}

impl From<Tensor<f32>> for Any {
    fn from(t: Tensor<f32>) -> Any {
        Any::Small(t)
    }
}

/// الحساب نفسه على موتر بأي دقة: `on!(t => ...)`، وداخله `t` موتر معروف النوع.
macro_rules! on {
    ($t:ident => $do:expr) => {
        match &$t {
            Any::Wide($t) => $do,
            Any::Small($t) => $do,
        }
    };
    // موتران. إن اختلفا فبدقة ٣٢ بت: لا يختارها إلا من أراد السرعة، و٦٤ هي ما يُكتب بلا قصد.
    ($a:ident, $b:ident => $do:expr) => {
        match (&$a, &$b) {
            (Any::Wide($a), Any::Wide($b)) => $do,
            _ => {
                let ($a, $b) = (&$a.small(), &$b.small());
                $do
            }
        }
    };
}

impl Any {
    pub fn shape(&self) -> &[usize] {
        match self {
            Any::Wide(t) => &t.shape,
            Any::Small(t) => &t.shape,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Any::Wide(t) => t.data.len(),
            Any::Small(t) => t.data.len(),
        }
    }

    /// كم بتاً في كل عدد.
    pub fn bits(&self) -> usize {
        match self {
            Any::Wide(_) => 64,
            Any::Small(_) => 32,
        }
    }

    pub fn wide(&self) -> Tensor<f64> {
        match self {
            Any::Wide(t) => t.clone(),
            Any::Small(t) => t.turned(),
        }
    }

    pub fn small(&self) -> Tensor<f32> {
        match self {
            Any::Wide(t) => t.turned(),
            Any::Small(t) => t.clone(),
        }
    }

    /// بدقة يطلبها البرنامج.
    fn turned(&self, bits: i64) -> Made<Any> {
        match bits {
            64 => Ok(self.wide().into()),
            32 => Ok(self.small().into()),
            _ => Err(format!("الدقة ٦٤ أو ٣٢ بتاً، لا {}", number(bits as f64))),
        }
    }

    /// بدقة موتر آخر.
    pub fn like(&self, other: &Any) -> Any {
        match other {
            Any::Wide(_) => self.wide().into(),
            Any::Small(_) => self.small().into(),
        }
    }
}

/// ما لا يصلح، برسالة للمستخدم.
type Made<T> = Result<T, String>;

/// أكبر موتر نقبله: ٢ غيغابايت.
const MOST: usize = 1 << 28;

pub fn shown(shape: &[usize]) -> String {
    let all: Vec<_> = shape.iter().map(|n| eastern(*n)).collect();
    format!("[{}]", all.join("، "))
}

pub fn size(shape: &[usize]) -> Made<usize> {
    shape
        .iter()
        .try_fold(1usize, |all, n| all.checked_mul(*n))
        .filter(|n| *n <= MOST)
        .ok_or_else(|| format!("الشكل {} أكبر من المسموح", shown(shape)))
}

impl<T: Num> Tensor<T> {
    pub fn new(shape: Vec<usize>, data: Vec<T>) -> Self {
        debug_assert_eq!(shape.iter().product::<usize>(), data.len());
        Tensor {
            shape,
            data: Rc::new(data),
        }
    }

    pub fn of(shape: Vec<usize>, data: Vec<T>) -> Made<Self> {
        if size(&shape)? != data.len() {
            return Err(format!(
                "الشكل {} يحتاج {} عنصراً، والأعداد {}",
                shown(&shape),
                eastern(size(&shape)?),
                eastern(data.len())
            ));
        }
        Ok(Tensor::new(shape, data))
    }

    /// موقع محور قد يُعدّ من الآخر.
    pub fn axis(&self, axis: i64) -> Made<usize> {
        let n = self.shape.len() as i64;
        let at = if axis < 0 { axis + n } else { axis };
        if (0..n).contains(&at) {
            return Ok(at as usize);
        }
        Err(format!(
            "لا محور رقمه {}{} في الشكل {}",
            if axis < 0 { "-" } else { "" },
            eastern(axis.unsigned_abs() as usize),
            shown(&self.shape)
        ))
    }

    /// (ما قبل المحور، طوله، ما بعده).
    fn around(&self, axis: usize) -> (usize, usize, usize) {
        (
            self.shape[..axis].iter().product(),
            self.shape[axis],
            self.shape[axis + 1..].iter().product(),
        )
    }

    /// الأعداد نفسها بدقة أخرى.
    fn turned<U: Num>(&self) -> Tensor<U> {
        Tensor::new(
            self.shape.clone(),
            self.data.iter().map(|x| U::of(x.wide())).collect(),
        )
    }

    /// دالة ثقيلة على كل عنصر، فقد تتوزع على الخيوط.
    pub fn each(&self, f: impl Fn(T) -> T + Sync) -> Self {
        Tensor::new(self.shape.clone(), each(&self.data, f))
    }

    /// `هذا × scale + from × by` في مكانه. و`false` إن اختلف الشكلان.
    fn add_scaled(&mut self, from: &Self, by: f64, scale: f64) -> bool {
        if self.shape != from.shape {
            return false;
        }
        let (by, scale) = (T::of(by), T::of(scale));
        for (a, b) in Rc::make_mut(&mut self.data)
            .iter_mut()
            .zip(from.data.iter())
        {
            *a = *a * scale + *b * by;
        }
        true
    }

    pub fn map(&self, f: impl Fn(T) -> T) -> Self {
        Tensor::new(
            self.shape.clone(),
            self.data.iter().map(|x| f(*x)).collect(),
        )
    }

    pub fn reshaped(&self, shape: Vec<usize>) -> Made<Self> {
        if size(&shape)? != self.data.len() {
            return Err(format!(
                "الشكل {} لا يتسع لعناصر الشكل {}",
                shown(&shape),
                shown(&self.shape)
            ));
        }
        Ok(Tensor {
            shape,
            data: self.data.clone(),
        })
    }
}

/// الشكل الذي يتمدد إليه الاثنان: المحاور تُقابَل من الآخر، والواحد يتمدد.
pub fn together(a: &[usize], b: &[usize]) -> Made<Vec<usize>> {
    let n = a.len().max(b.len());
    let at = |s: &[usize], i: usize| (i + s.len()).checked_sub(n).map_or(1, |i| s[i]);
    (0..n)
        .map(|i| match (at(a, i), at(b, i)) {
            (x, y) if x == y => Ok(x),
            (1, y) => Ok(y),
            (x, 1) => Ok(x),
            _ => Err(format!("الشكلان {} و{} لا يتوافقان", shown(a), shown(b))),
        })
        .collect()
}

/// خطوة كل محور من `shape` حين يُقرأ كأنه بالشكل `wide`. المتمدد خطوته صفر.
fn steps(shape: &[usize], wide: &[usize]) -> Vec<usize> {
    let mut all = vec![0; wide.len()];
    let skip = wide.len() - shape.len();
    let mut step = 1;
    for i in (0..shape.len()).rev() {
        if shape[i] != 1 {
            all[skip + i] = step;
        }
        step *= shape[i];
    }
    all
}

/// يمر على كل مواقع `wide` بالترتيب، ومع كل صف أخير بداية القراءة من كل مصدر.
fn rows<const N: usize>(wide: &[usize], by: [&[usize]; N], mut f: impl FnMut([usize; N])) {
    let outer = &wide[..wide.len().saturating_sub(1)];
    if wide.contains(&0) {
        return;
    }
    let mut at = vec![0; outer.len()];
    let mut from = [0; N];
    loop {
        f(from);
        let mut i = outer.len();
        loop {
            if i == 0 {
                return;
            }
            i -= 1;
            at[i] += 1;
            for (from, by) in from.iter_mut().zip(by) {
                *from += by[i];
            }
            if at[i] < outer[i] {
                break;
            }
            for (from, by) in from.iter_mut().zip(by) {
                *from -= by[i] * outer[i];
            }
            at[i] = 0;
        }
    }
}

pub fn zip<T: Num>(a: &Tensor<T>, b: &Tensor<T>, f: impl Fn(T, T) -> T) -> Made<Tensor<T>> {
    if a.shape == b.shape {
        let data = a.data.iter().zip(b.data.iter()).map(|(x, y)| f(*x, *y));
        return Ok(Tensor::new(a.shape.clone(), data.collect()));
    }
    let wide = together(&a.shape, &b.shape)?;
    let mut out = Vec::with_capacity(size(&wide)?);
    let (sa, sb) = (steps(&a.shape, &wide), steps(&b.shape, &wide));
    let last = wide.last().copied().unwrap_or(1);
    let (la, lb) = (
        sa.last().copied().unwrap_or(0),
        sb.last().copied().unwrap_or(0),
    );
    rows(&wide, [&sa, &sb], |[x, y]| match (la, lb) {
        (1, 1) => out.extend(
            a.data[x..x + last]
                .iter()
                .zip(&b.data[y..y + last])
                .map(|(x, y)| f(*x, *y)),
        ),
        (1, _) => out.extend(a.data[x..x + last].iter().map(|x| f(*x, b.data[y]))),
        (_, 1) => out.extend(b.data[y..y + last].iter().map(|y| f(a.data[x], *y))),
        _ => out.extend(std::iter::repeat_n(f(a.data[x], b.data[y]), last)),
    });
    Ok(Tensor::new(wide, out))
}

pub fn widened<T: Num>(a: &Tensor<T>, shape: &[usize]) -> Made<Tensor<T>> {
    if together(&a.shape, shape)? != shape {
        return Err(format!(
            "الشكل {} لا يتمدد إلى {}",
            shown(&a.shape),
            shown(shape)
        ));
    }
    let empty = Tensor::new(shape.to_vec(), vec![T::ZERO; size(shape)?]);
    zip(a, &empty, |x, _| x)
}

/// عكس التمديد: يجمع ما تمدد حتى يعود الشكل. هذا تدرج التمديد.
pub fn gathered<T: Num>(a: &Tensor<T>, shape: &[usize]) -> Made<Tensor<T>> {
    if a.shape == shape {
        return Ok(a.clone());
    }
    if together(shape, &a.shape)? != a.shape {
        return Err(format!(
            "الشكل {} لا ينضم إلى {}",
            shown(&a.shape),
            shown(shape)
        ));
    }
    let mut out = vec![T::ZERO; size(shape)?];
    let to = steps(shape, &a.shape);
    let last = a.shape.last().copied().unwrap_or(1);
    let step = to.last().copied().unwrap_or(0);
    let mut from = a.data.chunks_exact(last.max(1));
    rows(&a.shape, [&to], |[at]| {
        let Some(row) = from.next() else { return };
        if step == 1 {
            add(&mut out[at..at + last], row);
        } else {
            out[at] += row.iter().copied().sum::<T>();
        }
    });
    Ok(Tensor::new(shape.to_vec(), out))
}

fn add<T: Num>(to: &mut [T], from: &[T]) {
    for (a, b) in to.iter_mut().zip(from) {
        *a += *b;
    }
}

pub fn permuted<T: Num>(a: &Tensor<T>, axes: &[usize]) -> Made<Tensor<T>> {
    let n = a.shape.len();
    let mut seen = vec![false; n];
    let fits = axes.len() == n
        && axes
            .iter()
            .all(|i| *i < n && !std::mem::replace(&mut seen[*i], true));
    if !fits {
        return Err(format!(
            "ترتيب المحاور يذكر كل محور من الشكل {} مرة واحدة",
            shown(&a.shape)
        ));
    }
    let shape: Vec<_> = axes.iter().map(|i| a.shape[*i]).collect();
    let mut own = vec![1; n];
    for i in (0..n.saturating_sub(1)).rev() {
        own[i] = own[i + 1] * a.shape[i + 1];
    }
    let by: Vec<_> = axes.iter().map(|i| own[*i]).collect();
    let mut out = Vec::with_capacity(a.data.len());
    let (last, step) = (
        shape.last().copied().unwrap_or(1),
        by.last().copied().unwrap_or(1),
    );
    rows(&shape, [&by], |[at]| {
        out.extend((0..last).map(|i| a.data[at + i * step]));
    });
    Ok(Tensor::new(shape, out))
}

fn flipped<T: Num>(rows: usize, columns: usize, from: &[T]) -> Vec<T> {
    // مربعات صغيرة، فلا يقفز المعالج في الذاكرة مع كل عدد.
    const SIDE: usize = 16;
    let mut out = vec![T::ZERO; from.len()];
    for top in (0..rows).step_by(SIDE) {
        for left in (0..columns).step_by(SIDE) {
            for r in top..rows.min(top + SIDE) {
                for c in left..columns.min(left + SIDE) {
                    out[c * rows + r] = from[r * columns + c];
                }
            }
        }
    }
    out
}

/// ضرب مصفوفات. ما قبل آخر محورين دفعات تتمدد. ويُضرب المنقول إن طُلب.
pub fn product<T: Num>(
    a: &Tensor<T>,
    b: &Tensor<T>,
    flip_a: bool,
    flip_b: bool,
) -> Made<Tensor<T>> {
    if a.shape.len() < 2 || b.shape.len() < 2 {
        return Err(format!(
            "ضرب المصفوفات يحتاج محورين على الأقل، لا {} و{}",
            shown(&a.shape),
            shown(&b.shape)
        ));
    }
    let split = |s: &[usize], flip: bool| {
        let (outer, inner) = s.split_at(s.len() - 2);
        let (r, c) = (inner[0], inner[1]);
        (outer.to_vec(), if flip { (c, r) } else { (r, c) })
    };
    let (outer_a, (n, k)) = split(&a.shape, flip_a);
    let (outer_b, (k2, m)) = split(&b.shape, flip_b);
    if k != k2 {
        return Err(format!(
            "لا يُضرب {}×{} في {}×{}: أعمدة الأول غير صفوف الثاني",
            eastern(n),
            eastern(k),
            eastern(k2),
            eastern(m)
        ));
    }
    let outer = together(&outer_a, &outer_b)?;
    let mut shape = outer.clone();
    shape.extend([n, m]);
    let mut out = vec![T::ZERO; size(&shape)?];
    let one = Size {
        rows: n,
        inside: k,
        columns: m,
    };
    let count = |s: &[usize]| s.iter().product::<usize>();
    if (flip_a || flip_b) && count(&outer) == 1 && worth_packing(one) {
        // الرص يقرأ بأي ترتيب، فلا ننقل المصفوفة قبله.
        let hands = if n * k * m < T::WORTH_THREADS {
            1
        } else {
            hands()
        };
        let grid = |data, flip, r, c| Grid {
            data,
            row: if flip { 1 } else { c },
            column: if flip { r } else { 1 },
        };
        let (a, b) = (grid(&a.data, flip_a, n, k), grid(&b.data, flip_b, k, m));
        T::multiply_packed(a, b, &mut out, one, hands);
        return Ok(Tensor::new(shape, out));
    }
    let turn = |t: &Tensor<T>, flip: bool, r: usize, c: usize| -> Rc<Vec<T>> {
        if !flip {
            return t.data.clone();
        }
        let one = (r * c).max(1);
        Rc::new(
            t.data
                .chunks_exact(one)
                .flat_map(|x| flipped(c, r, x))
                .collect(),
        )
    };
    let (da, db) = (turn(a, flip_a, n, k), turn(b, flip_b, k, m));
    if count(&outer_b) == 1 && outer_a == outer {
        // دفعات في مصفوفة واحدة هي مصفوفة واحدة طويلة.
        let all = Size {
            rows: n * count(&outer),
            ..one
        };
        multiply(&da, &db, &mut out, all, hands());
        return Ok(Tensor::new(shape, out));
    }
    if out.is_empty() {
        return Ok(Tensor::new(shape, out));
    }
    let (sa, sb) = (steps(&outer_a, &outer), steps(&outer_b, &outer));
    let mut wide = outer;
    wide.push(1);
    let mut pairs = vec![];
    rows(&wide, [&sa, &sb], |from| pairs.push(from));
    // دفعات كثيرة صغيرة: كل خيط يأخذ دفعات كاملة. وقليلة كبيرة: كل ضرب يوزع نفسه.
    let spread = pairs.len() >= hands() && n * k * m * pairs.len() >= T::WORTH_THREADS;
    let (outside, within) = if spread { (hands(), 1) } else { (1, hands()) };
    let (da, db) = (da.as_slice(), db.as_slice());
    share(
        pairs.iter().zip(out.chunks_exact_mut(n * m)),
        outside,
        |([x, y], to): (&[usize; 2], &mut [T])| {
            let (a, b) = (&da[x * n * k..][..n * k], &db[y * k * m..][..k * m]);
            multiply(a, b, to, one, within);
        },
    );
    Ok(Tensor::new(shape, out))
}

/// يحل `a · x = b` في مكانه بحذف غاوس، ويبقى الحل في `b`. لا حل واحداً إن رجع `false`.
fn solve_one(a: &mut [f64], b: &mut [f64], n: usize, m: usize) -> bool {
    // ما هو أصغر من هذا بقايا تقريب، لا عدد.
    let most = a.iter().fold(0.0f64, |most, x| most.max(x.abs()));
    let least = most * f64::EPSILON * n as f64;
    for i in 0..n {
        let mut best = i;
        for r in i + 1..n {
            if a[r * n + i].abs() > a[best * n + i].abs() {
                best = r;
            }
        }
        if best != i {
            let (up, down) = a.split_at_mut(best * n);
            up[i * n..(i + 1) * n].swap_with_slice(&mut down[..n]);
            let (up, down) = b.split_at_mut(best * m);
            up[i * m..(i + 1) * m].swap_with_slice(&mut down[..m]);
        }
        let lead = a[i * n + i];
        // وما ليس عدداً لا يكون محوراً أيضاً.
        if lead.is_nan() || lead.is_infinite() || lead.abs() <= least {
            return false;
        }
        let (up, down) = a.split_at_mut((i + 1) * n);
        let row = &up[i * n + i + 1..];
        let (solved, left) = b.split_at_mut((i + 1) * m);
        let from = &solved[i * m..];
        for (r, line) in down.chunks_exact_mut(n).enumerate() {
            let by = line[i] / lead;
            if by == 0.0 {
                continue;
            }
            for (x, y) in line[i + 1..].iter_mut().zip(row) {
                *x -= by * y;
            }
            for (x, y) in left[r * m..(r + 1) * m].iter_mut().zip(from) {
                *x -= by * y;
            }
        }
    }
    for i in (0..n).rev() {
        let (up, down) = b.split_at_mut((i + 1) * m);
        let to = &mut up[i * m..];
        for r in i + 1..n {
            let by = a[i * n + r];
            for (x, y) in to.iter_mut().zip(&down[(r - i - 1) * m..(r - i) * m]) {
                *x -= by * y;
            }
        }
        for x in to {
            *x /= a[i * n + i];
        }
    }
    true
}

/// يحل جمل المعادلات `a · x = b`، وبغير `b` يعطي مقلوب `a`. ما قبل آخر محورين دفعات.
/// ولا ناتج إن لم يكن لواحدة منها حل واحد.
pub fn solved(a: &Tensor, b: Option<&Tensor>) -> Made<Option<Tensor>> {
    let (outer, n) = match a.shape.as_slice() {
        [outer @ .., n, k] if n == k => (outer, *n),
        _ => {
            return Err(format!("تلزم مصفوفة مربعة، لا {}", shown(&a.shape)));
        }
    };
    let (shape, m) = match b {
        None => (a.shape.clone(), n),
        Some(b) => match b.shape.as_slice() {
            [same @ .., k, m] if same == outer && *k == n => (b.shape.clone(), *m),
            _ => {
                return Err(format!(
                    "الثوابت {} لا تناسب المعادلات {}",
                    shown(&b.shape),
                    shown(&a.shape)
                ));
            }
        },
    };
    let mut left = a.data.to_vec();
    let mut out = match b {
        Some(b) => b.data.to_vec(),
        None => {
            let mut out = vec![0.0; a.data.len()];
            for one in out.chunks_exact_mut((n * n).max(1)) {
                one.iter_mut().step_by(n + 1).for_each(|x| *x = 1.0);
            }
            out
        }
    };
    if n > 0 && m > 0 {
        let systems = left.chunks_exact_mut(n * n);
        for (a, b) in systems.zip(out.chunks_exact_mut(n * m)) {
            if !solve_one(a, b, n, m) {
                return Ok(None);
            }
        }
    }
    Ok(Some(Tensor::new(shape, out)))
}

/// يضم محوراً كاملاً: `start` ثم `f` على عناصره.
/// والحساب بدقة ٦٤ بت دائماً، فمجموع أعداد كثيرة لا يضيع خاناته.
pub fn folded<T: Num>(
    a: &Tensor<T>,
    axis: usize,
    keep: bool,
    start: f64,
    f: impl Fn(f64, f64) -> f64,
) -> Tensor<T> {
    let (before, n, after) = a.around(axis);
    let mut out = vec![start; before * after];
    for (i, block) in a.data.chunks_exact((n * after).max(1)).enumerate() {
        let to = &mut out[i * after..(i + 1) * after];
        for row in block.chunks_exact(after.max(1)) {
            for (o, x) in to.iter_mut().zip(row) {
                *o = f(*o, x.wide());
            }
        }
    }
    let mut shape = a.shape.clone();
    if keep {
        shape[axis] = 1;
    } else {
        shape.remove(axis);
    }
    Tensor::new(shape, out.into_iter().map(T::of).collect())
}

/// موقع الأكبر في محور. وعند التساوي الأول.
pub fn largest_at<T: Num>(a: &Tensor<T>, axis: usize) -> Tensor {
    let (before, n, after) = a.around(axis);
    let mut out = Vec::with_capacity(before * after);
    for b in 0..before {
        for c in 0..after {
            let at = |i: usize| a.data[(b * n + i) * after + c];
            let best = (1..n).fold(0, |best, i| if at(i) > at(best) { i } else { best });
            out.push(best as f64);
        }
    }
    let mut shape = a.shape.clone();
    shape.remove(axis);
    Tensor::new(shape, out)
}

pub fn slice<T: Num>(a: &Tensor<T>, axis: usize, from: usize, to: usize) -> Made<Tensor<T>> {
    let (_, n, after) = a.around(axis);
    if from > to || to > n {
        return Err(format!(
            "الشريحة من {} إلى {} خارج محور طوله {}",
            eastern(from),
            eastern(to),
            eastern(n)
        ));
    }
    let mut out = vec![];
    for block in a.data.chunks_exact((n * after).max(1)) {
        out.extend_from_slice(&block[from * after..to * after]);
    }
    let mut shape = a.shape.clone();
    shape[axis] = to - from;
    Tensor::of(shape, out)
}

/// أصفار بالشكل `shape`، وفيها `a` من الموقع `from`. هذا تدرج الشريحة.
pub fn placed<T: Num>(a: &Tensor<T>, shape: &[usize], axis: usize, from: usize) -> Made<Tensor<T>> {
    let mut out = vec![T::ZERO; size(shape)?];
    let (_, n, after) = a.around(axis);
    let whole = shape[axis] * after;
    if from + n > shape[axis] || a.data.len() * shape[axis] != out.len() * n {
        return Err("الشريحة لا تقع داخل الشكل".to_owned());
    }
    for (to, row) in out
        .chunks_exact_mut(whole.max(1))
        .zip(a.data.chunks_exact((n * after).max(1)))
    {
        to[from * after..(from + n) * after].copy_from_slice(row);
    }
    Ok(Tensor::new(shape.to_vec(), out))
}

pub fn joined<T: Num>(all: &[Tensor<T>], axis: usize) -> Made<Tensor<T>> {
    let first = &all[0];
    let mut shape = first.shape.clone();
    shape[axis] = 0;
    for t in all {
        let same = t.shape.len() == shape.len()
            && (0..shape.len()).all(|i| i == axis || t.shape[i] == shape[i]);
        if !same {
            return Err(format!(
                "الشكلان {} و{} لا يلتصقان على المحور {}",
                shown(&first.shape),
                shown(&t.shape),
                eastern(axis)
            ));
        }
        shape[axis] += t.shape[axis];
    }
    let mut out = Vec::with_capacity(size(&shape)?);
    let (before, _, _) = first.around(axis);
    for b in 0..before {
        for t in all {
            let one = t.data.len() / before;
            out.extend_from_slice(&t.data[b * one..(b + 1) * one]);
        }
    }
    Ok(Tensor::new(shape, out))
}

/// أعداد الموتر مواقع صحيحة أصغر من `n`.
fn places(at: &Any, n: usize) -> Made<Vec<usize>> {
    at.wide()
        .data
        .iter()
        .map(|x| {
            if x.fract() == 0.0 && *x >= 0.0 && *x < n as f64 {
                return Ok(*x as usize);
            }
            Err(format!(
                "الموقع {} ليس عدداً صحيحاً من ٠ إلى {}",
                number(*x),
                eastern(n.saturating_sub(1))
            ))
        })
        .collect()
}

/// صفوف من `a` بمواقعها.
pub fn picked<T: Num>(a: &Tensor<T>, at: &Any) -> Made<Tensor<T>> {
    let Some((n, rest)) = a.shape.split_first() else {
        return Err("موتر بلا محاور ليس فيه صفوف".to_owned());
    };
    let one: usize = rest.iter().product();
    let mut shape = at.shape().to_vec();
    shape.extend(rest);
    let mut out = Vec::with_capacity(size(&shape)?);
    for i in places(at, *n)? {
        out.extend_from_slice(&a.data[i * one..(i + 1) * one]);
    }
    Ok(Tensor::new(shape, out))
}

/// يجمع كل صف في مكانه. هذا تدرج [`picked`].
pub fn scattered<T: Num>(rows: &Tensor<T>, at: &Any, shape: &[usize]) -> Made<Tensor<T>> {
    let mut out = vec![T::ZERO; size(shape)?];
    let n = shape.first().copied().unwrap_or(0);
    let one = out.len() / n.max(1);
    if rows.data.len() != at.len() * one {
        return Err("عدد الصفوف غير عدد مواقعها".to_owned());
    }
    for (k, i) in places(at, n)?.into_iter().enumerate() {
        add(
            &mut out[i * one..(i + 1) * one],
            &rows.data[k * one..(k + 1) * one],
        );
    }
    Ok(Tensor::new(shape.to_vec(), out))
}

/// احتمالات على آخر محور، أو لوغاريتمها.
pub fn softmax<T: Num>(a: &Tensor<T>, log: bool) -> Made<Tensor<T>> {
    let n = match a.shape.last() {
        Some(n) if *n > 0 => *n,
        _ => return Err("لا فئات في الموتر".to_owned()),
    };
    let mut out = a.data.to_vec();
    for row in out.chunks_exact_mut(n) {
        // نطرح الأكبر، فلا يفيض الأس.
        let top = row.iter().copied().fold(-T::ONE / T::ZERO, T::max);
        if log {
            let all = row.iter().map(|x| (*x - top).exp()).sum::<T>().ln();
            row.iter_mut().for_each(|x| *x -= top + all);
        } else {
            row.iter_mut().for_each(|x| *x = (*x - top).exp());
            let all: T = row.iter().copied().sum();
            row.iter_mut().for_each(|x| *x /= all);
        }
    }
    Ok(Tensor::new(a.shape.clone(), out))
}

/// عدد كما تطبعه اللغة: أرقام مشرقية وفاصلة عشرية عربية.
fn number(x: f64) -> String {
    to_eastern(&x.to_string()).replace('.', "٫")
}

/// تقريب GELU بالظل الزائدي، كما في GPT-2.
#[inline(always)]
fn gelu_inside<T: Num>(x: T) -> (T, T) {
    let k = T::of(std::f64::consts::FRAC_2_SQRT_PI * std::f64::consts::FRAC_1_SQRT_2);
    let inside = k * (x + T::of(0.044_715) * x * x * x);
    (inside.tanh(), k * (T::ONE + T::of(3.0 * 0.044_715) * x * x))
}

#[inline(always)]
fn gelu<T: Num>(x: T) -> T {
    T::of(0.5) * x * (T::ONE + gelu_inside(x).0)
}

#[inline(always)]
fn gelu_slope<T: Num>(x: T) -> T {
    let (t, inside) = gelu_inside(x);
    let half = T::of(0.5);
    half * (T::ONE + t) + half * x * (T::ONE - t * t) * inside
}

/// متوسط خسارة اختيار الفئة، وتدرجه. هدف سالب يُتجاهل.
pub fn class_loss<T: Num>(scores: &Tensor<T>, wanted: &Tensor) -> Made<(f64, Tensor<T>)> {
    let n = scores.shape.last().copied().unwrap_or(0);
    if n == 0 || scores.data.len() != wanted.data.len() * n {
        return Err(format!(
            "الدرجات {} والأهداف {} لا تتوافق: هدف واحد لكل صف",
            shown(&scores.shape),
            shown(&wanted.shape)
        ));
    }
    let logs = softmax(scores, true)?;
    let mut change = vec![T::ZERO; scores.data.len()];
    let counted = wanted.data.iter().filter(|x| **x >= 0.0).count();
    if counted == 0 {
        return Err("لا هدف نقيس عليه".to_owned());
    }
    let each = 1.0 / counted as f64;
    let mut loss = 0.0;
    for ((row, to), want) in logs
        .data
        .chunks_exact(n)
        .zip(change.chunks_exact_mut(n))
        .zip(wanted.data.iter())
    {
        if *want < 0.0 {
            continue;
        }
        if want.fract() != 0.0 || *want >= n as f64 {
            return Err(format!(
                "الهدف {} ليس رقم فئة من ٠ إلى {}",
                number(*want),
                eastern(n - 1)
            ));
        }
        let want = *want as usize;
        loss -= row[want].wide() * each;
        for (to, x) in to.iter_mut().zip(row) {
            *to = x.exp() * T::of(each);
        }
        to[want] -= T::of(each);
    }
    Ok((loss, Tensor::new(scores.shape.clone(), change)))
}

/// مقاسات الالتفاف: (الصور، القنوات، الارتفاع، العرض) و(النوى، القنوات، ارتفاع النواة، عرضها).
struct Sizes {
    images: usize,
    channels: usize,
    high: usize,
    wide: usize,
    kernels: usize,
    kh: usize,
    kw: usize,
    out_h: usize,
    out_w: usize,
}

fn sizes<T>(x: &Tensor<T>, w: &Tensor<T>, step: usize, pad: usize) -> Made<Sizes> {
    let ([images, channels, high, wide], [kernels, c2, kh, kw]) =
        (x.shape.as_slice(), w.shape.as_slice())
    else {
        return Err(format!(
            "الالتفاف يحتاج صوراً بأربعة محاور (صور، قنوات، ارتفاع، عرض)، لا {} مع نوى {}",
            shown(&x.shape),
            shown(&w.shape)
        ));
    };
    if channels != c2 {
        return Err(format!(
            "قنوات الصور {} وقنوات النوى {}",
            eastern(*channels),
            eastern(*c2)
        ));
    }
    if step == 0 || *kh == 0 || *kw == 0 || high + 2 * pad < *kh || wide + 2 * pad < *kw {
        return Err(format!(
            "النواة {} أكبر من الصورة {}، أو الخطوة صفر",
            shown(&w.shape),
            shown(&x.shape)
        ));
    }
    Ok(Sizes {
        images: *images,
        channels: *channels,
        high: *high,
        wide: *wide,
        kernels: *kernels,
        kh: *kh,
        kw: *kw,
        out_h: (high + 2 * pad - kh) / step + 1,
        out_w: (wide + 2 * pad - kw) / step + 1,
    })
}

/// كل نافذة من الصورة صف: (مواقع النوافذ) × (قنوات × نواة). فالالتفاف ضرب مصفوفات.
fn windows<T: Num>(x: &[T], s: &Sizes, step: usize, pad: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(s.out_h * s.out_w * s.channels * s.kh * s.kw);
    each_place(s, step, pad, |at| out.push(at.map_or(T::ZERO, |at| x[at])));
    out
}

/// موقع كل خانة من كل نافذة في الصورة، أو None في الحشو.
fn each_place(s: &Sizes, step: usize, pad: usize, mut f: impl FnMut(Option<usize>)) {
    for top in 0..s.out_h {
        for left in 0..s.out_w {
            for c in 0..s.channels {
                for i in 0..s.kh {
                    let row = (top * step + i).checked_sub(pad).filter(|r| *r < s.high);
                    for j in 0..s.kw {
                        let column = (left * step + j).checked_sub(pad).filter(|c| *c < s.wide);
                        f(row.zip(column).map(|(r, k)| (c * s.high + r) * s.wide + k));
                    }
                }
            }
        }
    }
}

pub fn convolved<T: Num>(x: &Tensor<T>, w: &Tensor<T>, step: usize, pad: usize) -> Made<Tensor<T>> {
    let s = sizes(x, w, step, pad)?;
    let (places, inside) = (s.out_h * s.out_w, s.channels * s.kh * s.kw);
    let shape = vec![s.images, s.kernels, s.out_h, s.out_w];
    let mut out = vec![T::ZERO; size(&shape)?];
    let one = s.channels * s.high * s.wide;
    for (x, out) in x
        .data
        .chunks_exact(one)
        .zip(out.chunks_exact_mut((s.kernels * places).max(1)))
    {
        let seen = flipped(places, inside, &windows(x, &s, step, pad));
        let size = Size {
            rows: s.kernels,
            inside,
            columns: places,
        };
        multiply(&w.data, &seen, out, size, hands());
    }
    Ok(Tensor::new(shape, out))
}

/// تدرج الصور وتدرج النوى، من تدرج الناتج.
pub fn convolved_back<T: Num>(
    x: &Tensor<T>,
    w: &Tensor<T>,
    change: &Tensor<T>,
    step: usize,
    pad: usize,
) -> Made<(Tensor<T>, Tensor<T>)> {
    let s = sizes(x, w, step, pad)?;
    let (places, inside) = (s.out_h * s.out_w, s.channels * s.kh * s.kw);
    if change.shape != [s.images, s.kernels, s.out_h, s.out_w] {
        return Err("تدرج الالتفاف بغير شكل ناتجه".to_owned());
    }
    let one = s.channels * s.high * s.wide;
    let (mut dx, mut dw) = (vec![T::ZERO; x.data.len()], vec![T::ZERO; w.data.len()]);
    for ((x, dx), g) in x
        .data
        .chunks_exact(one)
        .zip(dx.chunks_exact_mut(one))
        .zip(change.data.chunks_exact((s.kernels * places).max(1)))
    {
        let seen = windows(x, &s, step, pad);
        let size = Size {
            rows: s.kernels,
            inside: places,
            columns: inside,
        };
        multiply(g, &seen, &mut dw, size, hands());
        let mut back = vec![T::ZERO; places * inside];
        let size = Size {
            rows: places,
            inside: s.kernels,
            columns: inside,
        };
        let turned = flipped(s.kernels, places, g);
        multiply(&turned, &w.data, &mut back, size, hands());
        let mut from = back.iter();
        each_place(&s, step, pad, |at| {
            if let (Some(v), Some(at)) = (from.next(), at) {
                dx[at] += *v;
            }
        });
    }
    Ok((
        Tensor::new(x.shape.clone(), dx),
        Tensor::new(w.shape.clone(), dw),
    ))
}

/// أكبر ما في كل نافذة مربعة، ومواقعها في الأصل. النوافذ لا تتداخل، وما بقي في الطرف يُترك.
pub fn pooled<T: Num>(x: &Tensor<T>, side: usize) -> Made<(Tensor<T>, Tensor)> {
    let [images, channels, high, wide] = x.shape.as_slice() else {
        return Err(format!("التجميع يحتاج أربعة محاور، لا {}", shown(&x.shape)));
    };
    if side == 0 || side > *high || side > *wide {
        return Err("نافذة التجميع أكبر من الصورة، أو صفر".to_owned());
    }
    let shape = vec![*images, *channels, high / side, wide / side];
    let (mut out, mut at) = (vec![], vec![]);
    for plane in 0..images * channels {
        for top in 0..high / side {
            for left in 0..wide / side {
                let start = (plane * high + top * side) * wide + left * side;
                let best = (0..side * side)
                    .map(|i| start + i / side * wide + i % side)
                    .reduce(|a, b| if x.data[b] > x.data[a] { b } else { a })
                    .unwrap_or(start);
                out.push(x.data[best]);
                at.push(best as f64);
            }
        }
    }
    Ok((Tensor::new(shape.clone(), out), Tensor::new(shape, at)))
}

/// خطوة Adam، والاضمحلال منفصل عنها كما في AdamW.
pub struct Adam {
    pub rate: f64,
    pub first: f64,
    pub second: f64,
    pub tiny: f64,
    pub decay: f64,
    pub step: i32,
}

impl Adam {
    pub fn step<T: Num>(&self, w: &mut [T], g: &[T], m: &mut [T], v: &mut [T]) {
        let fix_m = T::of(1.0 - self.first.powi(self.step));
        let fix_v = T::of(1.0 - self.second.powi(self.step));
        let (first, second) = (T::of(self.first), T::of(self.second));
        let (new_m, new_v) = (T::of(1.0 - self.first), T::of(1.0 - self.second));
        let (rate, tiny) = (T::of(self.rate), T::of(self.tiny));
        let fade = T::of(self.rate * self.decay);
        for (((w, g), m), v) in w.iter_mut().zip(g).zip(m).zip(v) {
            *m = first * *m + new_m * *g;
            *v = second * *v + new_v * *g * *g;
            *w -= fade * *w;
            *w -= rate * (*m / fix_m) / ((*v / fix_v).sqrt() + tiny);
        }
    }
}

#[dad_module("_موتر")]
mod module {
    use super::{Adam, Any, Made, Tensor};
    use crate::random::Random;
    use crate::tensor_math::Num;
    use dad_runtime::bridge::{Cx, Raw};
    use dad_runtime::{Eval, Gc, Handle, Value};
    use std::rc::Rc;

    type H = Gc<Handle>;

    fn get(cx: &Cx, h: H) -> Eval<Any> {
        cx.handle(h, "هذا ليس موتراً", |t: &mut Any| t.clone())
    }

    fn give(cx: &mut Cx, t: impl Into<Any>) -> Value {
        let t = t.into();
        // المقبض صغير، وما يحمله كبير. بغير هذا تتراكم الموترات والجامع لا يدري.
        cx.rt.heap.charge(t.len() * t.bits() / 8);
        Handle::holding("موتر", t)
    }

    fn fits<T>(cx: &Cx, made: Made<T>) -> Eval<T> {
        made.map_err(|m| cx.invalid(0, m, "شكل لا يصلح").into())
    }

    fn done(cx: &mut Cx, made: Made<impl Into<Any>>) -> Eval<Value> {
        let t = fits(cx, made)?;
        Ok(give(cx, t))
    }

    fn lengths(cx: &Cx, all: Vec<i64>) -> Eval<Vec<usize>> {
        let made = all
            .iter()
            .map(|n| usize::try_from(*n).map_err(|_| "أطوال المحاور لا تكون سالبة".to_owned()))
            .collect();
        fits(cx, made)
    }

    fn whole(cx: &Cx, n: i64) -> Eval<usize> {
        Ok(lengths(cx, vec![n])?[0])
    }

    /// موتر من أعداد متتابعة وشكل.
    #[dad_function("_من_أعداد")]
    fn of(
        cx: &mut Cx,
        #[ar("الأعداد")] all: Vec<f64>,
        #[ar("الشكل")] shape: Vec<i64>,
    ) -> Eval<Value> {
        let shape = lengths(cx, shape)?;
        done(cx, Tensor::of(shape, all))
    }

    // أعمق ما نقرؤه هنا. قائمة تحوي نفسها لا قاع لها.
    const DEEPEST: usize = 16;

    // يجمع أعداد قوائم متداخلة ويرجع شكلها، أو لا شيء إن كان فيها غير ذلك.
    fn flatten(v: &Value, out: &mut Vec<f64>, depth: usize) -> Option<Vec<usize>> {
        match v {
            Value::Int(n) => out.push(*n as f64),
            Value::Float(x) => out.push(*x),
            Value::List(all) if depth < DEEPEST => {
                let all = all.data.borrow();
                let mut inner = None;
                for v in all.iter() {
                    let shape = flatten(v, out, depth + 1)?;
                    if *inner.get_or_insert_with(|| shape.clone()) != shape {
                        return None;
                    }
                }
                let mut shape = inner.unwrap_or_default();
                shape.insert(0, all.len());
                return Some(shape);
            }
            _ => return None,
        }
        Some(Vec::new())
    }

    /// موتر من عدد أو قوائم أعداد متساوية الطول، أو عدم إن كان فيها غير ذلك فتقرؤها «_سطح» وتشرح الخطأ.
    #[dad_function("_من_قوائم")]
    fn of_lists(cx: &mut Cx, #[ar("القيم")] v: Value) -> Eval<Option<Value>> {
        let mut out = Vec::new();
        let Some(shape) = flatten(&v, &mut out, 0) else {
            return Ok(None);
        };
        done(cx, Tensor::of(shape, out)).map(Some)
    }

    /// موتر كل عناصره قيمة واحدة.
    #[dad_function("_املأ")]
    fn filled(
        cx: &mut Cx,
        #[ar("الشكل")] shape: Vec<i64>,
        #[ar("القيمة")] value: f64,
    ) -> Eval<Value> {
        let shape = lengths(cx, shape)?;
        let n = fits(cx, super::size(&shape))?;
        done(cx, Ok(Tensor::new(shape, vec![value; n])))
    }

    /// أعداد عشوائية: طبيعية متوسطها صفر وانحرافها ١، أو منتظمة بين ٠ و١.
    #[dad_function("_عشوائي")]
    fn random(
        cx: &mut Cx,
        #[ar("الشكل")] shape: Vec<i64>,
        #[ar("طبيعي")] normal: bool,
        #[ar("البذرة")] seed: i64,
    ) -> Eval<Value> {
        let shape = lengths(cx, shape)?;
        let n = fits(cx, super::size(&shape))?;
        let mut from = Random::seeded(seed as u64);
        let mut out = Vec::with_capacity(n + 1);
        while out.len() < n {
            if !normal {
                out.push(from.unit());
                continue;
            }
            // بوكس ومولر: عددان منتظمان يعطيان عددين طبيعيين.
            let far = (-2.0 * (1.0 - from.unit()).ln()).sqrt();
            let turn = std::f64::consts::TAU * from.unit();
            out.extend([far * turn.cos(), far * turn.sin()]);
        }
        out.truncate(n);
        done(cx, Ok(Tensor::new(shape, out)))
    }

    /// كل الأعداد متتابعة.
    #[dad_function("_أعداد")]
    fn numbers(cx: &mut Cx, #[ar("م")] t: H) -> Eval<Vec<f64>> {
        Ok(get(cx, t)?.wide().data.to_vec())
    }

    /// أطوال المحاور.
    #[dad_function("_شكل")]
    fn shape(cx: &mut Cx, #[ar("م")] t: H) -> Eval<Vec<i64>> {
        Ok(get(cx, t)?.shape().iter().map(|n| *n as i64).collect())
    }

    /// العنصر الوحيد.
    #[dad_function("_عنصر")]
    fn item(cx: &mut Cx, #[ar("م")] t: H) -> Eval<f64> {
        let t = get(cx, t)?;
        if t.len() != 1 {
            return fits(
                cx,
                Err(format!("الشكل {} ليس عدداً واحداً", super::shown(t.shape()))),
            );
        }
        Ok(t.wide().data[0])
    }

    /// كم بتاً في كل عدد: ٦٤ أو ٣٢.
    #[dad_function("_دقة")]
    fn precision(cx: &mut Cx, #[ar("م")] t: H) -> Eval<i64> {
        Ok(get(cx, t)?.bits() as i64)
    }

    /// الأعداد نفسها بدقة ٦٤ أو ٣٢.
    #[dad_function("_بدقة")]
    fn with_precision(cx: &mut Cx, #[ar("م")] t: H, #[ar("الدقة")] bits: i64) -> Eval<Value> {
        let made = get(cx, t)?.turned(bits);
        done(cx, made)
    }

    /// يغيّر دقة موتر في مكانه.
    #[dad_function("_غير_الدقة")]
    fn change_precision(cx: &mut Cx, #[ar("م")] t: H, #[ar("الدقة")] bits: i64) -> Eval<()> {
        let made = fits(cx, get(cx, t)?.turned(bits))?;
        cx.handle(t, "هذا ليس موتراً", |t: &mut Any| *t = made)
    }

    /// هل كل الأعداد محدودة؟
    #[dad_function("_محدود")]
    fn finite(cx: &mut Cx, #[ar("م")] t: H) -> Eval<bool> {
        let t = get(cx, t)?;
        Ok(on!(t => t.data.iter().all(|x| x.is_finite())))
    }

    fn pair<T: Num>(name: &str) -> Option<fn(T, T) -> T> {
        Some(match name {
            "+" => |a, b| a + b,
            "-" => |a, b| a - b,
            "*" => |a, b| a * b,
            "/" => |a, b| a / b,
            "**" => T::powf,
            "أكبر" => T::max,
            "أصغر" => T::min,
            ">" => |a, b| if a > b { T::ONE } else { T::ZERO },
            ">=" => |a, b| if a >= b { T::ONE } else { T::ZERO },
            "==" => |a, b| if a == b { T::ONE } else { T::ZERO },
            _ => return None,
        })
    }

    fn known<T>(cx: &Cx, f: Option<T>, name: &str) -> Eval<T> {
        fits(cx, f.ok_or_else(|| format!("لا عملية اسمها «{name}»")))
    }

    /// عملية بين موترين، عنصراً بعنصر.
    #[dad_function("_بين")]
    fn between(
        cx: &mut Cx,
        #[ar("العملية")] name: String,
        #[ar("أ")] a: H,
        #[ar("ب")] b: H,
    ) -> Eval<Value> {
        let (a, b) = (get(cx, a)?, get(cx, b)?);
        // دوال معروفة وقت البناء أسرع من مؤشر يُستدعى مع كل عنصر.
        on!(a, b => {
            let made = match name.as_str() {
                "+" => super::zip(a, b, |a, b| a + b),
                "-" => super::zip(a, b, |a, b| a - b),
                "*" => super::zip(a, b, |a, b| a * b),
                "/" => super::zip(a, b, |a, b| a / b),
                _ => super::zip(a, b, known(cx, pair(&name), &name)?),
            };
            done(cx, made)
        })
    }

    /// عملية بين موتر وعدد. و«معكوس» تضع العدد أولاً.
    #[dad_function("_مع_عدد")]
    fn with_number(
        cx: &mut Cx,
        #[ar("العملية")] name: String,
        #[ar("أ")] a: H,
        #[ar("العدد")] n: f64,
        #[ar("معكوس")] first: bool,
    ) -> Eval<Value> {
        let a = get(cx, a)?;
        on!(a => {
            let made = numbered(cx, a, &name, n, first)?;
            done(cx, Ok(made))
        })
    }

    fn numbered<T: Num>(
        cx: &Cx,
        a: &Tensor<T>,
        name: &str,
        n: f64,
        first: bool,
    ) -> Eval<Tensor<T>> {
        let f = known(cx, pair::<T>(name), name)?;
        let n = T::of(n);
        Ok(match name {
            "*" => a.map(|x| x * n),
            "+" => a.map(|x| x + n),
            _ if first => a.map(|x| f(n, x)),
            _ => a.map(|x| f(x, n)),
        })
    }

    /// دالة على كل عنصر.
    #[dad_function("_طبق")]
    fn apply(cx: &mut Cx, #[ar("العملية")] name: String, #[ar("أ")] a: H) -> Eval<Value> {
        let a = get(cx, a)?;
        on!(a => {
            let made = known(cx, applied(a, &name), &name)?;
            done(cx, Ok(made))
        })
    }

    fn applied<T: Num>(a: &Tensor<T>, name: &str) -> Option<Tensor<T>> {
        Some(match name {
            "أس" => a.each(|x| x.exp()),
            "لو" => a.each(|x| x.ln()),
            "جذر" => a.map(|x| x.sqrt()),
            "مطلق" => a.map(|x| x.abs()),
            "إشارة" => a.map(|x| if x == T::ZERO { T::ZERO } else { x.signum() }),
            "جيب" => a.each(|x| x.sin()),
            "جتا" => a.each(|x| x.cos()),
            "ظل_عكسي" => a.each(|x| x.atan()),
            "ظل_زائدي" => a.each(|x| x.tanh()),
            "سيني" => a.each(|x| T::ONE / (T::ONE + (-x).exp())),
            "جيلو" => a.each(super::gelu),
            "مشتقة_جيلو" => a.each(super::gelu_slope),
            // لو(1 + ه^س) بلا فيضان.
            "موجب_ناعم" => a.each(|x| x.max(T::ZERO) + (-x.abs()).exp().ln_1p()),
            _ => return None,
        })
    }

    /// ضرب مصفوفات.
    #[dad_function("_ضرب")]
    fn product(
        cx: &mut Cx,
        #[ar("أ")] a: H,
        #[ar("ب")] b: H,
        #[ar("منقول_أ")] flip_a: bool,
        #[ar("منقول_ب")] flip_b: bool,
    ) -> Eval<Value> {
        let (a, b) = (get(cx, a)?, get(cx, b)?);
        on!(a, b => done(cx, super::product(a, b, flip_a, flip_b)))
    }

    /// حل جملة معادلات، أو مقلوب مصفوفتها إن لم تُعطَ الثوابت. وعدم إن لم يكن لها حل واحد.
    #[dad_function("_حل")]
    fn solve(cx: &mut Cx, #[ar("أ")] a: H, #[ar("ب")] b: Option<H>) -> Eval<Value> {
        let a = get(cx, a)?;
        let b = b.map(|b| get(cx, b)).transpose()?;
        // الحذف يكبّر أخطاء التقريب، فنحل بدقة ٦٤ بت ثم نعود إلى دقة ما أُعطينا.
        let wide = b.as_ref().map(Any::wide);
        let Some(made) = fits(cx, super::solved(&a.wide(), wide.as_ref()))? else {
            return Ok(Value::Null);
        };
        let small = [Some(&a), b.as_ref()]
            .into_iter()
            .flatten()
            .find(|t| matches!(t, Any::Small(_)));
        let made = Any::from(made);
        Ok(give(cx, small.map_or(made.clone(), |t| made.like(t))))
    }

    /// يضم محوراً: "مجموع" أو "أكبر" أو "موقع".
    #[dad_function("_ضم")]
    fn fold(
        cx: &mut Cx,
        #[ar("العملية")] name: String,
        #[ar("أ")] a: H,
        #[ar("المحور")] axis: i64,
        #[ar("إبقاء")] keep: bool,
    ) -> Eval<Value> {
        let a = get(cx, a)?;
        on!(a => {
            let axis = fits(cx, a.axis(axis))?;
            if name != "مجموع" && a.shape[axis] == 0 {
                return fits(cx, Err("لا أكبر في محور فارغ".to_owned()));
            }
            let made = match name.as_str() {
                "مجموع" => super::folded(a, axis, keep, 0.0, |a, b| a + b),
                "أكبر" => super::folded(a, axis, keep, f64::NEG_INFINITY, f64::max),
                "موقع" => return done(cx, Ok(super::largest_at(a, axis))),
                _ => return known(cx, None, &name),
            };
            done(cx, Ok(made))
        })
    }

    /// مجموع كل العناصر.
    #[dad_function("_مجموع_الكل")]
    fn sum(cx: &mut Cx, #[ar("أ")] a: H) -> Eval<f64> {
        let a = get(cx, a)?;
        Ok(on!(a => a.data.iter().map(|x| x.wide()).sum()))
    }

    /// يمدد إلى شكل أكبر.
    #[dad_function("_مدد")]
    fn widen(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        on!(a => done(cx, super::widened(a, &shape)))
    }

    /// يجمع ما تمدد حتى يعود إلى الشكل.
    #[dad_function("_اجمع_إلى")]
    fn gather(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        on!(a => done(cx, super::gathered(a, &shape)))
    }

    /// العناصر نفسها بشكل آخر.
    #[dad_function("_بشكل")]
    fn reshape(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        on!(a => done(cx, a.reshaped(shape)))
    }

    /// يبدل ترتيب المحاور.
    #[dad_function("_رتب_المحاور")]
    fn permute(
        cx: &mut Cx, #[ar("أ")] a: H, #[ar("المحاور")] axes: Vec<i64>
    ) -> Eval<Value> {
        let (a, axes) = (get(cx, a)?, lengths(cx, axes)?);
        on!(a => done(cx, super::permuted(a, &axes)))
    }

    /// جزء من محور.
    #[dad_function("_شريحة")]
    fn slice(
        cx: &mut Cx,
        #[ar("أ")] a: H,
        #[ar("المحور")] axis: i64,
        #[ar("من_")] from: i64,
        #[ar("إلى_")] to: i64,
    ) -> Eval<Value> {
        let a = get(cx, a)?;
        let (from, to) = (whole(cx, from)?, whole(cx, to)?);
        on!(a => {
            let axis = fits(cx, a.axis(axis))?;
            done(cx, super::slice(a, axis, from, to))
        })
    }

    /// أصفار فيها الموتر من موقع.
    #[dad_function("_ضعه_في")]
    fn place(
        cx: &mut Cx,
        #[ar("أ")] a: H,
        #[ar("الشكل")] shape: Vec<i64>,
        #[ar("المحور")] axis: i64,
        #[ar("من_")] from: i64,
    ) -> Eval<Value> {
        let (a, shape, from) = (get(cx, a)?, lengths(cx, shape)?, whole(cx, from)?);
        on!(a => {
            let axis = fits(cx, a.axis(axis))?;
            if shape.len() != a.shape.len() {
                return fits(cx, Err("عدد المحاور مختلف".to_owned()));
            }
            done(cx, super::placed(a, &shape, axis, from))
        })
    }

    /// يلصق موترات على محور.
    #[dad_function("_الصق")]
    fn join(
        cx: &mut Cx, #[ar("الموترات")] all: Vec<H>, #[ar("المحور")] axis: i64
    ) -> Eval<Value> {
        let all: Vec<_> = all.into_iter().map(|h| get(cx, h)).collect::<Eval<_>>()?;
        let Some(first) = all.first() else {
            return fits(cx, Err("لا موترات نلصقها".to_owned()));
        };
        let axis = on!(first => fits(cx, first.axis(axis))?);
        if all.iter().all(|t| matches!(t, Any::Wide(_))) {
            let all: Vec<_> = all.iter().map(Any::wide).collect();
            return done(cx, super::joined(&all, axis));
        }
        let all: Vec<_> = all.iter().map(Any::small).collect();
        done(cx, super::joined(&all, axis))
    }

    /// صفوف بمواقعها.
    #[dad_function("_صفوف")]
    fn pick(cx: &mut Cx, #[ar("أ")] a: H, #[ar("المواقع")] at: H) -> Eval<Value> {
        let (a, at) = (get(cx, a)?, get(cx, at)?);
        on!(a => done(cx, super::picked(a, &at)))
    }

    /// يجمع كل صف في موقعه من شكل كله أصفار.
    #[dad_function("_وزع")]
    fn scatter(
        cx: &mut Cx,
        #[ar("الصفوف")] rows: H,
        #[ar("المواقع")] at: H,
        #[ar("الشكل")] shape: Vec<i64>,
    ) -> Eval<Value> {
        let (rows, at, shape) = (get(cx, rows)?, get(cx, at)?, lengths(cx, shape)?);
        on!(rows => done(cx, super::scattered(rows, &at, &shape)))
    }

    /// احتمالات على آخر محور، أو لوغاريتمها.
    #[dad_function("_احتمالات")]
    fn softmax(cx: &mut Cx, #[ar("أ")] a: H, #[ar("لوغاريتم")] log: bool) -> Eval<Value> {
        let a = get(cx, a)?;
        on!(a => done(cx, super::softmax(a, log)))
    }

    /// خسارة اختيار الفئة، وتدرجها.
    #[dad_function("_خسارة_الفئة")]
    fn class_loss(
        cx: &mut Cx,
        #[ar("الدرجات")] scores: H,
        #[ar("الأهداف")] wanted: H,
    ) -> Eval<(f64, Value)> {
        let (scores, wanted) = (get(cx, scores)?, get(cx, wanted)?.wide());
        on!(scores => {
            let (loss, change) = fits(cx, super::class_loss(scores, &wanted))?;
            Ok((loss, give(cx, change)))
        })
    }

    /// العنصر من «أ» حيث القناع ليس صفراً، والقيمة حيث هو صفر.
    #[dad_function("_اقنع")]
    fn mask(
        cx: &mut Cx,
        #[ar("أ")] a: H,
        #[ar("القناع")] by: H,
        #[ar("القيمة")] other: f64,
    ) -> Eval<Value> {
        let (a, by) = (get(cx, a)?, get(cx, by)?);
        on!(a, by => done(cx, masked(a, by, other)))
    }

    fn masked<T: Num>(a: &Tensor<T>, by: &Tensor<T>, other: f64) -> Made<Tensor<T>> {
        let other = T::of(other);
        super::zip(a, by, |x, m| if m == T::ZERO { other } else { x })
    }

    /// التفاف نوى على صور.
    #[dad_function("_التفاف")]
    fn convolve(
        cx: &mut Cx,
        #[ar("الصور")] x: H,
        #[ar("النوى")] w: H,
        #[ar("الخطوة")] step: i64,
        #[ar("الحشو")] pad: i64,
    ) -> Eval<Value> {
        let (x, w, step, pad) = (get(cx, x)?, get(cx, w)?, whole(cx, step)?, whole(cx, pad)?);
        on!(x, w => done(cx, super::convolved(x, w, step, pad)))
    }

    /// تدرج الالتفاف: للصور، ثم للنوى.
    #[dad_function("_تدرج_التفاف")]
    fn convolve_back(
        cx: &mut Cx,
        #[ar("الصور")] x: H,
        #[ar("النوى")] w: H,
        #[ar("التدرج")] g: H,
        #[ar("الخطوة")] step: i64,
        #[ar("الحشو")] pad: i64,
    ) -> Eval<(Value, Value)> {
        let (x, w, g) = (get(cx, x)?, get(cx, w)?, get(cx, g)?);
        let (step, pad) = (whole(cx, step)?, whole(cx, pad)?);
        if let (Any::Wide(x), Any::Wide(w), Any::Wide(g)) = (&x, &w, &g) {
            let (dx, dw) = fits(cx, super::convolved_back(x, w, g, step, pad))?;
            return Ok((give(cx, dx), give(cx, dw)));
        }
        let (x, w, g) = (x.small(), w.small(), g.small());
        let (dx, dw) = fits(cx, super::convolved_back(&x, &w, &g, step, pad))?;
        Ok((give(cx, dx), give(cx, dw)))
    }

    /// أكبر ما في كل نافذة، ومواقعها.
    #[dad_function("_أكبر_نافذة")]
    fn pool(
        cx: &mut Cx, #[ar("الصور")] x: H, #[ar("الحجم")] side: i64
    ) -> Eval<(Value, Value)> {
        let (x, side) = (get(cx, x)?, whole(cx, side)?);
        on!(x => {
            let (out, at) = fits(cx, super::pooled(x, side))?;
            Ok((give(cx, out), give(cx, at)))
        })
    }

    /// يعدّل موتراً في مكانه: هدف × ضرب + مصدر × بقدر.
    #[dad_function("_زد_عليه")]
    fn add_to(
        cx: &mut Cx,
        #[ar("الهدف_")] to: H,
        #[ar("المصدر")] from: H,
        #[ar("بقدر")] by: f64,
        #[ar("الضرب")] scale: f64,
    ) -> Eval<()> {
        let from = get(cx, from)?.like(&get(cx, to)?);
        let same = cx.handle(to, "هذا ليس موتراً", |t: &mut Any| {
            match (t, &from) {
                (Any::Wide(t), Any::Wide(from)) => t.add_scaled(from, by, scale),
                (Any::Small(t), Any::Small(from)) => t.add_scaled(from, by, scale),
                _ => false,
            }
        })?;
        if same {
            return Ok(());
        }
        fits(cx, Err("الهدف والمصدر بشكلين مختلفين".to_owned()))
    }

    /// يضع في الموتر أعداد موتر آخر بشكله. وتبقى دقته.
    #[dad_function("_ضع_فيه")]
    fn set(cx: &mut Cx, #[ar("الهدف_")] to: H, #[ar("المصدر")] from: H) -> Eval<()> {
        let (was, from) = (get(cx, to)?, get(cx, from)?);
        if was.shape() != from.shape() {
            let (a, b) = (super::shown(was.shape()), super::shown(from.shape()));
            return fits(cx, Err(format!("الشكل المطلوب {a}، والمعطى {b}")));
        }
        let from = from.like(&was);
        cx.handle(to, "هذا ليس موتراً", |t: &mut Any| *t = from)
    }

    /// خطوة Adam على وزن، وتعديل ذاكرتيه، كلها في مكانها.
    #[dad_function("_خطوة_آدم")]
    fn adam(
        cx: &mut Cx,
        #[ar("الوزن")] w: H,
        #[ar("التدرج")] g: H,
        #[ar("الذاكرتان")] memory: Vec<H>,
        #[ar("الأرقام")] n: Vec<f64>,
        #[ar("الخطوة")] step: i64,
    ) -> Eval<()> {
        let g = get(cx, g)?;
        let ([m, v], [rate, first, second, tiny, decay]) = (memory.as_slice(), n.as_slice()) else {
            return fits(cx, Err("ذاكرتان وخمسة أرقام".to_owned()));
        };
        let by = Adam {
            rate: *rate,
            first: *first,
            second: *second,
            tiny: *tiny,
            decay: *decay,
            step: i32::try_from(step).unwrap_or(i32::MAX),
        };
        // الذاكرتان والتدرج بدقة الوزن، ولو تغيرت دقته بعد أن صُنعتا.
        let like = get(cx, w)?;
        let g = g.like(&like);
        for h in [*m, *v] {
            let t = get(cx, h)?;
            if t.bits() != like.bits() {
                cx.handle(h, "هذا ليس موتراً", |at: &mut Any| {
                    *at = t.like(&like)
                })?;
            }
        }
        drop(like);
        let same = match &g {
            Any::Wide(g) => move_weight(cx, &by, [w, *m, *v], g, |t| match t {
                Any::Wide(t) => Some(&mut t.data),
                Any::Small(_) => None,
            })?,
            Any::Small(g) => move_weight(cx, &by, [w, *m, *v], g, |t| match t {
                Any::Small(t) => Some(&mut t.data),
                Any::Wide(_) => None,
            })?,
        };
        if same {
            return Ok(());
        }
        fits(cx, Err("الوزن وتدرجه بشكلين مختلفين".to_owned()))
    }

    fn move_weight<T: Num>(
        cx: &Cx,
        by: &Adam,
        all: [H; 3],
        g: &Tensor<T>,
        inside: fn(&mut Any) -> Option<&mut Rc<Vec<T>>>,
    ) -> Eval<bool> {
        let take = |h: H| {
            cx.handle(h, "هذا ليس موتراً", |t: &mut Any| {
                inside(t).map(std::mem::take).unwrap_or_default()
            })
        };
        // نخرجها ثم نعيدها، فقد يكون اثنان منها مقبضاً واحداً.
        let [w, m, v] = all;
        let (mut dw, mut dm, mut dv) = (take(w)?, take(m)?, take(v)?);
        let same = dw.len() == g.data.len() && dm.len() == dw.len() && dv.len() == dw.len();
        if same {
            by.step(
                Rc::<Vec<T>>::make_mut(&mut dw),
                &g.data,
                Rc::<Vec<T>>::make_mut(&mut dm),
                Rc::<Vec<T>>::make_mut(&mut dv),
            );
        }
        for (h, d) in [(w, dw), (m, dm), (v, dv)] {
            cx.handle(h, "هذا ليس موتراً", |t: &mut Any| {
                if let Some(to) = inside(t) {
                    *to = d;
                }
            })?;
        }
        Ok(same)
    }

    /// الأعداد بايتات، كل عدد أربعة. أصغر من JSON كثيراً، وتكفي للأوزان.
    #[dad_function("_إلى_بايتات")]
    fn pack(cx: &mut Cx, #[ar("أ")] a: H) -> Eval<Raw> {
        let a = get(cx, a)?;
        let a = a.small();
        Ok(Raw(a.data.iter().flat_map(|x| x.to_le_bytes()).collect()))
    }

    /// عكس «_إلى_بايتات».
    #[dad_function("_من_بايتات")]
    fn unpack(
        cx: &mut Cx,
        #[ar("البايتات")] raw: Raw,
        #[ar("الشكل")] shape: Vec<i64>,
    ) -> Eval<Value> {
        let shape = lengths(cx, shape)?;
        let (fours, left) = raw.0.as_chunks::<4>();
        if !left.is_empty() {
            return fits(cx, Err("البايتات ناقصة".to_owned()));
        }
        let all = fours
            .iter()
            .map(|b| f64::from(f32::from_le_bytes(*b)))
            .collect();
        done(cx, Tensor::of(shape, all))
    }
}

pub use module::MODULE;
