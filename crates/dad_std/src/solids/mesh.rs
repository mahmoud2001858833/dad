//! المجسم: سطح مغلق من مثلثات، ولكل ضلع مثلث واحد يقابله من الجهة الأخرى.

use std::collections::HashMap;

pub type P3 = [f64; 3];
pub type P2 = [f64; 2];

pub fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn times(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// طوله واحد، أو صفر إن كان بلا طول.
pub fn unit(a: P3) -> P3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 && n.is_finite() {
        times(a, 1.0 / n)
    } else {
        [0.0; 3]
    }
}

/// صندوق محاذٍ للمحاور.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span3 {
    pub low: P3,
    pub high: P3,
}

impl Span3 {
    pub const NONE: Span3 = Span3 {
        low: [f64::INFINITY; 3],
        high: [f64::NEG_INFINITY; 3],
    };

    pub fn of(points: impl IntoIterator<Item = P3>) -> Span3 {
        points.into_iter().fold(Span3::NONE, Span3::with)
    }

    pub fn with(mut self, p: P3) -> Span3 {
        for (k, x) in p.into_iter().enumerate() {
            self.low[k] = self.low[k].min(x);
            self.high[k] = self.high[k].max(x);
        }
        self
    }

    pub fn join(self, o: Span3) -> Span3 {
        self.with(o.low).with(o.high)
    }

    /// التلامس تقاطع.
    pub fn meets(&self, o: &Span3) -> bool {
        (0..3).all(|k| self.low[k] <= o.high[k] && o.low[k] <= self.high[k])
    }

    pub fn size(&self) -> P3 {
        sub(self.high, self.low)
    }
}

/// أكبر مجسم نقبله، حتى لا تمتلئ الذاكرة بخطأ في عدد.
pub const MOST: usize = 4_000_000;

/// الضلع رقم `٣م + ك` يبدأ من الرأس `from` وينتهي عند بداية الضلع التالي في المثلث نفسه.
#[derive(Clone, Default)]
pub struct Solid {
    pub points: Vec<P3>,
    pub from: Vec<u32>,
    pub pair: Vec<u32>,
}

pub fn next(h: usize) -> usize {
    if h % 3 == 2 {
        h - 2
    } else {
        h + 1
    }
}

pub fn before(h: usize) -> usize {
    if h.is_multiple_of(3) {
        h + 2
    } else {
        h - 1
    }
}

/// لماذا لا تصنع هذه المثلثات مجسماً؟
#[derive(Debug, PartialEq, Eq)]
pub enum Broken {
    /// أضلاع بلا مثلث من الجهة الأخرى.
    Open(usize),
    /// رقم رأس لا وجود له.
    Missing(usize),
}

impl Solid {
    pub fn faces(&self) -> usize {
        self.from.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.from.is_empty()
    }

    /// الرؤوس والأوجه، والرأس مكرر إن التقت عنده أوجه بينها زاوية أكبر من `angle` درجة.
    pub fn creased(&self, angle: f64) -> (Vec<P3>, Vec<u32>) {
        let normals: Vec<P3> = (0..self.faces()).map(|f| unit(self.normal(f))).collect();
        let near = angle.to_radians().cos();
        let mut corners = Sets::new(self.from.len());
        for h in 0..self.from.len() {
            let p = self.pair[h] as usize;
            if dot(normals[h / 3], normals[p / 3]) >= near {
                corners.join(h as u32, next(p) as u32);
            }
        }
        let mut place = vec![u32::MAX; self.from.len()];
        let (mut points, mut faces) = (vec![], Vec::with_capacity(self.from.len()));
        for h in 0..self.from.len() {
            let root = corners.root(h as u32) as usize;
            if place[root] == u32::MAX {
                place[root] = points.len() as u32;
                points.push(self.points[self.from[h] as usize]);
            }
            faces.push(place[root]);
        }
        (points, faces)
    }

    pub fn to(&self, h: usize) -> usize {
        self.from[next(h)] as usize
    }

    pub fn corners(&self, face: usize) -> [P3; 3] {
        [0, 1, 2].map(|k| self.points[self.from[3 * face + k] as usize])
    }

    /// عمود الوجه، وطوله ضعف مساحته.
    pub fn normal(&self, face: usize) -> P3 {
        let [a, b, c] = self.corners(face);
        cross(sub(b, a), sub(c, a))
    }

    pub fn span(&self) -> Span3 {
        Span3::of(self.points.iter().copied())
    }

    pub fn volume(&self) -> f64 {
        let o = self.points.first().copied().unwrap_or_default();
        (0..self.faces())
            .map(|f| {
                let [a, b, c] = self.corners(f).map(|p| sub(p, o));
                dot(a, cross(b, c))
            })
            .sum::<f64>()
            / 6.0
    }

    pub fn area(&self) -> f64 {
        (0..self.faces())
            .map(|f| {
                let n = self.normal(f);
                dot(n, n).sqrt() / 2.0
            })
            .sum()
    }

    /// مثلثات بأرقام رؤوسها. كل ضلع يجب أن يقابله ضلع معاكس.
    pub fn of(points: Vec<P3>, faces: &[[u32; 3]]) -> Result<Solid, Broken> {
        let mut waiting: HashMap<(u32, u32), Vec<u32>> = HashMap::with_capacity(faces.len() * 2);
        let mut from = Vec::with_capacity(faces.len() * 3);
        for f in faces {
            if f[0] == f[1] || f[1] == f[2] || f[2] == f[0] {
                continue;
            }
            if let Some(v) = f.iter().find(|v| **v as usize >= points.len()) {
                return Err(Broken::Missing(*v as usize));
            }
            from.extend(f);
        }
        let mut pair = vec![u32::MAX; from.len()];
        let mut left = 0;
        for h in 0..from.len() {
            let (a, b) = (from[h], from[next(h)]);
            match waiting.get_mut(&(b, a)).and_then(Vec::pop) {
                Some(other) => {
                    pair[h] = other;
                    pair[other as usize] = h as u32;
                    left -= 1;
                }
                None => {
                    waiting.entry((a, b)).or_default().push(h as u32);
                    left += 1;
                }
            }
        }
        if left > 0 {
            return Err(Broken::Open(left as usize));
        }
        Ok(Solid { points, from, pair })
    }

    /// يحرّك كل رأس. المصفوفة ثلاثة صفوف من أربعة أعداد. القلب في مرآة يعكس اتجاه الأوجه.
    pub fn moved(&self, m: &[f64; 12]) -> Solid {
        let at = |p: &P3| {
            [0, 1, 2]
                .map(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
        };
        let mut out = Solid {
            points: self.points.iter().map(at).collect(),
            from: self.from.clone(),
            pair: self.pair.clone(),
        };
        let turn = dot(
            [m[0], m[1], m[2]],
            cross([m[4], m[5], m[6]], [m[8], m[9], m[10]]),
        );
        if turn < 0.0 {
            out.flip();
        }
        out
    }

    /// يقلب الداخل خارجاً: المثلث (أ، ب، ج) يصير (أ، ج، ب).
    pub fn flip(&mut self) {
        // الضلع أ←ب كان رقمه ٠، وبعد القلب ب←أ رقمه ٢.
        let moved = |h: usize| h - h % 3 + (2 - h % 3);
        let mut pair = vec![0; self.pair.len()];
        for (h, p) in self.pair.iter().enumerate() {
            pair[moved(h)] = moved(*p as usize) as u32;
        }
        for f in self.from.as_chunks_mut::<3>().0 {
            f.swap(1, 2);
        }
        self.pair = pair;
    }

    /// مجسمات لا يلمس بعضها بعضاً في مجسم واحد.
    pub fn beside(all: &[&Solid]) -> Solid {
        let mut out = Solid::default();
        for s in all {
            let (v, h) = (out.points.len() as u32, out.from.len() as u32);
            out.points.extend(&s.points);
            out.from.extend(s.from.iter().map(|x| x + v));
            out.pair.extend(s.pair.iter().map(|x| x + h));
        }
        out
    }

    /// رقم القطعة التي منها كل رأس، وعدد القطع.
    pub fn pieces(&self) -> (Vec<u32>, usize) {
        let mut sets = Sets::new(self.points.len());
        for h in 0..self.from.len() {
            sets.join(self.from[h], self.to(h) as u32);
        }
        let mut seen = HashMap::new();
        let mut used = vec![false; self.points.len()];
        for v in &self.from {
            used[*v as usize] = true;
        }
        let mut out = vec![u32::MAX; self.points.len()];
        for v in 0..self.points.len() {
            if used[v] {
                let n = seen.len() as u32;
                out[v] = *seen.entry(sets.root(v as u32)).or_insert(n);
            }
        }
        (out, seen.len())
    }

    /// كل قطعة وحدها.
    pub fn split(&self) -> Vec<Solid> {
        let (of, count) = self.pieces();
        let mut out = vec![Solid::default(); count];
        let mut at = vec![0u32; self.points.len()];
        for (v, piece) in of.iter().enumerate() {
            if let Some(s) = out.get_mut(*piece as usize) {
                at[v] = s.points.len() as u32;
                s.points.push(self.points[v]);
            }
        }
        let mut moved = vec![0u32; self.from.len()];
        for f in 0..self.faces() {
            let s = &mut out[of[self.from[3 * f] as usize] as usize];
            for (k, to) in moved[3 * f..3 * f + 3].iter_mut().enumerate() {
                *to = s.from.len() as u32;
                s.from.push(at[self.from[3 * f + k] as usize]);
            }
        }
        for f in 0..self.faces() {
            let s = &mut out[of[self.from[3 * f] as usize] as usize];
            s.pair
                .extend((3 * f..3 * f + 3).map(|h| moved[self.pair[h] as usize]));
        }
        out
    }

    /// يحذف الرؤوس التي لا يستعملها وجه.
    pub fn tidy(&mut self) {
        let mut at = vec![u32::MAX; self.points.len()];
        let mut points = vec![];
        for v in &mut self.from {
            let to = &mut at[*v as usize];
            if *to == u32::MAX {
                *to = points.len() as u32;
                points.push(self.points[*v as usize]);
            }
            *v = *to;
        }
        self.points = points;
    }

    #[cfg(test)]
    pub fn sound(&self) -> bool {
        self.pair.len() == self.from.len()
            && (0..self.from.len()).all(|h| {
                let p = self.pair[h] as usize;
                p != h
                    && self.from[h] as usize != self.to(h)
                    && self.pair[p] as usize == h
                    && self.from[h] as usize == self.to(p)
                    && self.to(h) == self.from[p] as usize
            })
    }
}

/// مجموعات متحدة.
pub struct Sets(Vec<u32>);

impl Sets {
    pub fn new(n: usize) -> Sets {
        Sets((0..n as u32).collect())
    }

    pub fn root(&mut self, mut v: u32) -> u32 {
        while self.0[v as usize] != v {
            self.0[v as usize] = self.0[self.0[v as usize] as usize];
            v = self.0[v as usize];
        }
        v
    }

    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

/// شجرة صناديق: من يلمس هذا الصندوق؟
pub struct Tree {
    /// صندوق العقدة، وبداية ما تحتها وعدده. الورقة وحدها فيها عناصر.
    nodes: Vec<(Span3, u32, u32)>,
    items: Vec<u32>,
    spans: Vec<Span3>,
}

const LEAF: usize = 6;

impl Tree {
    pub fn new(spans: Vec<Span3>) -> Tree {
        let mut t = Tree {
            nodes: vec![],
            items: (0..spans.len() as u32).collect(),
            spans,
        };
        if !t.items.is_empty() {
            let n = t.items.len();
            t.build(0, n);
        }
        t
    }

    fn build(&mut self, start: usize, end: usize) -> usize {
        let spans = &self.spans;
        let of = |i: &u32| spans[*i as usize];
        let all = self.items[start..end]
            .iter()
            .fold(Span3::NONE, |s, i| s.join(of(i)));
        let id = self.nodes.len();
        self.nodes.push((all, start as u32, (end - start) as u32));
        if end - start > LEAF {
            let size = all.size();
            let axis = (0..3).fold(0, |a, b| if size[b] > size[a] { b } else { a });
            let middle = (end - start) / 2;
            let at = |i: &u32| {
                let s = &spans[*i as usize];
                s.low[axis] + s.high[axis]
            };
            self.items[start..end].select_nth_unstable_by(middle, |a, b| at(a).total_cmp(&at(b)));
            self.build(start, start + middle);
            let right = self.build(start + middle, end);
            // الأيسر بعد أبيه مباشرة، فيكفي أن نحفظ موضع الأيمن.
            self.nodes[id] = (all, right as u32, 0);
        }
        id
    }

    pub fn touching(&self, span: &Span3, mut f: impl FnMut(usize)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut todo = vec![0usize];
        while let Some(i) = todo.pop() {
            let (all, start, count) = &self.nodes[i];
            if !all.meets(span) {
                continue;
            }
            if *count == 0 {
                todo.push(i + 1);
                todo.push(*start as usize);
                continue;
            }
            for item in &self.items[*start as usize..(*start + *count) as usize] {
                if self.spans[*item as usize].meets(span) {
                    f(*item as usize);
                }
            }
        }
    }
}
