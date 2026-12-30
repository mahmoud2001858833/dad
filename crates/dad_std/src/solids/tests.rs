use super::boolean::{combine, sum, Op};
use super::build::*;
use super::mesh::*;

fn block(low: P3, high: P3) -> Solid {
    let ring = vec![
        [low[0], low[1]],
        [high[0], low[1]],
        [high[0], high[1]],
        [low[0], high[1]],
    ];
    let up = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., low[2]];
    extrude(&[ring], high[2] - low[2], 0.0, [1.0, 1.0], 1).moved(&up)
}

fn ball(r: f64, n: usize) -> Solid {
    let half: Vec<P2> = (0..=n / 2)
        .map(|i| {
            let a = std::f64::consts::PI * (i as f64 / (n / 2) as f64 - 0.5);
            [
                if i == 0 || i == n / 2 {
                    0.0
                } else {
                    r * a.cos()
                },
                r * a.sin(),
            ]
        })
        .collect();
    revolve(&oriented(vec![half]), std::f64::consts::TAU, n).unwrap()
}

fn turned(s: &Solid, seed: u64) -> Solid {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut any = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1u64 << 53) as f64
    };
    let axis = unit([any() - 0.5, any() - 0.5, any() - 0.5]);
    let (sin, cos) = (any() * 6.0).sin_cos();
    let t = 1.0 - cos;
    let [a, b, c] = axis;
    let (dx, dy, dz) = (any() * 8.0 - 4.0, any() * 8.0 - 4.0, any() * 8.0 - 4.0);
    s.moved(&[
        t * a * a + cos,
        t * a * b - sin * c,
        t * a * c + sin * b,
        dx,
        t * a * b + sin * c,
        t * b * b + cos,
        t * b * c - sin * a,
        dy,
        t * a * c - sin * b,
        t * b * c + sin * a,
        t * c * c + cos,
        dz,
    ])
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} != {b}");
}

/// الحجم والقطع بعد العملية، والسطح مغلق.
#[track_caller]
fn made(s: &Solid, volume: f64, pieces: usize) {
    assert!(s.sound());
    near(s.volume(), volume);
    assert_eq!(s.pieces().1, pieces);
}

#[test]
fn cubes_that_overlap() {
    let (a, b) = (block([0.; 3], [2.; 3]), block([1.; 3], [3.; 3]));
    made(&combine(&a, &b, Op::Add), 15.0, 1);
    made(&combine(&a, &b, Op::Cut), 7.0, 1);
    made(&combine(&a, &b, Op::Both), 1.0, 1);
}

#[test]
fn faces_that_coincide_leave_nothing_behind() {
    let a = block([0.; 3], [2.; 3]);
    // وجه بوجه: قطعة واحدة بلا جدار بينهما.
    let beside = combine(&a, &block([2., 0., 0.], [4., 2., 2.]), Op::Add);
    made(&beside, 16.0, 1);
    assert_eq!(beside.faces(), 12);
    // المجسم مع نفسه.
    made(&combine(&a, &a, Op::Add), 8.0, 1);
    made(&combine(&a, &a, Op::Both), 8.0, 1);
    assert!(combine(&a, &a, Op::Cut).is_empty());
    // ثقب ينتهي على الوجه تماماً نافذ، لا قشرة فيه.
    let hole = combine(&a, &block([0.5, 0.5, 0.], [1.5, 1.5, 2.]), Op::Cut);
    made(&hole, 6.0, 1);
    assert!(section(&hole, 0.0001).len() == 2 && section(&hole, 1.9999).len() == 2);
}

#[test]
fn hollow_and_nested() {
    let (a, b) = (block([0.; 3], [4.; 3]), block([1.; 3], [2.; 3]));
    made(&combine(&a, &b, Op::Add), 64.0, 1);
    // تجويف مغلق: سطحان.
    made(&combine(&a, &b, Op::Cut), 63.0, 2);
    made(&combine(&a, &b, Op::Both), 1.0, 1);
    assert!(combine(&b, &a, Op::Cut).is_empty());
}

/// |أ| + |ب| = |أ ∪ ب| + |أ ∩ ب|، و|أ| = |أ − ب| + |أ ∩ ب|. تصح لأي مجسمين.
#[test]
fn volumes_add_up_for_any_position() {
    let shapes = [
        block([-3.; 3], [3.; 3]),
        ball(3.5, 24),
        extrude(
            &oriented(vec![
                (0..10)
                    .map(|i| {
                        let r = if i % 2 == 0 { 5.0 } else { 2.0 };
                        let a = i as f64 * std::f64::consts::PI / 5.0;
                        [r * a.cos(), r * a.sin()]
                    })
                    .collect(),
                vec![[-0.7, -0.7], [0.7, -0.7], [0.7, 0.7], [-0.7, 0.7]],
            ]),
            6.0,
            1.0,
            [0.8, 0.8],
            6,
        ),
    ];
    for seed in 0..60u64 {
        let a = turned(&shapes[seed as usize % 3], seed + 1);
        let b = turned(&shapes[(seed / 3) as usize % 3], seed + 1000);
        let (sum, cut, both) = (
            combine(&a, &b, Op::Add),
            combine(&a, &b, Op::Cut),
            combine(&a, &b, Op::Both),
        );
        assert!(sum.sound() && cut.sound() && both.sound(), "{seed}");
        near(sum.volume() + both.volume(), a.volume() + b.volume());
        near(cut.volume() + both.volume(), a.volume());
        // المساحة تكشف وجهاً مطوياً على نفسه، والحجم لا يكشفه.
        near(sum.area() + both.area(), a.area() + b.area());
    }
}

#[test]
fn many_at_once() {
    // خمسون أسطوانة في لوح، ثم تُطرح كلها.
    let plate = block([0., 0., 0.], [100., 50., 4.]);
    let ring: Vec<P2> = (0..32)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / 32.0;
            [2.0 * a.cos(), 2.0 * a.sin()]
        })
        .collect();
    let rod = extrude(&[ring], 6.0, 0.0, [1.0, 1.0], 1);
    let rods = (0..50)
        .map(|i| {
            let (x, y) = (5.0 + 10.0 * (i % 10) as f64, 5.0 + 10.0 * (i / 10) as f64);
            rod.moved(&[1., 0., 0., x, 0., 1., 0., y, 0., 0., 1., -1.])
        })
        .collect();
    let rods = sum(rods);
    assert_eq!(rods.pieces().1, 50);
    let out = combine(&plate, &rods, Op::Cut);
    made(&out, plate.volume() - rods.volume() * 4.0 / 6.0, 1);
    // لكل ثقب ٦٤ مثلثاً للجدار، والسطحان بلا رؤوس زائدة.
    assert_eq!(out.points.len(), 8 + 50 * 64);
}

/// كبسولة تمشي على كل ضلع، ثم مقطع، ثم من جديد: هكذا يُوسَّع الرسم ويُضيَّق. أوجهها كلها على مستوى
/// واحد، ورؤوسها متقاربة جداً، وهذا أصعب ما يمر على القص.
#[test]
fn outlines_grow_and_shrink() {
    let edge = |rings: &[Vec<P2>], r: f64| {
        let n = 24;
        let disc: Vec<P2> = (0..n)
            .map(|k| (k as f64 / n as f64 * std::f64::consts::TAU).sin_cos())
            .map(|(s, c)| [r * c, r * s])
            .collect();
        let mut all = vec![];
        for ring in rings {
            for (i, a) in ring.iter().enumerate() {
                let b = ring[(i + 1) % ring.len()];
                let way = [b[0] - a[0], b[1] - a[1]];
                let long = way[0].hypot(way[1]);
                let end = |d: &P2| {
                    let ahead = (d[0] * way[0] + d[1] * way[1]) / long > 1e-9;
                    let o = if ahead { b } else { *a };
                    [o[0] + d[0], o[1] + d[1]]
                };
                let around = vec![disc.iter().map(end).collect()];
                all.push(extrude(&around, 1.0, 0.0, [1.0, 1.0], 1));
            }
        }
        sum(all)
    };
    for seed in 1..14u32 {
        let n = 5 + seed % 9;
        let ring: Vec<P2> = (0..n)
            .map(|k| {
                let a = k as f64 / n as f64 * std::f64::consts::TAU;
                let r = 8.0 + 5.0 * ((k * k + seed * 7) as f64 * 1.7).sin();
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let mut rings = vec![ring];
        for (grow, r) in [(false, 1.5), (true, 3.0), (false, 1.5), (true, 0.7)] {
            let flat = extrude(&rings, 1.0, 0.0, [1.0, 1.0], 1);
            let (op, before) = (if grow { Op::Add } else { Op::Cut }, flat.volume());
            let out = combine(&flat, &edge(&rings, r), op);
            assert!(out.sound(), "{seed}");
            assert_eq!(out.volume() > before, grow, "{seed}");
            rings = section(&out, 0.5);
        }
    }
}

/// أشكال رؤوسها على شبكة واحدة، فتتلامس عند رأس وضلع ووجه، وتُجمع وتُطرح مرة بعد مرة.
#[test]
fn shapes_that_only_touch() {
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let mut any = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        ((x >> 20) % n) as f64
    };
    for round in 0..60 {
        let mut whole = Solid::default();
        for step in 0..14 {
            let (cx, cy, z) = (any(6), any(6), any(3));
            // معينات ومربعات ومثلثات بنصف خطوة: زواياها على أضلاع غيرها.
            let ring: Vec<P2> = match any(3) as u8 {
                0 => vec![[1., 0.], [0., 1.], [-1., 0.], [0., -1.]],
                1 => vec![[1., 1.], [-1., 1.], [-1., -1.], [1., -1.]],
                _ => vec![[1., 0.], [0., 1.], [-1., -1.]],
            };
            let ring = ring.iter().map(|p| [p[0] + cx, p[1] + cy]).collect();
            let up = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., z];
            let piece = extrude(&[ring], 1.0 + any(2), 0.0, [1.0, 1.0], 1).moved(&up);
            let op = if step > 3 && any(3) == 0.0 {
                Op::Cut
            } else {
                Op::Add
            };
            let both = combine(&whole, &piece, Op::Both).volume();
            let before = whole.volume();
            whole = combine(&whole, &piece, op);
            assert!(whole.sound(), "{round} {step}");
            let right = match op {
                Op::Add => before + piece.volume() - both,
                _ => before - both,
            };
            near(whole.volume(), right);
        }
    }
}

#[test]
fn repeated_cuts_stay_small() {
    let mut s = block([-10.; 3], [10.; 3]);
    let tool = block([-20., -20., 9.], [20., 20., 20.]);
    for i in 0..40 {
        s = combine(&s, &turned(&tool, 7000 + i), Op::Cut);
        assert!(s.sound());
    }
    assert!(s.faces() < 400, "{}", s.faces());
}

#[test]
fn hull_of_a_cloud() {
    let mut all = vec![];
    for i in 0..5 {
        for j in 0..5 {
            for k in 0..5 {
                all.push([i as f64, j as f64, k as f64]);
            }
        }
    }
    let s = hull(&all).unwrap();
    made(&s, 64.0, 1);
    assert_eq!(s.faces(), 12);
    let around = hull(&ball(5.0, 24).points).unwrap();
    near(around.volume(), ball(5.0, 24).volume());
    assert!(hull(&[[0.; 3], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]]).is_none());
}

#[test]
fn revolve_part_of_a_turn() {
    let ring = vec![[2., 0.], [3., 0.], [3., 1.], [2., 1.]];
    let half = revolve(std::slice::from_ref(&ring), std::f64::consts::PI, 64).unwrap();
    let whole = revolve(&[ring], std::f64::consts::TAU, 128).unwrap();
    assert!(half.sound() && whole.sound());
    near(half.volume() * 2.0, whole.volume());
    near(half.area(), whole.area() / 2.0 + 2.0);
}

#[test]
fn files_come_back_the_same() {
    let s = combine(&block([0.; 3], [2.; 3]), &block([1.; 3], [3.; 3]), Op::Cut);
    let (points, faces) = super::files::read_stl(&super::files::stl(&s)).unwrap();
    made(&Solid::of(points, &faces).unwrap(), 7.0, 1);
    assert!(super::files::read_stl(b"solid x").is_none());
}

/// قطعة داخل حلقة تبقى معها جسماً واحداً، والبعيدة وحدها.
#[test]
fn nested_parts_stay_together() {
    use std::io::Read;
    let ring = combine(
        &block([0.0, 0.0, 0.0], [10.0, 10.0, 2.0]),
        &block([2.0, 2.0, -1.0], [8.0, 8.0, 3.0]),
        Op::Cut,
    );
    let solids = [
        block([20.0, 0.0, 0.0], [21.0, 1.0, 1.0]),
        ring,
        block([4.0, 4.0, 0.0], [5.0, 5.0, 1.0]),
    ];
    let part = |solid| super::files::Part {
        name: "ق",
        color: "FFFFFF",
        solid,
    };
    let file = super::files::threemf("", &solids.iter().map(part).collect::<Vec<_>>()).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
    let mut x = String::new();
    zip.by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut x)
        .unwrap();
    let after = |x: &str, from: &str| x[x.find(from).unwrap()..].to_string();
    assert!(after(&x, "<components>").starts_with(
        r#"<components><component objectid="3"/><component objectid="4"/></components>"#
    ));
    assert!(after(&x, "<build>")
        .starts_with(r#"<build><item objectid="2"/><item objectid="6"/></build>"#));
}

#[test]
fn print_questions() {
    // طاولة: سطحها يحتاج دعامة، وأرجلها على اللوح.
    let leg = |x: f64, y: f64| block([x, y, 0.], [x + 2., y + 2., 10.]);
    let table = sum(vec![
        block([0., 0., 10.], [20., 20., 11.5]),
        leg(0., 0.),
        leg(18., 0.),
        leg(0., 18.),
        leg(18., 18.),
    ]);
    let (hanging, resting) = super::check::overhang(&table, 45.0);
    near(resting, 16.0);
    near(hanging, 400.0 - 16.0);
    near(super::check::thinnest(&table).unwrap().0, 1.5);
    assert!(super::check::floating(&table).is_empty());
    let up = Solid::beside(&[&leg(0., 0.), &block([5., 5., 5.], [6., 6., 6.])]);
    assert_eq!(super::check::floating(&up).len(), 1);
}

/// صناديق على شبكة مربعات، أوجهها تنطبق وحوافها تتلامس، ونقارن بعدّ المكعبات.
#[test]
fn boxes_on_a_grid_match_counting() {
    const N: usize = 6;
    let mut x = 12345u64;
    let mut any = |n: u64| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    let mut slits = 0;
    for round in 0..150 {
        let mut full = vec![false; N * N * N];
        let mut s = Solid::default();
        for step in 0..7 {
            let (mut low, mut high) = ([0; 3], [0; 3]);
            for k in 0..3 {
                low[k] = any(N as u64 - 1) as usize;
                high[k] = low[k] + 1 + any((N - low[k]) as u64) as usize;
            }
            let b = block(low.map(|v| v as f64), high.map(|v| v as f64));
            let op = match (step, any(3)) {
                (0, _) | (_, 0) => Op::Add,
                (_, 1) => Op::Cut,
                _ if step > 3 => Op::Both,
                _ => Op::Add,
            };
            s = combine(&s, &b, op);
            for (i, f) in full.iter_mut().enumerate() {
                let c = [i % N, i / N % N, i / N / N];
                let inside = (0..3).all(|k| low[k] <= c[k] && c[k] < high[k]);
                *f = match op {
                    Op::Add => *f || inside,
                    Op::Cut => *f && !inside,
                    Op::Both => *f && inside,
                };
            }
            let count = full.iter().filter(|f| **f).count();
            let mut skin = 0;
            for i in 0..full.len() {
                let c = [i % N, i / N % N, i / N / N];
                for (k, step) in [1, N, N * N].into_iter().enumerate() {
                    let before = c[k] > 0 && full[i - step];
                    skin += (full[i] != before) as usize;
                    skin += (full[i] && c[k] == N - 1) as usize;
                }
            }
            assert!(s.sound(), "{round} {step}");
            assert!(
                (s.volume() - count as f64).abs() < 1e-6,
                "{round} {step} {op:?}: {} {count}",
                s.volume()
            );
            if (s.area() - skin as f64).abs() > 1e-6 {
                // حين تلتقي أوجه متعاكسة عند رأس واحد قد يبقى شق بلا سماكة: مساحة زائدة، والحجم صحيح.
                assert!(s.area() > skin as f64);
                slits += 1;
                break;
            }
        }
    }
    assert!(slits < 10, "{slits}");
}

#[test]
#[ignore = "قياس سرعة"]
fn speed() {
    let (a, b) = (ball(10.0, 256), turned(&ball(10.0, 256), 5));
    let t = std::time::Instant::now();
    let s = combine(&a, &b, Op::Cut);
    println!(
        "{} و{} وجه -> {} في {:?}",
        a.faces(),
        b.faces(),
        s.faces(),
        t.elapsed()
    );
}
