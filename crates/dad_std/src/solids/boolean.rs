//! جمع مجسمين وطرح أحدهما من الآخر وتقاطعهما.
//!
//! الخوارزمية من رسالة جوليان سميث «Towards robust inexact geometric computation»، وهي التي
//! تبني عليها مكتبة Manifold. الفكرة: لا نسأل «هل تلامسا؟» أبداً. إذا تساوى عددان نتخيل أن أحد
//! المجسمين انزاح قليلاً في اتجاه عمود سطحه، فيكون الجواب دائماً «قبل» أو «بعد»، ويكون واحداً في كل
//! الحسابات. لذلك يخرج السطح مغلقاً دائماً، حتى حين تنطبق الأوجه، مهما تراكمت أخطاء الكسور.
//!
//! «الظل»: نسقط على المستوى س ص، ثم نسأل من فوق من. الأرقام في الأسماء أبعاد الطرفين:
//! ٠ رأس، و١ ضلع، و٢ وجه، و٣ مجسم.

use super::mesh::*;
use super::polygon::{cut, Corner};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Cut,
    Both,
}

fn shadows(p: f64, q: f64, way: f64) -> bool {
    if p == q {
        way < 0.0
    } else {
        p < q
    }
}

/// (ص، ع) على القطعة عند س، من الطرف الأقرب فيكون الخطأ أقل.
fn along(l: P3, r: P3, x: f64) -> P2 {
    let (dl, dr) = (x - l[0], x - r[0]);
    let left = dl.abs() < dr.abs();
    let d = sub(r, l);
    let k = (if left { dl } else { dr }) / d[0];
    if !k.is_finite() || !d[1].is_finite() || !d[2].is_finite() {
        return [l[1], l[2]];
    }
    let from = if left { l } else { r };
    [k * d[1] + from[1], k * d[2] + from[2]]
}

/// حيث تتقاطع قطعتان فوق الشريط نفسه من س: (س، ص، ع على الأولى، ع على الثانية).
fn crossing(pl: P3, pr: P3, ql: P3, qr: P3) -> [f64; 4] {
    let (dl, dr) = (ql[1] - pl[1], qr[1] - pr[1]);
    let left = dl.abs() < dr.abs();
    let mut k = (if left { dl } else { dr }) / (dl - dr);
    if !k.is_finite() {
        k = 0.0;
    }
    let (p, q) = if left { (pl, ql) } else { (pr, qr) };
    let (dp, dq) = (pr[1] - pl[1], qr[1] - ql[1]);
    let first = dp.abs() < dq.abs();
    [
        k * (pr[0] - pl[0]) + p[0],
        k * (if first { dp } else { dq }) + (if first { p[1] } else { q[1] }),
        k * (pr[2] - pl[2]) + p[2],
        k * (qr[2] - ql[2]) + q[2],
    ]
}

/// نجمع نقطتين فقط من طرفي الظل، واحدة داخله وواحدة خارجه.
struct Two<T> {
    all: Vec<T>,
    inside: bool,
}

impl<T> Two<T> {
    fn new() -> Two<T> {
        Two {
            all: Vec::with_capacity(2),
            inside: false,
        }
    }

    fn see(&mut self, inside: bool, make: impl FnOnce() -> T) {
        if self.all.is_empty() || (self.all.len() == 1 && inside != self.inside) {
            self.inside = inside;
            self.all.push(make());
        }
    }
}

struct Pair<'a> {
    p: &'a Solid,
    q: &'a Solid,
    /// أعمدة رؤوس الأول، وإليها ينزاح.
    way: Vec<P3>,
    grow: f64,
}

type Shadow01 = (i32, Option<P2>);

impl Pair<'_> {
    fn way(&self, v: usize, axis: usize) -> f64 {
        self.grow * self.way[v][axis]
    }

    /// رأس من الأول وضلع من الثاني، أو العكس إن كان `back`.
    fn s01(&self, v: usize, e: usize, back: bool) -> Shadow01 {
        let (a, b) = if back {
            (self.q, self.p)
        } else {
            (self.p, self.q)
        };
        let at = a.points[v];
        let (s, t) = (b.from[e] as usize, b.to(e));
        let (ps, pt) = (b.points[s], b.points[t]);
        let mut out = if back {
            shadows(ps[0], at[0], self.way(s, 0)) as i32
                - shadows(pt[0], at[0], self.way(t, 0)) as i32
        } else {
            shadows(at[0], pt[0], self.way(v, 0)) as i32
                - shadows(at[0], ps[0], self.way(v, 0)) as i32
        };
        if out == 0 {
            return (0, None);
        }
        let yz = along(ps, pt, at[0]);
        let seen = if back {
            let far = |p: P3| dot(sub(p, at), sub(p, at));
            let near = if far(ps) < far(pt) { s } else { t };
            shadows(yz[0], at[1], self.way(near, 1))
        } else {
            shadows(at[1], yz[0], self.way(v, 1))
        };
        if !seen {
            out = 0;
        }
        (out, Some(yz))
    }

    /// ضلعان.
    fn s11(&self, ep: usize, eq: usize) -> (i32, Option<[f64; 4]>) {
        let mut out = 0;
        let mut two: Two<(P3, P3)> = Two::new();
        for (v, sign) in [(self.p.from[ep] as usize, -1), (self.p.to(ep), 1)] {
            let (s, yz) = self.s01(v, eq, false);
            if let Some(yz) = yz {
                out += s * sign;
                let at = self.p.points[v];
                two.see(s != 0, || (at, [at[0], yz[0], yz[1]]));
            }
        }
        for (v, sign) in [(self.q.from[eq] as usize, -1), (self.q.to(eq), 1)] {
            let (s, yz) = self.s01(v, ep, true);
            if let Some(yz) = yz {
                out += s * sign;
                let at = self.q.points[v];
                two.see(s != 0, || ([at[0], yz[0], yz[1]], at));
            }
        }
        let (true, [l, r]) = (out != 0, two.all.as_slice()) else {
            return (0, None);
        };
        let x = crossing(l.0, r.0, l.1, r.1);
        let (s, t) = (self.p.from[ep] as usize, self.p.to(ep));
        let far = |v: usize| {
            let d = sub(self.p.points[v], [x[0], x[1], x[2]]);
            dot(d, d)
        };
        let near = if far(s) < far(t) { s } else { t };
        if !shadows(x[2], x[3], self.way(near, 2)) {
            out = 0;
        }
        (out, Some(x))
    }

    /// رأس من الأول ووجه من الثاني، أو العكس إن كان `back`. والعدد الثاني ارتفاع الوجه عنده.
    fn s02(&self, v: usize, face: usize, back: bool) -> (i32, Option<f64>) {
        let (a, b) = if back {
            (self.q, self.p)
        } else {
            (self.p, self.q)
        };
        let at = a.points[v];
        let mut out = 0;
        let mut two: Two<P3> = Two::new();
        let (mut near, mut least) = (0, f64::INFINITY);
        for h in 3 * face..3 * face + 3 {
            let ahead = (b.from[h] as usize) < b.to(h);
            let e = if ahead { h } else { b.pair[h] as usize };
            if back {
                let c = b.from[e] as usize;
                let d = sub(at, b.points[c]);
                if dot(d, d) < least {
                    (near, least) = (c, dot(d, d));
                }
            }
            let (s, yz) = self.s01(v, e, back);
            if let Some(yz) = yz {
                out += if back != ahead { -s } else { s };
                two.see(s != 0, || [yz[0], yz[1], yz[1]]);
            }
        }
        let (true, [l, r]) = (out != 0, two.all.as_slice()) else {
            return (0, None);
        };
        let z = along(*l, *r, at[1])[1];
        let seen = if back {
            shadows(z, at[2], self.way(near, 2))
        } else {
            shadows(at[2], z, self.way(v, 2))
        };
        (if seen { out } else { 0 }, Some(z))
    }

    /// ضلع من الأول يخترق وجهاً من الثاني، أو العكس. العدد اتجاه الاختراق.
    fn x12(&self, e: usize, face: usize, back: bool) -> Option<(i32, P3)> {
        let (a, b) = if back {
            (self.q, self.p)
        } else {
            (self.p, self.q)
        };
        let mut out = 0;
        // (س، ع، ص) على الضلع وعلى الوجه.
        let mut two: Two<(P3, P3)> = Two::new();
        for (v, first) in [(a.from[e] as usize, true), (a.to(e), false)] {
            let (s, z) = self.s02(v, face, back);
            if let Some(z) = z {
                out += if first != back { s } else { -s };
                let p = a.points[v];
                two.see(s != 0, || ([p[0], p[2], p[1]], [p[0], z, p[1]]));
            }
        }
        for h in 3 * face..3 * face + 3 {
            let ahead = (b.from[h] as usize) < b.to(h);
            let other = if ahead { h } else { b.pair[h] as usize };
            let (s, x) = if back {
                self.s11(other, e)
            } else {
                self.s11(e, other)
            };
            if let Some(x) = x {
                out -= if ahead { s } else { -s };
                two.see(s != 0, || {
                    let (on, off) = if back { (x[3], x[2]) } else { (x[2], x[3]) };
                    ([x[0], on, x[1]], [x[0], off, x[1]])
                });
            }
        }
        let (true, [l, r]) = (out != 0, two.all.as_slice()) else {
            return None;
        };
        let x = crossing(l.0, r.0, l.1, r.1);
        Some((out, [x[0], x[3], x[1]]))
    }
}

/// اختراقات أضلاع أحد المجسمين لأوجه الآخر: (الضلع، الوجه، الاتجاه، المكان).
type Hits = Vec<(usize, usize, i32, P3)>;

fn hits(pair: &Pair, tree: &Tree, back: bool) -> Hits {
    let a = if back { pair.q } else { pair.p };
    let mut out = vec![];
    for e in 0..a.from.len() {
        let (s, t) = (a.from[e] as usize, a.to(e));
        if s >= t {
            continue;
        }
        let span = Span3::of([a.points[s], a.points[t]]);
        let first = out.len();
        tree.touching(&span, |f| {
            if let Some((x, p)) = pair.x12(e, f, back) {
                out.push((e, f, x, p));
            }
        });
        out[first..].sort_unstable_by_key(|h| h.1);
    }
    out
}

/// كم مرة يلتف الآخر حول كل رأس: صفر خارجه، وواحد داخله.
fn winding(pair: &Pair, tree: &Tree, hits: &Hits, back: bool) -> Vec<i32> {
    let a = if back { pair.q } else { pair.p };
    // رأسان بينهما ضلع لم يُخترق في جهة واحدة، فيكفي أن نسأل عن أحدهما.
    let mut sets = Sets::new(a.points.len());
    let mut broken = vec![false; a.from.len()];
    for h in hits {
        broken[h.0] = true;
    }
    for (e, broken) in broken.iter().enumerate() {
        let (s, t) = (a.from[e], a.to(e) as u32);
        if s < t && !broken {
            sets.join(s, t);
        }
    }
    let mut out = vec![0; a.points.len()];
    for v in 0..a.points.len() {
        let root = sets.root(v as u32) as usize;
        if root != v {
            // الجذر أصغر رقماً، فقد حُسب.
            out[v] = out[root];
            continue;
        }
        let p = a.points[v];
        let column = Span3 {
            low: [p[0], p[1], f64::NEG_INFINITY],
            high: [p[0], p[1], f64::INFINITY],
        };
        tree.touching(&column, |f| {
            let s = pair.s02(v, f, back).0;
            out[v] += if back { -s } else { s };
        });
    }
    out
}

/// طرف ضلع في الناتج: موضعه على الضلع، ورأسه، وهل يبدأ منه.
#[derive(Clone, Copy)]
struct End {
    along: f64,
    vertex: u32,
    order: usize,
    starts: bool,
}

/// نقرن كل بداية بنهاية، بالترتيب على الضلع.
fn pairs(ends: &mut [End]) -> Vec<(u32, u32)> {
    ends.sort_by(|a, b| {
        b.starts
            .cmp(&a.starts)
            .then(a.along.total_cmp(&b.along))
            .then(a.order.cmp(&b.order))
            .then(a.vertex.cmp(&b.vertex))
    });
    let half = ends.len() / 2;
    debug_assert!(ends.iter().filter(|e| e.starts).count() == half && ends.len().is_multiple_of(2));
    (0..half)
        .map(|i| (ends[i].vertex, ends[i + half].vertex))
        .collect()
}

/// أضلاع الناتج، كل ضلع ومعاكسه متتاليان.
#[derive(Default)]
struct Edges(Vec<(u32, u32, u32)>);

impl Edges {
    fn push(&mut self, left: usize, right: usize, s: u32, t: u32) {
        self.0.push((left as u32, s, t));
        self.0.push((right as u32, t, s));
    }
}

/// رؤوس مجسم أصلي في الناتج: كم مرة يظهر كل منها، وأين أوله.
struct Kept<'a> {
    solid: &'a Solid,
    times: Vec<i32>,
    at: Vec<u32>,
    first_face: usize,
}

impl Kept<'_> {
    fn copies(&self, v: usize, starts: bool, along: f64, out: &mut Vec<End>) {
        let n = self.times[v];
        for k in 0..n.unsigned_abs() {
            out.push(End {
                along,
                vertex: self.at[v] + k,
                order: usize::MAX,
                starts: (n > 0) == starts,
            });
        }
    }

    fn sides(&self, e: usize) -> (usize, usize) {
        let right = self.solid.pair[e] as usize / 3;
        (self.first_face + e / 3, self.first_face + right)
    }

    /// أضلاع قطعها المجسم الآخر، ثم أضلاع لم يمسها.
    fn edges(&self, broken: BTreeMap<usize, Vec<End>>, points: &[P3], out: &mut Edges) {
        let s = self.solid;
        let mut whole = vec![true; s.from.len()];
        for (e, mut ends) in broken {
            whole[e] = false;
            let (a, b) = (s.from[e] as usize, s.to(e));
            let way = sub(s.points[b], s.points[a]);
            for end in &mut ends {
                end.along = dot(points[end.vertex as usize], way);
            }
            self.copies(a, true, dot(s.points[a], way), &mut ends);
            self.copies(b, false, dot(s.points[b], way), &mut ends);
            let (left, right) = self.sides(e);
            for (v, w) in pairs(&mut ends) {
                out.push(left, right, v, w);
            }
        }
        for (e, whole) in whole.iter().enumerate() {
            let (a, b) = (s.from[e] as usize, s.to(e));
            if a > b || !whole {
                continue;
            }
            let n = self.times[a];
            let (left, right) = self.sides(e);
            for k in 0..n.unsigned_abs() {
                let (v, w) = (self.at[a] + k, self.at[b] + k);
                let (v, w) = if n > 0 { (v, w) } else { (w, v) };
                out.push(left, right, v, w);
            }
        }
    }
}

/// عمود كل رأس: مجموع أعمدة أوجهه موزونة بزواياها.
fn ways(s: &Solid) -> Vec<P3> {
    let mut out = vec![[0.0; 3]; s.points.len()];
    for f in 0..s.faces() {
        let n = unit(s.normal(f));
        let c = s.corners(f);
        for k in 0..3 {
            let a = unit(sub(c[(k + 1) % 3], c[k]));
            let b = unit(sub(c[(k + 2) % 3], c[k]));
            let angle = dot(a, b).clamp(-1.0, 1.0).acos();
            let v = &mut out[s.from[3 * f + k] as usize];
            *v = add(*v, times(n, angle));
        }
    }
    out.into_iter().map(unit).collect()
}

fn tree(s: &Solid) -> Tree {
    Tree::new((0..s.faces()).map(|f| Span3::of(s.corners(f))).collect())
}

pub fn combine(p: &Solid, q: &Solid, op: Op) -> Solid {
    let apart = p.is_empty() || q.is_empty() || !p.span().meets(&q.span());
    if apart {
        return match op {
            Op::Add => Solid::beside(&[p, q]),
            Op::Cut => p.clone(),
            Op::Both => Solid::default(),
        };
    }
    let pair = Pair {
        p,
        q,
        way: ways(p),
        // في الجمع ينتفخ الأول فيلتصق بما لمسه، وفي غيره ينكمش فلا تبقى قشرة رقيقة.
        grow: if op == Op::Add { 1.0 } else { -1.0 },
    };
    let (tp, tq) = (tree(p), tree(q));
    let pq = hits(&pair, &tq, false);
    let qp = hits(&pair, &tp, true);
    let wp = winding(&pair, &tq, &pq, false);
    let wq = winding(&pair, &tp, &qp, true);
    let (one, two, sign) = match op {
        Op::Add => (1, 1, -1),
        Op::Cut => (1, 0, -1),
        Op::Both => (0, 0, 1),
    };
    let mut points = vec![];
    let mut keep = |s, w: Vec<i32>, base: i32, first_face| -> Kept {
        let s: &Solid = s;
        let times: Vec<i32> = w.iter().map(|w| base + sign * w).collect();
        let mut at = vec![];
        for (v, n) in times.iter().enumerate() {
            at.push(points.len() as u32);
            points.extend(std::iter::repeat_n(s.points[v], n.unsigned_abs() as usize));
        }
        Kept {
            solid: s,
            times,
            at,
            first_face,
        }
    };
    let kp = keep(p, wp, one, 0);
    let kq = keep(q, wq, two, p.faces());
    let mut cut_p = BTreeMap::<usize, Vec<End>>::new();
    let mut cut_q = BTreeMap::<usize, Vec<End>>::new();
    let mut seams = BTreeMap::<(usize, usize), Vec<End>>::new();
    let mut order = 0;
    for (hits, back) in [(pq, false), (qp, true)] {
        let (a, cuts) = if back {
            (q, &mut cut_q)
        } else {
            (p, &mut cut_p)
        };
        for (e, face, x, at) in hits {
            let n = sign * x;
            let key = |f: usize| if back { (face, f) } else { (f, face) };
            let (left, right) = (key(e / 3), key(a.pair[e] as usize / 3));
            let starts = n < 0;
            order += 1;
            for _ in 0..n.unsigned_abs() {
                let mut end = End {
                    along: 0.0,
                    vertex: points.len() as u32,
                    order,
                    starts,
                };
                points.push(at);
                cuts.entry(e).or_default().push(end);
                end.starts = starts != back;
                seams.entry(right).or_default().push(end);
                end.starts = starts == back;
                seams.entry(left).or_default().push(end);
            }
        }
    }
    let mut edges = Edges::default();
    kp.edges(cut_p, &points, &mut edges);
    kq.edges(cut_q, &points, &mut edges);
    for ((fp, fq), mut ends) in seams {
        // على أطول محاور الخط.
        let size = Span3::of(ends.iter().map(|e| points[e.vertex as usize])).size();
        let axis = (0..3).fold(0, |a, b| if size[b] > size[a] { b } else { a });
        for end in &mut ends {
            end.along = points[end.vertex as usize][axis];
        }
        for (v, w) in pairs(&mut ends) {
            edges.push(fp, p.faces() + fq, v, w);
        }
    }
    let normals = (0..p.faces())
        .map(|f| p.normal(f))
        .chain((0..q.faces()).map(|f| match op {
            Op::Cut => times(q.normal(f), -1.0),
            _ => q.normal(f),
        }))
        .collect::<Vec<_>>();
    let mut out = fill(points, &edges.0, &normals);
    debug_assert!(
        (0..out.from.len()).all(|h| out.pair[h] != u32::MAX && out.from[h] as usize != out.to(h))
    );
    super::simplify::simplify(&mut out);
    out
}

/// يملأ أوجه الناتج بمثلثات، ويصل كل ضلع بمعاكسه.
fn fill(points: Vec<P3>, edges: &[(u32, u32, u32)], normals: &[P3]) -> Solid {
    // أضلاع كل وجه متتابعة.
    let mut start = vec![0usize; normals.len() + 1];
    for e in edges {
        start[e.0 as usize + 1] += 1;
    }
    for f in 0..normals.len() {
        start[f + 1] += start[f];
    }
    let mut sorted = vec![0u32; edges.len()];
    let mut next = start.clone();
    for (i, e) in edges.iter().enumerate() {
        sorted[next[e.0 as usize]] = i as u32;
        next[e.0 as usize] += 1;
    }
    let mut links = Links::new(edges.len() / 2);
    let mut out = Solid {
        points,
        ..Solid::default()
    };
    let mut fresh = links.count();
    for (f, normal) in normals.iter().enumerate() {
        let mine = &sorted[start[f]..start[f + 1]];
        if mine.is_empty() {
            continue;
        }
        let rings = rings(mine, edges);
        // نسقط على المحور الأقرب إلى العمود، مع حفظ اتجاه الدوران.
        let big = (0..3).fold(0, |a, b| {
            if normal[b].abs() > normal[a].abs() {
                b
            } else {
                a
            }
        });
        let (mut x, mut y) = ((big + 1) % 3, (big + 2) % 3);
        if normal[big] < 0.0 {
            (x, y) = (y, x);
        }
        let points = &out.points;
        let at = |v: u32| {
            let p = points[v as usize];
            [p[x], p[y]]
        };
        let cut = cut(rings, at, &mut fresh);
        for (a, b) in cut.glued {
            links.glue(a, b, &mut out.pair);
        }
        for face in cut.faces {
            for c in face {
                let h = out.from.len() as u32;
                out.from.push(c.vertex);
                out.pair.push(u32::MAX);
                links.side(c.link, h, &mut out.pair);
            }
        }
    }
    out
}

/// حلقات من أضلاع متفرقة: كل ضلع يتبعه ضلع يبدأ من نهايته.
fn rings(mine: &[u32], edges: &[(u32, u32, u32)]) -> Vec<Vec<Corner>> {
    let mut by: Vec<(u32, u32)> = mine.iter().map(|i| (edges[*i as usize].1, *i)).collect();
    by.sort_unstable();
    let mut used = vec![false; by.len()];
    let mut out = vec![];
    for first in 0..by.len() {
        if used[first] {
            continue;
        }
        let mut ring = vec![];
        let mut i = first;
        loop {
            used[i] = true;
            let (v, e) = by[i];
            ring.push(Corner {
                vertex: v,
                link: e / 2,
            });
            let to = edges[e as usize].2;
            if to == by[first].0 {
                break;
            }
            let from = by.partition_point(|b| b.0 < to);
            let found = (from..by.len())
                .take_while(|j| by[*j].0 == to)
                .find(|j| !used[*j]);
            match found {
                Some(j) => i = j,
                None => break,
            }
        }
        out.push(ring);
    }
    out
}

/// كل وصلة يستعملها ضلعان. نحفظ الأول حتى يأتي الثاني.
struct Links {
    waiting: Vec<u32>,
    same: Vec<u32>,
}

impl Links {
    fn new(n: usize) -> Links {
        Links {
            waiting: vec![u32::MAX; n],
            same: (0..n as u32).collect(),
        }
    }

    fn count(&self) -> u32 {
        self.waiting.len() as u32
    }

    fn root(&mut self, mut a: u32) -> u32 {
        while self.same.len() <= a as usize {
            self.same.push(self.same.len() as u32);
            self.waiting.push(u32::MAX);
        }
        while self.same[a as usize] != a {
            a = self.same[a as usize];
        }
        a
    }

    fn side(&mut self, link: u32, h: u32, pair: &mut [u32]) {
        let r = self.root(link) as usize;
        let other = self.waiting[r];
        if other == u32::MAX {
            self.waiting[r] = h;
        } else {
            pair[other as usize] = h;
            pair[h as usize] = other;
            self.waiting[r] = u32::MAX;
        }
    }

    /// ضلعان متعاكسان بلا مساحة بينهما: من يقابل هذا يقابل ذاك.
    fn glue(&mut self, a: u32, b: u32, pair: &mut [u32]) {
        let (a, b) = (self.root(a), self.root(b));
        if a == b {
            return;
        }
        let (x, y) = (self.waiting[a as usize], self.waiting[b as usize]);
        self.waiting[a as usize] = u32::MAX;
        self.waiting[b as usize] = u32::MAX;
        self.same[b as usize] = a;
        match (x, y) {
            (u32::MAX, one) | (one, u32::MAX) => self.waiting[a as usize] = one,
            (x, y) => {
                pair[x as usize] = y;
                pair[y as usize] = x;
            }
        }
    }
}

/// جمع كثير: الأصغر مع الأصغر، فلا يمر المجسم الكبير على كل قطعة.
pub fn sum(mut all: Vec<Solid>) -> Solid {
    all.retain(|s| !s.is_empty());
    while all.len() > 1 {
        all.sort_by_key(|s| std::cmp::Reverse(s.faces()));
        let half = all.len() / 2;
        let small = all.split_off(all.len() - 2 * half);
        let mut small = small.into_iter();
        while let (Some(a), Some(b)) = (small.next(), small.next()) {
            all.push(combine(&a, &b, Op::Add));
        }
    }
    all.pop().unwrap_or_default()
}
