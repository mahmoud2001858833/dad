//! يحذف ما لا يغيّر الشكل: ضلعاً أقصر من أن يُطبع، ورأساً في وسط وجه مستوٍ أو على حافة مستقيمة.
//!
//! كل عملية قص تترك رؤوساً كهذه، فلو بقيت لتضاعفت مع كل عملية بعدها.

use super::mesh::*;

/// أقل من هذا بالمليمتر لا يُرى ولا يُطبع.
const SMALL: f64 = 1e-6;

struct Work<'a> {
    s: &'a mut Solid,
    dead: Vec<bool>,
    /// متى مررنا على الرأس آخر مرة.
    seen: Vec<u32>,
    now: u32,
}

impl Work<'_> {
    /// الأضلاع الخارجة من بداية `h`. فارغة إن كانت حول الرأس حلقة لا تنتهي.
    fn around(&self, h: usize) -> Vec<usize> {
        let mut out = vec![h];
        let mut at = h;
        loop {
            at = self.s.pair[before(at)] as usize;
            if at == h {
                return out;
            }
            if out.len() > 4096 {
                return vec![];
            }
            out.push(at);
        }
    }

    /// هل يبقى السطح سليماً لو نقلنا بداية `h` إلى نهايته؟
    fn may(&mut self, h: usize, fan: &[usize], short: bool) -> bool {
        let s = &*self.s;
        let (v, w) = (s.from[h] as usize, s.to(h));
        let other = s.pair[h] as usize;
        let (a, b) = (s.from[before(h)] as usize, s.from[before(other)] as usize);
        if v == w || a == b || a == w || b == v {
            return false;
        }
        // ضلعان بين الرأسين نفسيهما: ضم أحدهما يجعل الآخر يبدأ وينتهي عند رأس واحد.
        if fan.iter().filter(|e| s.to(**e) == w).count() != 1 {
            return false;
        }
        // الجاران المشتركان بين الطرفين يجب أن يكونا رأسي المثلثين وحدهما.
        self.now += 1;
        for e in fan {
            self.seen[s.to(*e)] = self.now;
        }
        let far = self.around(other);
        let common = far
            .iter()
            .filter(|e| self.seen[self.s.to(**e)] == self.now)
            .count();
        let s = &*self.s;
        if far.is_empty() || common != 2 {
            return false;
        }
        // رأسا المثلثين يفقد كل منهما ضلعاً، فلا يكونان على ثلاثة فقط.
        for e in [before(h), before(other)] {
            if self.around(e).len() < 4 {
                return false;
            }
        }
        let (from, to) = (s.points[v], s.points[w]);
        for e in fan {
            let f = e / 3;
            if f == h / 3 || f == other / 3 {
                continue;
            }
            let (p, q) = (s.points[s.to(*e)], s.points[s.from[before(*e)] as usize]);
            let old = cross(sub(p, from), sub(q, from));
            let new = cross(sub(p, to), sub(q, to));
            let (lo, ln) = (dot(old, old).sqrt(), dot(new, new).sqrt());
            let longest = dot(sub(p, q), sub(p, q))
                .max(dot(sub(p, to), sub(p, to)))
                .max(dot(sub(q, to), sub(q, to)));
            // مثلث كالخيط لا اتجاه له.
            let thin = |l: f64, side: f64| l <= SMALL * side.sqrt();
            if thin(lo, longest) {
                if !short && !thin(ln, longest) {
                    // كان خيطاً وصار وجهاً: لا نعرف اتجاهه الصحيح.
                    return false;
                }
                continue;
            }
            if short {
                if dot(old, new) < 0.0 && !thin(ln, longest) {
                    return false;
                }
                continue;
            }
            // الطرف الآخر على مستوى هذا الوجه، والوجه لا ينقلب.
            if (dot(old, sub(to, from)) / lo).abs() > SMALL
                || thin(ln, longest)
                || dot(old, new) < 0.999_999_9 * lo * ln
            {
                return false;
            }
        }
        true
    }

    fn collapse(&mut self, h: usize, fan: &[usize]) {
        let s = &mut *self.s;
        let w = s.to(h) as u32;
        let other = s.pair[h] as usize;
        for e in fan {
            s.from[*e] = w;
        }
        for e in [h, other] {
            let (x, y) = (s.pair[next(e)], s.pair[before(e)]);
            s.pair[x as usize] = y;
            s.pair[y as usize] = x;
            self.dead[e / 3] = true;
        }
    }

    fn pass(&mut self, short: bool) -> bool {
        let mut any = false;
        let mut done = vec![false; self.s.points.len()];
        for h in 0..self.s.from.len() {
            if self.dead[h / 3] {
                continue;
            }
            let v = self.s.from[h] as usize;
            if short {
                let d = sub(self.s.points[self.s.to(h)], self.s.points[v]);
                if dot(d, d) > SMALL * SMALL {
                    continue;
                }
                let fan = self.around(h);
                if !fan.is_empty() && self.may(h, &fan, true) {
                    self.collapse(h, &fan);
                    any = true;
                }
                continue;
            }
            if std::mem::replace(&mut done[v], true) {
                continue;
            }
            let fan = self.around(h);
            if fan.is_empty() || !self.flat(&fan) {
                continue;
            }
            // الأقصر أولاً، فلا يخرج مثلث أطول مما يلزم.
            let mut order = fan.clone();
            let long = |e: &usize| {
                let d = sub(self.s.points[self.s.to(*e)], self.s.points[v]);
                dot(d, d)
            };
            order.sort_by(|a, b| long(a).total_cmp(&long(b)));
            for e in order {
                if self.may(e, &fan, false) {
                    self.collapse(e, &fan);
                    any = true;
                    break;
                }
            }
        }
        any
    }

    /// أوجه الرأس في مستويين على الأكثر. رفض سريع قبل الفحص الدقيق.
    fn flat(&self, fan: &[usize]) -> bool {
        let mut planes: Vec<P3> = vec![];
        for e in fan {
            let n = unit(self.s.normal(e / 3));
            if n == [0.0; 3] || planes.iter().any(|p| dot(*p, n) > 0.999_999_9) {
                continue;
            }
            if planes.len() == 2 {
                return false;
            }
            planes.push(n);
        }
        true
    }
}

pub fn simplify(s: &mut Solid) {
    let faces = s.faces();
    let points = s.points.len();
    let mut w = Work {
        s,
        dead: vec![false; faces],
        seen: vec![0; points],
        now: 0,
    };
    let mut any = false;
    for _ in 0..4 {
        let short = w.pass(true);
        let flat = w.pass(false);
        any |= short || flat;
        if !short && !flat {
            break;
        }
    }
    let dead = w.dead;
    if any {
        compact(s, &dead);
    }
    drop_skins(s);
    s.tidy();
}

/// سطحان متطابقان في قطعتين يتركان بينهما قشرة لا سمك لها. نحذفها، فلا تُعدّ قطعة ولا تصل إلى الطابعة.
fn drop_skins(s: &mut Solid) {
    let (of, count) = s.pieces();
    if count < 2 {
        return;
    }
    // (نقطة من القطعة، ستة أمثال الحجم، ضعف المساحة). التجويف حجمه سالب ويبقى.
    let mut sizes: Vec<(Option<P3>, f64, f64)> = vec![(None, 0.0, 0.0); count];
    for f in 0..s.faces() {
        let [a, b, c] = s.corners(f);
        let size = &mut sizes[of[s.from[3 * f] as usize] as usize];
        let o = *size.0.get_or_insert(a);
        let n = cross(sub(b, a), sub(c, a));
        size.1 += dot(sub(a, o), n);
        size.2 += dot(n, n).sqrt();
    }
    let skin: Vec<bool> = sizes.iter().map(|z| z.1.abs() <= SMALL * z.2).collect();
    if skin.contains(&true) {
        let dead: Vec<bool> = (0..s.faces())
            .map(|f| skin[of[s.from[3 * f] as usize] as usize])
            .collect();
        compact(s, &dead);
    }
}

fn compact(s: &mut Solid, dead: &[bool]) {
    let mut at = vec![0u32; dead.len()];
    let mut n = 0;
    for (f, dead) in dead.iter().enumerate() {
        at[f] = n;
        n += !dead as u32;
    }
    let live = |f: &usize| !dead[*f];
    let faces: Vec<usize> = (0..dead.len()).filter(live).collect();
    s.pair = faces
        .iter()
        .flat_map(|f| 3 * f..3 * f + 3)
        .map(|h| {
            let p = s.pair[h];
            3 * at[p as usize / 3] + p % 3
        })
        .collect();
    s.from = faces
        .iter()
        .flat_map(|f| 3 * f..3 * f + 3)
        .map(|h| s.from[h])
        .collect();
}
