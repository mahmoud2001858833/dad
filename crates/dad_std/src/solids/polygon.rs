//! تقطيع مضلع فيه ثقوب إلى مثلثات، ولا يفشل مهما كان المضلع سيئاً.
//!
//! الطريقة قص الآذان: ثلاث نقاط متتالية لا نقطة داخلها مثلث يُقص، ثم نعيد. وإن لم نجد أذناً
//! سليمة قصصنا أصغرها، لأن سطح المجسم يجب أن يبقى مغلقاً. من يستدعيها يعرف كل ضلع برقم وصلته.

use super::mesh::P2;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// رأس على حدود المضلع، والضلع الذي يخرج منه.
#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub vertex: u32,
    pub link: u32,
}

/// ما يخرج: مثلثات أضلاعها بأرقام وصلاتها، ووصلتان متلاصقتان لا مثلث بينهما.
#[derive(Default)]
pub struct Cut {
    pub faces: Vec<[Corner; 3]>,
    pub glued: Vec<(u32, u32)>,
}

pub fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

pub fn area(points: &[P2]) -> f64 {
    let Some(o) = points.first() else { return 0.0 };
    points.windows(2).map(|w| turn(*o, w[0], w[1])).sum::<f64>() / 2.0
}

struct Node {
    at: P2,
    corner: Corner,
    prev: usize,
    next: usize,
    stamp: u32,
    gone: bool,
}

/// أذن مرشحة. أقصر قطر أولاً، فتخرج المثلثات ممتلئة.
struct Ear(f64, usize, u32);

impl PartialEq for Ear {
    fn eq(&self, o: &Ear) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Ear {}
impl PartialOrd for Ear {
    fn partial_cmp(&self, o: &Ear) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Ear {
    fn cmp(&self, o: &Ear) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

/// مربعات فيها رؤوس المضلع، فلا نفحص إلا القريب.
struct Grid {
    low: P2,
    step: f64,
    wide: usize,
    cells: Vec<Vec<u32>>,
}

impl Grid {
    fn new(nodes: &[Node]) -> Grid {
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for n in nodes {
            for k in 0..2 {
                low[k] = low[k].min(n.at[k]);
                high[k] = high[k].max(n.at[k]);
            }
        }
        let (w, h) = ((high[0] - low[0]).max(1e-9), (high[1] - low[1]).max(1e-9));
        let side = (nodes.len() as f64).sqrt().ceil().max(1.0);
        let step = (w.max(h) / side).max(1e-9);
        let wide = (w / step) as usize + 1;
        let tall = (h / step) as usize + 1;
        let mut g = Grid {
            low,
            step,
            wide,
            cells: vec![vec![]; wide * tall],
        };
        for (i, n) in nodes.iter().enumerate() {
            let (x, y) = g.cell(n.at);
            g.cells[y * wide + x].push(i as u32);
        }
        g
    }

    fn cell(&self, p: P2) -> (usize, usize) {
        let x = ((p[0] - self.low[0]) / self.step).max(0.0) as usize;
        let y = ((p[1] - self.low[1]) / self.step).max(0.0) as usize;
        let tall = self.cells.len() / self.wide;
        (x.min(self.wide - 1), y.min(tall - 1))
    }

    fn any(&self, low: P2, high: P2, mut f: impl FnMut(usize) -> bool) -> bool {
        let ((x0, y0), (x1, y1)) = (self.cell(low), self.cell(high));
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| self.cells[y * self.wide + x].iter().any(|i| f(*i as usize)))
        })
    }
}

fn inside(p: P2, ring: &[P2]) -> bool {
    let mut odd = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
            odd ^= p[0] < x;
        }
    }
    odd
}

/// كل حلقة بترتيب رؤوسها. الخارجية عكس الساعة، والثقوب معها. `at` موضع الرأس على السطح،
/// و`fresh` رقم وصلة جديدة.
pub fn cut(rings: Vec<Vec<Corner>>, at: impl Fn(u32) -> P2, fresh: &mut u32) -> Cut {
    let mut out = Cut::default();
    if let [ring] = rings.as_slice() {
        if ring.len() == 3 {
            out.faces.push([ring[0], ring[1], ring[2]]);
            return out;
        }
    }
    let mut nodes: Vec<Node> = vec![];
    // (أول عقدة، المساحة، النقاط)
    let mut rims: Vec<(usize, f64, Vec<P2>)> = vec![];
    for ring in rings {
        let first = nodes.len();
        let n = ring.len();
        let points: Vec<P2> = ring.iter().map(|c| at(c.vertex)).collect();
        for (i, corner) in ring.into_iter().enumerate() {
            nodes.push(Node {
                at: points[i],
                corner,
                prev: first + (i + n - 1) % n,
                next: first + (i + 1) % n,
                stamp: 0,
                gone: false,
            });
        }
        rims.push((first, area(&points), points));
    }
    let (mut holes, mut outer): (Vec<_>, Vec<_>) = rims.into_iter().partition(|r| r.1 < 0.0);
    if outer.is_empty() {
        outer.append(&mut holes);
    }
    // الأكبر أولاً، فمن يحوي الثقب مرتين نأخذ أصغرهما من الآخر.
    outer.sort_by(|a, b| b.1.total_cmp(&a.1));
    // الثقب الأيمن أولاً، فلا يمر جسر فوق ثقب لم يُربط.
    let right = |r: &(usize, f64, Vec<P2>)| {
        let mut best = 0;
        for (i, p) in r.2.iter().enumerate() {
            if p[0] > r.2[best][0] {
                best = i;
            }
        }
        (r.0 + best, r.2[best])
    };
    let mut holes: Vec<_> = holes.iter().map(right).collect();
    holes.sort_by(|a, b| b.1[0].total_cmp(&a.1[0]));
    for (node, p) in holes {
        let owner = outer
            .iter()
            .rposition(|r| inside(p, &r.2))
            .unwrap_or_default();
        let (to, node) = match shared(&nodes, outer[owner].0, node) {
            Some(both) => both,
            None => (bridge(&nodes, outer[owner].0, p), node),
        };
        join(&mut nodes, to, node, fresh);
    }
    let grid = Grid::new(&nodes);
    for rim in &outer {
        clip(&mut nodes, rim.0, &grid, fresh, &mut out);
    }
    out
}

/// أقرب من هذا بالمليمتر نقطة واحدة.
const SAME: f64 = 1e-9;

fn same(a: P2, b: P2) -> bool {
    (a[0] - b[0]).abs() < SAME && (a[1] - b[1]).abs() < SAME
}

/// رأس مشترك بين الحلقة والثقب: جسر بلا طول. بغيره يُحسب ما بين حدين منطبقين مساحة.
fn shared(nodes: &[Node], start: usize, hole: usize) -> Option<(usize, usize)> {
    let mut found = None;
    let mut h = hole;
    loop {
        let q = nodes[h].at;
        let mut i = start;
        loop {
            if same(nodes[i].at, q) {
                found.get_or_insert((i, h));
                if within(nodes, i, nodes[nodes[h].next].at) {
                    return Some((i, h));
                }
            }
            i = nodes[i].next;
            if i == start {
                break;
            }
        }
        h = nodes[h].next;
        if h == hole {
            return found;
        }
    }
}

/// رأس مكرر، أو نتوء يذهب ويرجع على الخط نفسه. قصه لا يغير شيئاً.
fn spike(a: P2, b: P2, c: P2) -> bool {
    if same(a, b) || same(b, c) || same(a, c) {
        return true;
    }
    let (x, y) = ([a[0] - b[0], a[1] - b[1]], [c[0] - b[0], c[1] - b[1]]);
    let long = x[0].hypot(x[1]).max(y[0].hypot(y[1]));
    x[0] * y[0] + x[1] * y[1] > 0.0 && turn(a, b, c).abs() < SAME * long
}

/// عقدة على الحلقة ترى النقطة `p` التي داخلها.
fn bridge(nodes: &[Node], start: usize, p: P2) -> usize {
    // أقرب ضلع إلى يمين النقطة.
    let (mut best, mut x) = (None, f64::INFINITY);
    let (mut close, mut near) = (start, f64::INFINITY);
    let mut i = start;
    loop {
        let (a, j) = (nodes[i].at, nodes[i].next);
        let b = nodes[j].at;
        let d = (a[0] - p[0]).powi(2) + (a[1] - p[1]).powi(2);
        if d < near {
            (close, near) = (i, d);
        }
        if a[1] <= p[1] && p[1] <= b[1] && a[1] != b[1] {
            let at = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if at >= p[0] && at < x {
                x = at;
                best = Some(if a[0] > b[0] { i } else { j });
            }
        }
        i = j;
        if i == start {
            break;
        }
    }
    let Some(mut best) = best else { return close };
    // هل في المثلث بين النقطة والضلع رأس يحجب؟ نأخذ أقربها زاوية إلى الأفق.
    let corner = nodes[best].at;
    let hit = [x, p[1]];
    let mut slope = f64::INFINITY;
    let mut i = start;
    loop {
        let q = nodes[i].at;
        let (a, b, c) = if corner[1] < p[1] {
            (p, corner, hit)
        } else {
            (p, hit, corner)
        };
        let seen =
            q[0] >= p[0] && turn(a, b, q) >= 0.0 && turn(b, c, q) >= 0.0 && turn(c, a, q) >= 0.0;
        if seen {
            let tan = (q[1] - p[1]).abs() / (q[0] - p[0]);
            let better = tan < slope || (tan == slope && q[0] < nodes[best].at[0]);
            if better && within(nodes, i, p) {
                (best, slope) = (i, tan);
            }
        }
        i = nodes[i].next;
        if i == start {
            break;
        }
    }
    best
}

/// هل الاتجاه من العقدة إلى `p` داخل زاويتها؟
fn within(nodes: &[Node], i: usize, p: P2) -> bool {
    let (a, b, c) = (
        nodes[nodes[i].prev].at,
        nodes[i].at,
        nodes[nodes[i].next].at,
    );
    if turn(a, b, c) >= 0.0 {
        turn(b, c, p) >= 0.0 && turn(a, b, p) >= 0.0
    } else {
        turn(b, c, p) > 0.0 || turn(a, b, p) > 0.0
    }
}

/// يصل ثقباً بالحلقة بضلعين متعاكسين، فيصيران حلقة واحدة.
fn join(nodes: &mut Vec<Node>, a: usize, b: usize, fresh: &mut u32) {
    if nodes[a].corner.vertex == nodes[b].corner.vertex {
        // الرأس نفسه في الحلقتين: نبدل ما بعده بينهما. ضلع بينهما كان سيبدأ وينتهي عند رأس واحد.
        let (x, y) = (nodes[a].next, nodes[b].next);
        let (l, m) = (nodes[a].corner.link, nodes[b].corner.link);
        (nodes[a].next, nodes[a].corner.link) = (y, m);
        (nodes[b].next, nodes[b].corner.link) = (x, l);
        nodes[y].prev = a;
        nodes[x].prev = b;
        return;
    }
    let link = *fresh;
    *fresh += 1;
    let n = nodes.len();
    let (after, back) = (nodes[a].next, nodes[b].prev);
    // نسخة من كل طرف: أ ← ب … ب٢ ← أ٢ …
    let copy = |of: &Node, prev, next, link| Node {
        at: of.at,
        corner: Corner {
            vertex: of.corner.vertex,
            link,
        },
        prev,
        next,
        stamp: 0,
        gone: false,
    };
    let a2 = copy(&nodes[a], n + 1, after, nodes[a].corner.link);
    let b2 = copy(&nodes[b], back, n, link);
    nodes.push(a2);
    nodes.push(b2);
    nodes[after].prev = n;
    nodes[back].next = n + 1;
    nodes[a].next = b;
    nodes[a].corner.link = link;
    nodes[b].prev = a;
}

fn clip(nodes: &mut [Node], start: usize, grid: &Grid, fresh: &mut u32, out: &mut Cut) {
    let mut ring = vec![start];
    let mut i = nodes[start].next;
    while i != start {
        ring.push(i);
        i = nodes[i].next;
    }
    let mut left = ring.len();
    let mut ears = BinaryHeap::new();
    for i in &ring {
        offer(nodes, *i, &mut ears);
    }
    let mut last = start;
    while left > 3 {
        let ear = loop {
            match ears.pop() {
                None => break None,
                Some(Ear(_, i, stamp)) => {
                    if !nodes[i].gone && nodes[i].stamp == stamp && is_ear(nodes, i, grid) {
                        break Some(i);
                    }
                }
            }
        };
        let i = ear.unwrap_or_else(|| {
            // لا أذن سليمة: نقص أقلها ضرراً. الأذن التي مساحتها صفر لا تغير شيئاً.
            let (mut best, mut least) = (last, f64::INFINITY);
            let mut i = last;
            loop {
                let (a, b, c) = (
                    nodes[nodes[i].prev].at,
                    nodes[i].at,
                    nodes[nodes[i].next].at,
                );
                let t = turn(a, b, c);
                let cost = if t < 0.0 { -t * 1e6 } else { t };
                if cost < least {
                    (best, least) = (i, cost);
                }
                i = nodes[i].next;
                if i == last {
                    break best;
                }
            }
        });
        let (a, mut c) = (nodes[i].prev, nodes[i].next);
        if nodes[a].corner.vertex == nodes[c].corner.vertex {
            // ذهاب ورجوع بين رأسين: نلصق الضلعين. مثلث هنا كان سيترك ضلعاً يبدأ وينتهي عند رأس واحد.
            out.glued.push((nodes[a].corner.link, nodes[i].corner.link));
            nodes[i].gone = true;
            nodes[c].gone = true;
            nodes[a].corner.link = nodes[c].corner.link;
            c = nodes[c].next;
            nodes[a].next = c;
            nodes[c].prev = a;
            left -= 2;
            last = a;
            for j in [a, c] {
                nodes[j].stamp += 1;
                offer(nodes, j, &mut ears);
            }
            continue;
        }
        let link = *fresh;
        *fresh += 1;
        let closing = Corner {
            vertex: nodes[c].corner.vertex,
            link,
        };
        out.faces.push([nodes[a].corner, nodes[i].corner, closing]);
        nodes[i].gone = true;
        nodes[a].corner.link = link;
        nodes[a].next = c;
        nodes[c].prev = a;
        left -= 1;
        last = a;
        for j in [a, c] {
            nodes[j].stamp += 1;
            offer(nodes, j, &mut ears);
        }
        if ear.is_none() {
            // ما رُفض من قبل قد يصلح الآن.
            let mut j = nodes[c].next;
            while j != a {
                nodes[j].stamp += 1;
                offer(nodes, j, &mut ears);
                j = nodes[j].next;
            }
        }
    }
    let (b, c) = (nodes[last].next, nodes[nodes[last].next].next);
    match left {
        3 => out
            .faces
            .push([nodes[last].corner, nodes[b].corner, nodes[c].corner]),
        2 => out
            .glued
            .push((nodes[last].corner.link, nodes[b].corner.link)),
        _ => {}
    }
}

fn offer(nodes: &[Node], i: usize, ears: &mut BinaryHeap<Ear>) {
    let (a, b, c) = (
        nodes[nodes[i].prev].at,
        nodes[i].at,
        nodes[nodes[i].next].at,
    );
    if spike(a, b, c) {
        ears.push(Ear(-1.0, i, nodes[i].stamp));
    } else if turn(a, b, c) > 0.0 {
        let d = (c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2);
        ears.push(Ear(d, i, nodes[i].stamp));
    }
}

fn is_ear(nodes: &[Node], i: usize, grid: &Grid) -> bool {
    let (a, b, c) = (
        nodes[nodes[i].prev].at,
        nodes[i].at,
        nodes[nodes[i].next].at,
    );
    if spike(a, b, c) {
        return true;
    }
    // مثلث أرفع من أن يُرى يُترك للآخر، فقد تملؤه أذن أفضل.
    let d = (c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2);
    if turn(a, b, c) <= 1e-12 * d {
        return false;
    }
    let low = [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])];
    let high = [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])];
    !grid.any(low, high, |j| {
        let n = &nodes[j];
        let q = n.at;
        !n.gone
            && q != a
            && q != b
            && q != c
            && turn(a, b, q) >= 0.0
            && turn(b, c, q) >= 0.0
            && turn(c, a, q) >= 0.0
    })
}

/// مثلثات حلقات مسطحة بأرقام نقاطها.
pub fn triangles(points: &[P2], rings: &[Vec<u32>]) -> Vec<[u32; 3]> {
    let corners = rings
        .iter()
        .map(|r| {
            r.iter()
                .map(|v| Corner {
                    vertex: *v,
                    link: 0,
                })
                .collect()
        })
        .collect();
    cut(corners, |v| points[v as usize], &mut 0)
        .faces
        .iter()
        .map(|f| f.map(|c| c.vertex))
        .collect()
}
