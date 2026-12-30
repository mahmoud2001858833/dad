//! ما تسأل عنه الطابعة: هل يحتاج دعامات؟ هل فيه جدار أرفع مما تخرجه الفوهة؟ هل تبدأ قطعة في الهواء؟

use super::mesh::*;

/// مساحة ما يميل نحو الأسفل أكثر من `angle` درجة عن العمودي، ولا يستند إلى اللوح.
/// ومساحة ما يستند إليه.
pub fn overhang(s: &Solid, angle: f64) -> (f64, f64) {
    let floor = s.span().low[2];
    let steep = -angle.to_radians().sin();
    let (mut hanging, mut resting) = (0.0, 0.0);
    for f in 0..s.faces() {
        let n = s.normal(f);
        let size = dot(n, n).sqrt();
        if size == 0.0 {
            continue;
        }
        let top = s.corners(f).iter().fold(floor, |z, p| z.max(p[2]));
        if n[2] / size < -0.999 && top - floor < 0.02 {
            resting += size / 2.0;
        } else if n[2] / size < steep - 1e-6 {
            hanging += size / 2.0;
        }
    }
    (hanging, resting)
}

/// أرفع جدار: من وسط كل وجه إلى أول وجه يقابله من الداخل. يرجع السمك ومكانه.
pub fn thinnest(s: &Solid) -> Option<(f64, P3)> {
    let tree = Tree::new((0..s.faces()).map(|f| Span3::of(s.corners(f))).collect());
    let reach = {
        let d = s.span().size();
        dot(d, d).sqrt()
    };
    // تكفي عينة موزعة من الأوجه الكثيرة.
    let step = (s.faces() / 20_000).max(1);
    let mut best: Option<(f64, P3)> = None;
    for f in (0..s.faces()).step_by(step) {
        let n = s.normal(f);
        // وجه أصغر من أن يكون جداراً.
        if dot(n, n).sqrt() < 0.02 {
            continue;
        }
        let way = times(unit(n), -1.0);
        let c = s.corners(f);
        let from = times(add(add(c[0], c[1]), c[2]), 1.0 / 3.0);
        let limit = best.map_or(reach, |b| b.0);
        let to = add(from, times(way, limit));
        tree.touching(&Span3::of([from, to]), |g| {
            if g == f || dot(s.normal(g), way) <= 0.0 {
                return;
            }
            if let Some(t) = pierce(from, way, s.corners(g)) {
                // وجهان متقابلان، لا حافة حادة يلتقي عندها وجهان.
                let facing = dot(unit(s.normal(g)), way) > 0.7;
                if facing && t > 1e-4 && best.is_none_or(|b| t < b.0) {
                    best = Some((t, from));
                }
            }
        });
    }
    best
}

fn pierce(from: P3, way: P3, [a, b, c]: [P3; 3]) -> Option<f64> {
    let (x, y) = (sub(b, a), sub(c, a));
    let p = cross(way, y);
    let det = dot(x, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let t = sub(from, a);
    let u = dot(t, p) / det;
    let q = cross(t, x);
    let v = dot(way, q) / det;
    (u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9).then(|| dot(y, q) / det)
}

/// أماكن تبدأ فيها طبقة ولا شيء تحتها: أدنى مواضع السطح التي ليست على اللوح.
pub fn floating(s: &Solid) -> Vec<P3> {
    let floor = s.span().low[2];
    let mut sets = Sets::new(s.points.len());
    let z = |v: u32| s.points[v as usize][2];
    for h in 0..s.from.len() {
        let (a, b) = (s.from[h], s.to(h) as u32);
        if (z(a) - z(b)).abs() < 1e-6 {
            sets.join(a, b);
        }
    }
    let n = s.points.len();
    let mut lowest = vec![false; n];
    let mut facing = vec![0.0; n];
    for v in &s.from {
        lowest[sets.root(*v) as usize] = true;
    }
    for h in 0..s.from.len() {
        let (a, b) = (s.from[h], s.to(h) as u32);
        if z(b) < z(a) - 1e-6 {
            lowest[sets.root(a) as usize] = false;
        }
        facing[sets.root(a) as usize] += unit(s.normal(h / 3))[2];
    }
    (0..n)
        .filter(|v| lowest[*v] && facing[*v] < 0.0 && s.points[*v][2] > floor + 0.02)
        .map(|v| s.points[v])
        .collect()
}
