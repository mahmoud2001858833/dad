//! حساب الموترات: مصفوفات بأي عدد من المحاور، أعدادها عشرية متتابعة في الذاكرة.
//!
//! الموتر لا يتغير بعد صنعه، إلا في دوال التدريب التي تعدّل الأوزان في مكانها.
//! تتبّع التدرج وما يراه المستخدم في `std/موترات.dad`.

use dad_macros::dad_module;
use dad_span::{eastern, to_eastern};
use std::rc::Rc;

#[derive(Clone)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Rc<Vec<f64>>,
}

/// ما لا يصلح، برسالة للمستخدم.
type Made<T> = Result<T, String>;

/// أكبر موتر نقبله: ٢ غيغابايت.
const MOST: usize = 1 << 28;
/// تحت هذا العدد من عمليات الضرب لا يستحق الأمر خيوطاً.
const WORTH_THREADS: usize = 1 << 20;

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

impl Tensor {
    pub fn new(shape: Vec<usize>, data: Vec<f64>) -> Tensor {
        debug_assert_eq!(shape.iter().product::<usize>(), data.len());
        Tensor {
            shape,
            data: Rc::new(data),
        }
    }

    pub fn of(shape: Vec<usize>, data: Vec<f64>) -> Made<Tensor> {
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

    pub fn map(&self, f: impl Fn(f64) -> f64) -> Tensor {
        Tensor::new(
            self.shape.clone(),
            self.data.iter().map(|x| f(*x)).collect(),
        )
    }

    pub fn reshaped(&self, shape: Vec<usize>) -> Made<Tensor> {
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

pub fn zip(a: &Tensor, b: &Tensor, f: impl Fn(f64, f64) -> f64) -> Made<Tensor> {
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

pub fn widened(a: &Tensor, shape: &[usize]) -> Made<Tensor> {
    if together(&a.shape, shape)? != shape {
        return Err(format!(
            "الشكل {} لا يتمدد إلى {}",
            shown(&a.shape),
            shown(shape)
        ));
    }
    let empty = Tensor::new(shape.to_vec(), vec![0.0; size(shape)?]);
    zip(a, &empty, |x, _| x)
}

/// عكس التمديد: يجمع ما تمدد حتى يعود الشكل. هذا تدرج التمديد.
pub fn gathered(a: &Tensor, shape: &[usize]) -> Made<Tensor> {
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
    let mut out = vec![0.0; size(shape)?];
    let to = steps(shape, &a.shape);
    let last = a.shape.last().copied().unwrap_or(1);
    let step = to.last().copied().unwrap_or(0);
    let mut from = a.data.chunks_exact(last.max(1));
    rows(&a.shape, [&to], |[at]| {
        let Some(row) = from.next() else { return };
        if step == 1 {
            add(&mut out[at..at + last], row);
        } else {
            out[at] += row.iter().sum::<f64>();
        }
    });
    Ok(Tensor::new(shape.to_vec(), out))
}

fn add(to: &mut [f64], from: &[f64]) {
    for (a, b) in to.iter_mut().zip(from) {
        *a += b;
    }
}

pub fn permuted(a: &Tensor, axes: &[usize]) -> Made<Tensor> {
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

fn flipped(rows: usize, columns: usize, from: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(from.len());
    for c in 0..columns {
        out.extend((0..rows).map(|r| from[r * columns + c]));
    }
    out
}

/// `out += a · b` لمصفوفات متتابعة: n×k في k×m.
fn multiply_rows(a: &[f64], b: &[f64], out: &mut [f64], k: usize, m: usize) {
    for (row, out) in a.chunks_exact(k).zip(out.chunks_exact_mut(m)) {
        // أربعة صفوف معاً: قراءة وكتابة أقل للصف الناتج.
        let (fours, left) = row.as_chunks::<4>();
        let mut at = 0;
        for x in fours {
            let (b0, rest) = b[at..at + 4 * m].split_at(m);
            let (b1, rest) = rest.split_at(m);
            let (b2, b3) = rest.split_at(m);
            for ((((o, b0), b1), b2), b3) in out.iter_mut().zip(b0).zip(b1).zip(b2).zip(b3) {
                *o += x[0] * b0 + x[1] * b1 + x[2] * b2 + x[3] * b3;
            }
            at += 4 * m;
        }
        for x in left {
            for (o, b) in out.iter_mut().zip(&b[at..at + m]) {
                *o += x * b;
            }
            at += m;
        }
    }
}

fn multiply(a: &[f64], b: &[f64], out: &mut [f64], k: usize, m: usize) {
    if k == 0 || m == 0 {
        return;
    }
    let n = out.len() / m;
    let work = n * k * m;
    let hands = if cfg!(web) || work < WORTH_THREADS {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    };
    if hands < 2 || n < 2 {
        return multiply_rows(a, b, out, k, m);
    }
    // كل خيط يأخذ صفوفاً كاملة، فالناتج هو نفسه مهما كان عددها.
    let each = n.div_ceil(hands);
    std::thread::scope(|s| {
        for (a, out) in a.chunks(each * k).zip(out.chunks_mut(each * m)) {
            s.spawn(move || multiply_rows(a, b, out, k, m));
        }
    });
}

/// ضرب مصفوفات. ما قبل آخر محورين دفعات تتمدد. ويُضرب المنقول إن طُلب.
pub fn product(a: &Tensor, b: &Tensor, flip_a: bool, flip_b: bool) -> Made<Tensor> {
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
    let mut out = vec![0.0; size(&shape)?];
    let turn = |t: &Tensor, flip: bool, r: usize, c: usize| -> Rc<Vec<f64>> {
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
    if outer_b.iter().product::<usize>() == 1 && outer_a == outer {
        // دفعات في مصفوفة واحدة هي مصفوفة واحدة طويلة.
        multiply(&da, &db, &mut out, k, m);
        return Ok(Tensor::new(shape, out));
    }
    let (sa, sb) = (steps(&outer_a, &outer), steps(&outer_b, &outer));
    let mut wide = outer;
    wide.push(1);
    let mut to = out.chunks_exact_mut((n * m).max(1));
    rows(&wide, [&sa, &sb], |[x, y]| {
        if let Some(to) = to.next() {
            multiply(
                &da[x * n * k..(x + 1) * n * k],
                &db[y * k * m..(y + 1) * k * m],
                to,
                k,
                m,
            );
        }
    });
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

/// يضم محوراً كاملاً: `start` ثم `f` على عناصره، ثم `end` بعددها.
pub fn folded(
    a: &Tensor,
    axis: usize,
    keep: bool,
    start: f64,
    f: impl Fn(f64, f64) -> f64,
    end: impl Fn(f64, usize) -> f64,
) -> Tensor {
    let (before, n, after) = a.around(axis);
    let mut out = vec![start; before * after];
    for (i, block) in a.data.chunks_exact((n * after).max(1)).enumerate() {
        let to = &mut out[i * after..(i + 1) * after];
        for row in block.chunks_exact(after.max(1)) {
            for (o, x) in to.iter_mut().zip(row) {
                *o = f(*o, *x);
            }
        }
    }
    for o in &mut out {
        *o = end(*o, n);
    }
    let mut shape = a.shape.clone();
    if keep {
        shape[axis] = 1;
    } else {
        shape.remove(axis);
    }
    Tensor::new(shape, out)
}

/// موقع الأكبر في محور. وعند التساوي الأول.
pub fn largest_at(a: &Tensor, axis: usize) -> Tensor {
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

pub fn slice(a: &Tensor, axis: usize, from: usize, to: usize) -> Made<Tensor> {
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
pub fn placed(a: &Tensor, shape: &[usize], axis: usize, from: usize) -> Made<Tensor> {
    let mut out = vec![0.0; size(shape)?];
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

pub fn joined(all: &[Tensor], axis: usize) -> Made<Tensor> {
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
fn places(at: &Tensor, n: usize) -> Made<Vec<usize>> {
    at.data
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
pub fn picked(a: &Tensor, at: &Tensor) -> Made<Tensor> {
    let Some((n, rest)) = a.shape.split_first() else {
        return Err("موتر بلا محاور ليس فيه صفوف".to_owned());
    };
    let one: usize = rest.iter().product();
    let mut shape = at.shape.clone();
    shape.extend(rest);
    let mut out = Vec::with_capacity(size(&shape)?);
    for i in places(at, *n)? {
        out.extend_from_slice(&a.data[i * one..(i + 1) * one]);
    }
    Ok(Tensor::new(shape, out))
}

/// يجمع كل صف في مكانه. هذا تدرج [`picked`].
pub fn scattered(rows: &Tensor, at: &Tensor, shape: &[usize]) -> Made<Tensor> {
    let mut out = vec![0.0; size(shape)?];
    let n = shape.first().copied().unwrap_or(0);
    let one = out.len() / n.max(1);
    if rows.data.len() != at.data.len() * one {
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
pub fn softmax(a: &Tensor, log: bool) -> Made<Tensor> {
    let n = match a.shape.last() {
        Some(n) if *n > 0 => *n,
        _ => return Err("لا فئات في الموتر".to_owned()),
    };
    let mut out = a.data.to_vec();
    for row in out.chunks_exact_mut(n) {
        // نطرح الأكبر، فلا يفيض الأس.
        let top = row.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if log {
            let all = row.iter().map(|x| (x - top).exp()).sum::<f64>().ln();
            row.iter_mut().for_each(|x| *x -= top + all);
        } else {
            row.iter_mut().for_each(|x| *x = (*x - top).exp());
            let all: f64 = row.iter().sum();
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
fn gelu_inside(x: f64) -> (f64, f64) {
    let k = std::f64::consts::FRAC_2_SQRT_PI * std::f64::consts::FRAC_1_SQRT_2;
    let inside = k * (x + 0.044_715 * x * x * x);
    (inside.tanh(), k * (1.0 + 3.0 * 0.044_715 * x * x))
}

fn gelu(x: f64) -> f64 {
    0.5 * x * (1.0 + gelu_inside(x).0)
}

fn gelu_slope(x: f64) -> f64 {
    let (t, inside) = gelu_inside(x);
    0.5 * (1.0 + t) + 0.5 * x * (1.0 - t * t) * inside
}

/// متوسط خسارة اختيار الفئة، وتدرجه. هدف سالب يُتجاهل.
pub fn class_loss(scores: &Tensor, wanted: &Tensor) -> Made<(f64, Tensor)> {
    let n = scores.shape.last().copied().unwrap_or(0);
    if n == 0 || scores.data.len() != wanted.data.len() * n {
        return Err(format!(
            "الدرجات {} والأهداف {} لا تتوافق: هدف واحد لكل صف",
            shown(&scores.shape),
            shown(&wanted.shape)
        ));
    }
    let logs = softmax(scores, true)?;
    let mut change = vec![0.0; scores.data.len()];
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
        loss -= row[want] * each;
        for (to, x) in to.iter_mut().zip(row) {
            *to = x.exp() * each;
        }
        to[want] -= each;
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

fn sizes(x: &Tensor, w: &Tensor, step: usize, pad: usize) -> Made<Sizes> {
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
fn windows(x: &[f64], s: &Sizes, step: usize, pad: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(s.out_h * s.out_w * s.channels * s.kh * s.kw);
    each_place(s, step, pad, |at| out.push(at.map_or(0.0, |at| x[at])));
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

pub fn convolved(x: &Tensor, w: &Tensor, step: usize, pad: usize) -> Made<Tensor> {
    let s = sizes(x, w, step, pad)?;
    let (places, inside) = (s.out_h * s.out_w, s.channels * s.kh * s.kw);
    let shape = vec![s.images, s.kernels, s.out_h, s.out_w];
    let mut out = vec![0.0; size(&shape)?];
    let one = s.channels * s.high * s.wide;
    for (x, out) in x
        .data
        .chunks_exact(one)
        .zip(out.chunks_exact_mut((s.kernels * places).max(1)))
    {
        let seen = flipped(places, inside, &windows(x, &s, step, pad));
        multiply(&w.data, &seen, out, inside, places);
    }
    Ok(Tensor::new(shape, out))
}

/// تدرج الصور وتدرج النوى، من تدرج الناتج.
pub fn convolved_back(
    x: &Tensor,
    w: &Tensor,
    change: &Tensor,
    step: usize,
    pad: usize,
) -> Made<(Tensor, Tensor)> {
    let s = sizes(x, w, step, pad)?;
    let (places, inside) = (s.out_h * s.out_w, s.channels * s.kh * s.kw);
    if change.shape != [s.images, s.kernels, s.out_h, s.out_w] {
        return Err("تدرج الالتفاف بغير شكل ناتجه".to_owned());
    }
    let one = s.channels * s.high * s.wide;
    let (mut dx, mut dw) = (vec![0.0; x.data.len()], vec![0.0; w.data.len()]);
    for ((x, dx), g) in x
        .data
        .chunks_exact(one)
        .zip(dx.chunks_exact_mut(one))
        .zip(change.data.chunks_exact((s.kernels * places).max(1)))
    {
        let seen = windows(x, &s, step, pad);
        multiply(g, &seen, &mut dw, places, inside);
        let mut back = vec![0.0; places * inside];
        multiply(
            &flipped(s.kernels, places, g),
            &w.data,
            &mut back,
            s.kernels,
            inside,
        );
        let mut from = back.iter();
        each_place(&s, step, pad, |at| {
            if let (Some(v), Some(at)) = (from.next(), at) {
                dx[at] += v;
            }
        });
    }
    Ok((
        Tensor::new(x.shape.clone(), dx),
        Tensor::new(w.shape.clone(), dw),
    ))
}

/// أكبر ما في كل نافذة مربعة، ومواقعها في الأصل. النوافذ لا تتداخل، وما بقي في الطرف يُترك.
pub fn pooled(x: &Tensor, side: usize) -> Made<(Tensor, Tensor)> {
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
    pub fn step(&self, w: &mut [f64], g: &[f64], m: &mut [f64], v: &mut [f64]) {
        let fix_m = 1.0 - self.first.powi(self.step);
        let fix_v = 1.0 - self.second.powi(self.step);
        for (((w, g), m), v) in w.iter_mut().zip(g).zip(m).zip(v) {
            *m = self.first * *m + (1.0 - self.first) * g;
            *v = self.second * *v + (1.0 - self.second) * g * g;
            *w -= self.rate * self.decay * *w;
            *w -= self.rate * (*m / fix_m) / ((*v / fix_v).sqrt() + self.tiny);
        }
    }
}

#[dad_module("_موتر")]
mod module {
    use super::{Adam, Made, Tensor};
    use crate::random::Random;
    use dad_runtime::bridge::{Cx, Raw};
    use dad_runtime::{Eval, Gc, Handle, Value};
    use std::rc::Rc;

    type H = Gc<Handle>;

    fn get(cx: &Cx, h: H) -> Eval<Tensor> {
        cx.handle(h, "هذا ليس موتراً", |t: &mut Tensor| t.clone())
    }

    fn give(cx: &mut Cx, t: Tensor) -> Value {
        // المقبض صغير، وما يحمله كبير. بغير هذا تتراكم الموترات والجامع لا يدري.
        cx.rt.heap.charge(t.data.len() * 8);
        Handle::holding("موتر", t)
    }

    fn fits<T>(cx: &Cx, made: Made<T>) -> Eval<T> {
        made.map_err(|m| cx.invalid(0, m, "شكل لا يصلح").into())
    }

    fn done(cx: &mut Cx, made: Made<Tensor>) -> Eval<Value> {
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
        Ok(get(cx, t)?.data.to_vec())
    }

    /// أطوال المحاور.
    #[dad_function("_شكل")]
    fn shape(cx: &mut Cx, #[ar("م")] t: H) -> Eval<Vec<i64>> {
        Ok(get(cx, t)?.shape.iter().map(|n| *n as i64).collect())
    }

    /// العنصر الوحيد.
    #[dad_function("_عنصر")]
    fn item(cx: &mut Cx, #[ar("م")] t: H) -> Eval<f64> {
        let t = get(cx, t)?;
        if t.data.len() != 1 {
            return fits(
                cx,
                Err(format!("الشكل {} ليس عدداً واحداً", super::shown(&t.shape))),
            );
        }
        Ok(t.data[0])
    }

    /// هل كل الأعداد محدودة؟
    #[dad_function("_محدود")]
    fn finite(cx: &mut Cx, #[ar("م")] t: H) -> Eval<bool> {
        Ok(get(cx, t)?.data.iter().all(|x| x.is_finite()))
    }

    fn pair(name: &str) -> Option<fn(f64, f64) -> f64> {
        Some(match name {
            "+" => |a, b| a + b,
            "-" => |a, b| a - b,
            "*" => |a, b| a * b,
            "/" => |a, b| a / b,
            "**" => f64::powf,
            "أكبر" => f64::max,
            "أصغر" => f64::min,
            ">" => |a, b| f64::from(a > b),
            ">=" => |a, b| f64::from(a >= b),
            "==" => |a, b| f64::from(a == b),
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
        let f = known(cx, pair(&name), &name)?;
        let (a, b) = (get(cx, a)?, get(cx, b)?);
        // دوال معروفة وقت البناء أسرع من مؤشر يُستدعى مع كل عنصر.
        let made = match name.as_str() {
            "+" => super::zip(&a, &b, |a, b| a + b),
            "-" => super::zip(&a, &b, |a, b| a - b),
            "*" => super::zip(&a, &b, |a, b| a * b),
            _ => super::zip(&a, &b, f),
        };
        done(cx, made)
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
        let f = known(cx, pair(&name), &name)?;
        let a = get(cx, a)?;
        let made = match name.as_str() {
            "*" => a.map(|x| x * n),
            "+" => a.map(|x| x + n),
            _ if first => a.map(|x| f(n, x)),
            _ => a.map(|x| f(x, n)),
        };
        done(cx, Ok(made))
    }

    /// دالة على كل عنصر.
    #[dad_function("_طبق")]
    fn apply(cx: &mut Cx, #[ar("العملية")] name: String, #[ar("أ")] a: H) -> Eval<Value> {
        let a = get(cx, a)?;
        let sigmoid = |x: f64| 1.0 / (1.0 + (-x).exp());
        let made = match name.as_str() {
            "أس" => a.map(f64::exp),
            "لو" => a.map(f64::ln),
            "جذر" => a.map(f64::sqrt),
            "مطلق" => a.map(f64::abs),
            "إشارة" => a.map(|x| if x == 0.0 { 0.0 } else { x.signum() }),
            "جيب" => a.map(f64::sin),
            "جتا" => a.map(f64::cos),
            "ظل_عكسي" => a.map(f64::atan),
            "ظل_زائدي" => a.map(f64::tanh),
            "سيني" => a.map(sigmoid),
            "جيلو" => a.map(super::gelu),
            "مشتقة_جيلو" => a.map(super::gelu_slope),
            // لو(1 + ه^س) بلا فيضان.
            "موجب_ناعم" => a.map(|x| x.max(0.0) + (-x.abs()).exp().ln_1p()),
            _ => return known(cx, None, &name),
        };
        done(cx, Ok(made))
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
        done(cx, super::product(&a, &b, flip_a, flip_b))
    }

    /// حل جملة معادلات، أو مقلوب مصفوفتها إن لم تُعطَ الثوابت. وعدم إن لم يكن لها حل واحد.
    #[dad_function("_حل")]
    fn solve(cx: &mut Cx, #[ar("أ")] a: H, #[ar("ب")] b: Option<H>) -> Eval<Value> {
        let a = get(cx, a)?;
        let b = b.map(|b| get(cx, b)).transpose()?;
        let made = fits(cx, super::solved(&a, b.as_ref()))?;
        Ok(made.map_or(Value::Null, |t| give(cx, t)))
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
        let axis = fits(cx, a.axis(axis))?;
        if name != "مجموع" && a.shape[axis] == 0 {
            return fits(cx, Err("لا أكبر في محور فارغ".to_owned()));
        }
        let made = match name.as_str() {
            "مجموع" => super::folded(&a, axis, keep, 0.0, |a, b| a + b, |x, _| x),
            "أكبر" => super::folded(&a, axis, keep, f64::NEG_INFINITY, f64::max, |x, _| x),
            "موقع" => super::largest_at(&a, axis),
            _ => return known(cx, None, &name),
        };
        done(cx, Ok(made))
    }

    /// مجموع كل العناصر.
    #[dad_function("_مجموع_الكل")]
    fn sum(cx: &mut Cx, #[ar("أ")] a: H) -> Eval<f64> {
        Ok(get(cx, a)?.data.iter().sum())
    }

    /// يمدد إلى شكل أكبر.
    #[dad_function("_مدد")]
    fn widen(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        done(cx, super::widened(&a, &shape))
    }

    /// يجمع ما تمدد حتى يعود إلى الشكل.
    #[dad_function("_اجمع_إلى")]
    fn gather(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        done(cx, super::gathered(&a, &shape))
    }

    /// العناصر نفسها بشكل آخر.
    #[dad_function("_بشكل")]
    fn reshape(cx: &mut Cx, #[ar("أ")] a: H, #[ar("الشكل")] shape: Vec<i64>) -> Eval<Value> {
        let (a, shape) = (get(cx, a)?, lengths(cx, shape)?);
        done(cx, a.reshaped(shape))
    }

    /// يبدل ترتيب المحاور.
    #[dad_function("_رتب_المحاور")]
    fn permute(
        cx: &mut Cx, #[ar("أ")] a: H, #[ar("المحاور")] axes: Vec<i64>
    ) -> Eval<Value> {
        let (a, axes) = (get(cx, a)?, lengths(cx, axes)?);
        done(cx, super::permuted(&a, &axes))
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
        let (axis, from, to) = (fits(cx, a.axis(axis))?, whole(cx, from)?, whole(cx, to)?);
        done(cx, super::slice(&a, axis, from, to))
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
        let axis = fits(cx, a.axis(axis))?;
        if shape.len() != a.shape.len() {
            return fits(cx, Err("عدد المحاور مختلف".to_owned()));
        }
        done(cx, super::placed(&a, &shape, axis, from))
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
        let axis = fits(cx, first.axis(axis))?;
        done(cx, super::joined(&all, axis))
    }

    /// صفوف بمواقعها.
    #[dad_function("_صفوف")]
    fn pick(cx: &mut Cx, #[ar("أ")] a: H, #[ar("المواقع")] at: H) -> Eval<Value> {
        let (a, at) = (get(cx, a)?, get(cx, at)?);
        done(cx, super::picked(&a, &at))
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
        done(cx, super::scattered(&rows, &at, &shape))
    }

    /// احتمالات على آخر محور، أو لوغاريتمها.
    #[dad_function("_احتمالات")]
    fn softmax(cx: &mut Cx, #[ar("أ")] a: H, #[ar("لوغاريتم")] log: bool) -> Eval<Value> {
        let a = get(cx, a)?;
        done(cx, super::softmax(&a, log))
    }

    /// خسارة اختيار الفئة، وتدرجها.
    #[dad_function("_خسارة_الفئة")]
    fn class_loss(
        cx: &mut Cx,
        #[ar("الدرجات")] scores: H,
        #[ar("الأهداف")] wanted: H,
    ) -> Eval<(f64, Value)> {
        let (scores, wanted) = (get(cx, scores)?, get(cx, wanted)?);
        let (loss, change) = fits(cx, super::class_loss(&scores, &wanted))?;
        Ok((loss, give(cx, change)))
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
        done(
            cx,
            super::zip(&a, &by, |x, m| if m == 0.0 { other } else { x }),
        )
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
        done(cx, super::convolved(&x, &w, step, pad))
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
        let (dx, dw) = fits(cx, super::convolved_back(&x, &w, &g, step, pad))?;
        Ok((give(cx, dx), give(cx, dw)))
    }

    /// أكبر ما في كل نافذة، ومواقعها.
    #[dad_function("_أكبر_نافذة")]
    fn pool(
        cx: &mut Cx, #[ar("الصور")] x: H, #[ar("الحجم")] side: i64
    ) -> Eval<(Value, Value)> {
        let (x, side) = (get(cx, x)?, whole(cx, side)?);
        let (out, at) = fits(cx, super::pooled(&x, side))?;
        Ok((give(cx, out), give(cx, at)))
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
        let from = get(cx, from)?;
        let same = cx.handle(to, "هذا ليس موتراً", |t: &mut Tensor| {
            if t.shape != from.shape {
                return false;
            }
            for (a, b) in Rc::make_mut(&mut t.data).iter_mut().zip(from.data.iter()) {
                *a = *a * scale + b * by;
            }
            true
        })?;
        if same {
            return Ok(());
        }
        fits(cx, Err("الهدف والمصدر بشكلين مختلفين".to_owned()))
    }

    /// يضع في الموتر أعداد موتر آخر بشكله.
    #[dad_function("_ضع_فيه")]
    fn set(cx: &mut Cx, #[ar("الهدف_")] to: H, #[ar("المصدر")] from: H) -> Eval<()> {
        let from = get(cx, from)?;
        let was = get(cx, to)?.shape;
        if was != from.shape {
            let (a, b) = (super::shown(&was), super::shown(&from.shape));
            return fits(cx, Err(format!("الشكل المطلوب {a}، والمعطى {b}")));
        }
        cx.handle(to, "هذا ليس موتراً", |t: &mut Tensor| *t = from)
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
        let take = |h: &H| {
            cx.handle(*h, "هذا ليس موتراً", |t: &mut Tensor| {
                std::mem::take(&mut t.data)
            })
        };
        // نخرجها ثم نعيدها، فقد يكون اثنان منها مقبضاً واحداً.
        let (mut dw, mut dm, mut dv) = (take(&w)?, take(m)?, take(v)?);
        let same = dw.len() == g.data.len() && dm.len() == dw.len() && dv.len() == dw.len();
        if same {
            by.step(
                Rc::<Vec<f64>>::make_mut(&mut dw),
                &g.data,
                Rc::<Vec<f64>>::make_mut(&mut dm),
                Rc::<Vec<f64>>::make_mut(&mut dv),
            );
        }
        for (h, d) in [(w, dw), (*m, dm), (*v, dv)] {
            cx.handle(h, "هذا ليس موتراً", |t: &mut Tensor| t.data = d)?;
        }
        if same {
            return Ok(());
        }
        fits(cx, Err("الوزن وتدرجه بشكلين مختلفين".to_owned()))
    }

    /// الأعداد بايتات، كل عدد أربعة. أصغر من JSON كثيراً، وتكفي للأوزان.
    #[dad_function("_إلى_بايتات")]
    fn pack(cx: &mut Cx, #[ar("أ")] a: H) -> Eval<Raw> {
        let a = get(cx, a)?;
        let all = a.data.iter().flat_map(|x| (*x as f32).to_le_bytes());
        Ok(Raw(all.collect()))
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
