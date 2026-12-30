//! مجسمات من رسوم مسطحة: بثق وخراطة وجلد على مقاطع، وأصغر محدب يحوي نقاطاً، ومقطع أفقي.

use super::mesh::*;
use super::polygon::{area, triangles};
use std::collections::HashMap;

/// حلقات الرسم، الخارجية عكس الساعة والثقوب معها. `None` إن لم تكن فيه مساحة.
pub fn oriented(mut rings: Vec<Vec<P2>>) -> Vec<Vec<P2>> {
    for r in &mut rings {
        r.dedup();
        while r.len() > 1 && r.first() == r.last() {
            r.pop();
        }
    }
    rings.retain(|r| r.len() > 2 && area(r).abs() > 1e-12);
    let inside = |p: P2, ring: &[P2]| {
        let mut odd = false;
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a[1] > p[1]) != (b[1] > p[1]) {
                odd ^= p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
            }
        }
        odd
    };
    let depth: Vec<usize> = (0..rings.len())
        .map(|i| {
            // وسط ضلع، لأن رأس الثقب قد يلمس الحد.
            let (a, b) = (rings[i][0], rings[i][1]);
            let p = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            (0..rings.len())
                .filter(|j| *j != i && inside(p, &rings[*j]))
                .count()
        })
        .collect();
    for (r, d) in rings.iter_mut().zip(depth) {
        if (area(r) > 0.0) != d.is_multiple_of(2) {
            r.reverse();
        }
    }
    rings
}

/// يرفع الرسم إلى `height`، مع لف كلي بالراديان وتحجيم الأعلى.
pub fn extrude(rings: &[Vec<P2>], height: f64, turn: f64, scale: P2, steps: usize) -> Solid {
    let flat: Vec<P2> = rings.iter().flatten().copied().collect();
    let mut at = 0u32;
    let index: Vec<Vec<u32>> = rings
        .iter()
        .map(|r| {
            let from = at;
            at += r.len() as u32;
            (from..at).collect()
        })
        .collect();
    let n = flat.len() as u32;
    let point = scale[0] == 0.0 && scale[1] == 0.0;
    let mut points = vec![];
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let (sin, cos) = (turn * t).sin_cos();
        let (kx, ky) = (1.0 + (scale[0] - 1.0) * t, 1.0 + (scale[1] - 1.0) * t);
        if point && i == steps {
            points.push([0.0, 0.0, height]);
            break;
        }
        points.extend(flat.iter().map(|p| {
            let (x, y) = (p[0] * kx, p[1] * ky);
            [x * cos - y * sin, x * sin + y * cos, height * t]
        }));
    }
    let mut faces = vec![];
    for t in triangles(&flat, &index) {
        faces.push([t[0], t[2], t[1]]);
        if !point {
            faces.push(t.map(|v| v + n * steps as u32));
        }
    }
    for i in 0..steps as u32 {
        for ring in &index {
            for (k, a) in ring.iter().enumerate() {
                let b = ring[(k + 1) % ring.len()];
                let (a, b) = (a + n * i, b + n * i);
                if point && i + 1 == steps as u32 {
                    faces.push([a, b, n * steps as u32]);
                    continue;
                }
                // القطر الأقصر، فلا يتجعد السطح مع اللف.
                let far = |x: u32, y: u32| {
                    let d = sub(points[x as usize], points[y as usize]);
                    dot(d, d)
                };
                if far(a, b + n) <= far(b, a + n) {
                    faces.extend([[a, b, b + n], [a, b + n, a + n]]);
                } else {
                    faces.extend([[a, b, a + n], [b, b + n, a + n]]);
                }
            }
        }
    }
    Solid::of(points, &faces).unwrap_or_default()
}

/// جلد يمر على مقاطع متتالية، كل منها حلقة من العدد نفسه. `ring` يصل الآخر بالأول.
pub fn skin(rings: &[Vec<P3>], closed: bool) -> Result<Solid, Broken> {
    let n = rings.first().map_or(0, Vec::len);
    let mut points: Vec<P3> = vec![];
    let mut at: Vec<Vec<u32>> = vec![];
    for r in rings {
        let from = points.len() as u32;
        let same = r.iter().all(|p| {
            let d = sub(*p, r[0]);
            dot(d, d) < 1e-18
        });
        if same {
            points.push(r[0]);
            at.push(vec![from; n]);
        } else {
            points.extend(r);
            at.push((from..from + n as u32).collect());
        }
    }
    let mut faces = vec![];
    let count = at.len();
    for i in 0..if closed { count } else { count - 1 } {
        let (low, high) = (&at[i], &at[(i + 1) % count]);
        for k in 0..n {
            let j = (k + 1) % n;
            let (a, b, c, d) = (low[k], low[j], high[j], high[k]);
            let far = |x: u32, y: u32| {
                let d = sub(points[x as usize], points[y as usize]);
                dot(d, d)
            };
            if far(a, c) <= far(b, d) {
                faces.extend([[a, b, c], [a, c, d]]);
            } else {
                faces.extend([[a, b, d], [b, c, d]]);
            }
        }
    }
    if !closed {
        for (ring, top) in [(&at[0], false), (&at[count - 1], true)] {
            if ring[0] != ring[1] {
                faces.extend(cap(&points, ring, top));
            }
        }
    }
    let mut s = Solid::of(points, &faces)?;
    if s.volume() < 0.0 {
        s.flip();
    }
    Ok(s)
}

/// غطاء حلقة شبه مستوية.
fn cap(points: &[P3], ring: &[u32], top: bool) -> Vec<[u32; 3]> {
    let p = |i: usize| points[ring[i % ring.len()] as usize];
    let normal = (0..ring.len()).fold([0.0; 3], |n, i| {
        add(n, cross(sub(p(i), p(0)), sub(p(i + 1), p(0))))
    });
    let normal = unit(normal);
    let side = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(side, normal));
    let y = cross(normal, x);
    let flat: Vec<P2> = (0..ring.len())
        .map(|i| [dot(p(i), x), dot(p(i), y)])
        .collect();
    triangles(&flat, &[(0..ring.len() as u32).collect()])
        .into_iter()
        .map(|t| {
            let t = t.map(|v| ring[v as usize]);
            if top {
                t
            } else {
                [t[0], t[2], t[1]]
            }
        })
        .collect()
}

/// يدير رسماً حول المحور ع. س البعد عن المحور، وص الارتفاع.
pub fn revolve(rings: &[Vec<P2>], angle: f64, steps: usize) -> Result<Solid, Broken> {
    let full = angle >= std::f64::consts::TAU - 1e-9;
    let count = if full { steps } else { steps + 1 };
    let mut points = vec![];
    let mut at: Vec<Vec<Vec<u32>>> = vec![];
    for ring in rings {
        let mut mine = vec![];
        for p in ring {
            let from = points.len() as u32;
            if p[0].abs() < 1e-9 {
                points.push([0.0, 0.0, p[1]]);
                mine.push(vec![from; count]);
                continue;
            }
            for i in 0..count {
                let (sin, cos) = (angle * i as f64 / steps as f64).sin_cos();
                points.push([p[0] * cos, p[0] * sin, p[1]]);
            }
            mine.push((from..from + count as u32).collect());
        }
        at.push(mine);
    }
    let mut faces = vec![];
    for ring in &at {
        for (k, low) in ring.iter().enumerate() {
            let high = &ring[(k + 1) % ring.len()];
            if low[0] == low[count - 1] && high[0] == high[count - 1] {
                continue;
            }
            for i in 0..steps {
                let j = (i + 1) % count;
                let (a, b, c, d) = (low[i], low[j], high[j], high[i]);
                faces.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
    if !full {
        let flat: Vec<P2> = rings.iter().flatten().copied().collect();
        let mut n = 0u32;
        let index: Vec<Vec<u32>> = rings
            .iter()
            .map(|r| {
                n += r.len() as u32;
                (n - r.len() as u32..n).collect()
            })
            .collect();
        let of: Vec<&Vec<u32>> = at.iter().flatten().collect();
        for t in triangles(&flat, &index) {
            faces.push([t[0], t[1], t[2]].map(|v| of[v as usize][0]));
            faces.push([t[0], t[2], t[1]].map(|v| of[v as usize][count - 1]));
        }
    }
    let mut s = Solid::of(points, &faces)?;
    if s.volume() < 0.0 {
        s.flip();
    }
    Ok(s)
}

/// أصغر مجسم محدب يحوي النقاط. على شبكة دقيقة من الأعداد الصحيحة، فالمقارنة تامة لا تقريب فيها.
pub fn hull(points: &[P3]) -> Option<Solid> {
    const FINE: f64 = 65536.0;
    let mut seen = HashMap::new();
    let mut all: Vec<[i128; 3]> = vec![];
    let mut from: Vec<P3> = vec![];
    for p in points {
        let q = p.map(|x| (x * FINE).round() as i128);
        seen.entry(q).or_insert_with(|| {
            all.push(q);
            from.push(*p);
        });
    }
    let side = |f: &[usize; 3], p: usize| -> i128 {
        let o = all[f[0]];
        let d = |i: usize| [0, 1, 2].map(|k| all[i][k] - o[k]);
        let (a, b, c) = (d(f[1]), d(f[2]), d(p));
        c[0] * (a[1] * b[2] - a[2] * b[1])
            + c[1] * (a[2] * b[0] - a[0] * b[2])
            + c[2] * (a[0] * b[1] - a[1] * b[0])
    };
    let line = |a: usize, b: usize, c: usize| {
        let d = |i: usize| [0, 1, 2].map(|k| all[i][k] - all[a][k]);
        let (x, y) = (d(b), d(c));
        x[1] * y[2] == x[2] * y[1] && x[2] * y[0] == x[0] * y[2] && x[0] * y[1] == x[1] * y[0]
    };
    // أربع نقاط ليست في مستوى واحد.
    let n = all.len();
    let c = (2..n).find(|c| !line(0, 1, *c))?;
    let d = (2..n).find(|d| side(&[0, 1, c], *d) != 0)?;
    let base = if side(&[0, 1, c], d) < 0 {
        [0, 1, c]
    } else {
        [0, c, 1]
    };
    let mut faces = vec![
        base,
        [base[0], d, base[1]],
        [base[1], d, base[2]],
        [base[2], d, base[0]],
    ];
    for p in 0..n {
        if base.contains(&p) || p == d {
            continue;
        }
        let (see, hidden): (Vec<_>, Vec<_>) = faces.iter().partition(|f| side(f, p) > 0);
        if see.is_empty() {
            continue;
        }
        let edges: std::collections::HashSet<(usize, usize)> = see
            .iter()
            .flat_map(|f: &[usize; 3]| [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])])
            .collect();
        faces = hidden;
        // حافة ما يُرى: ضلع معاكسه في وجه لا يُرى.
        let mut rim: Vec<_> = edges
            .iter()
            .filter(|(a, b)| !edges.contains(&(*b, *a)))
            .collect();
        rim.sort_unstable();
        faces.extend(rim.into_iter().map(|(a, b)| [*a, *b, p]));
    }
    let faces: Vec<_> = faces.iter().map(|f| f.map(|v| v as u32)).collect();
    let mut s = Solid::of(from, &faces).ok()?;
    s.tidy();
    super::simplify::simplify(&mut s);
    Some(s)
}

/// حلقات المقطع عند الارتفاع `z`. الرأس الذي على المستوى تماماً يُعدّ فوقه، فلا حالات خاصة.
pub fn section(s: &Solid, z: f64) -> Vec<Vec<P2>> {
    let above = |v: u32| s.points[v as usize][2] >= z;
    // الضلع الذي يصعد في كل وجه، ومنه نخرج إلى الضلع الذي ينزل.
    let mut done = vec![false; s.from.len()];
    let mut out = vec![];
    for first in 0..s.from.len() {
        let up = |h: usize| !above(s.from[h]) && above(s.from[next(h)]);
        if done[first] || !up(first) {
            continue;
        }
        let mut ring = vec![];
        let mut h = first;
        while !std::mem::replace(&mut done[h], true) {
            let (a, b) = (s.points[s.from[h] as usize], s.points[s.to(h)]);
            let t = ((z - a[2]) / (b[2] - a[2])).clamp(0.0, 1.0);
            ring.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            // الضلع النازل في الوجه نفسه، ومعاكسه صاعد في الوجه المجاور.
            let down = [next(h), before(h)]
                .into_iter()
                .find(|e| above(s.from[*e]) && !above(s.from[next(*e)]));
            let Some(down) = down else { break };
            h = s.pair[down] as usize;
        }
        // من يدور هكذا يضع المادة عن يمينه.
        ring.reverse();
        let ring = straight(ring);
        if ring.len() > 2 && area(&ring).abs() > 1e-9 {
            out.push(ring);
        }
    }
    out
}

/// بلا نقاط مكررة ولا نقاط في وسط خط مستقيم.
fn straight(ring: Vec<P2>) -> Vec<P2> {
    let mut out: Vec<P2> = vec![];
    let near = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
    for p in ring {
        if out.last().is_some_and(|q| near(*q, p)) {
            continue;
        }
        while out.len() > 1 && between(out[out.len() - 2], out[out.len() - 1], p) {
            out.pop();
        }
        out.push(p);
    }
    while out.len() > 2 && near(out[0], out[out.len() - 1]) {
        out.pop();
    }
    while out.len() > 3 && between(out[out.len() - 2], out[out.len() - 1], out[0]) {
        out.pop();
    }
    if out.len() > 3 && between(out[out.len() - 1], out[0], out[1]) {
        out.remove(0);
    }
    out
}

fn between(a: P2, b: P2, c: P2) -> bool {
    let (x, y) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    let cross = x[0] * y[1] - x[1] * y[0];
    let dot = x[0] * y[0] + x[1] * y[1];
    dot > 0.0 && cross.abs() <= 1e-7 * dot.max(1e-9)
}
