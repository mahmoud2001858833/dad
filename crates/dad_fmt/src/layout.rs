//! توزيع القطع على الأسطر: سطر واحد إن اتسع، وإلا نفتح الأقواس أو نكسر بعد العوامل.

use crate::pieces::{Kind, Piece};
use crate::{STEP, WIDTH};

pub(crate) fn flat(p: &[Piece]) -> String {
    let mut out = String::new();
    for (i, x) in p.iter().enumerate() {
        if i > 0 && x.space {
            out.push(' ');
        }
        out.push_str(&x.text);
    }
    out
}

/// جملة داخلها تعليقات: نبقي أسطرها كما قسمها كاتبها، ونصلح المسافات والإزاحة.
pub(crate) fn keep_lines(p: &[Piece], indent: usize) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut fresh = false;
    for (i, x) in p.iter().enumerate() {
        if x.kind == Kind::Close {
            depth = depth.saturating_sub(1);
        }
        if fresh {
            let extra = match (depth, x.kind) {
                (0, Kind::Close) => 0,
                (0, _) => 1,
                (d, _) => d,
            };
            newline(&mut out, indent + extra * STEP);
        } else if i > 0 && (x.space || x.comment || p[i - 1].comment) {
            out.push_str(if x.comment { "  " } else { " " });
        }
        out.push_str(&x.text);
        if x.kind == Kind::Open {
            depth += 1;
        }
        fresh = x.newline_after;
    }
    out
}

fn newline(out: &mut String, indent: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', indent));
}

/// هل يتسع النص إن بدأ عند العمود `at`، وبعده `after` محرفاً؟
fn fits(text: &str, at: usize, after: usize) -> bool {
    let mut lines = text.split('\n').map(|l| l.chars().count());
    let first = at + lines.next().unwrap_or(0);
    let mut widths = vec![first];
    widths.extend(lines);
    let last = widths.len() - 1;
    // نص متعدد الأسطر لا نستطيع تقصيره، فلا يُحسب إلا سطرا بدايته ونهايته.
    widths[0] <= WIDTH && widths[last] + after <= WIDTH
}

struct Group {
    open: usize,
    close: usize,
    /// فاصلة أخيرة ثم سطر جديد: الكاتب يريده عنصراً في كل سطر.
    magic: bool,
}

fn groups(p: &[Piece]) -> Vec<Group> {
    let (mut out, mut depth, mut open) = (vec![], 0, 0);
    for (i, x) in p.iter().enumerate() {
        match x.kind {
            Kind::Open => {
                if depth == 0 {
                    open = i;
                }
                depth += 1;
            }
            Kind::Close => {
                depth -= 1;
                if depth == 0 && i > open + 1 {
                    let last = &p[i - 1];
                    out.push(Group {
                        open,
                        close: i,
                        magic: last.kind == Kind::Comma && last.newline_after,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// هل في أي عمق قوس طلب كاتبه تفريقه؟
fn has_magic(p: &[Piece]) -> bool {
    p.windows(2)
        .any(|w| w[0].kind == Kind::Comma && w[0].newline_after && w[1].kind == Kind::Close)
}

/// هل كتب صاحبها خطوات `|>` في أسطر، قبل الرمز أو بعده؟
fn has_steps(p: &[Piece]) -> bool {
    let near = |i: usize| p[i].newline_after || i > 0 && p[i - 1].newline_after;
    (0..p.len()).any(|i| p[i].kind == Kind::Pour && near(i))
}

/// أماكن `|>` خارج الأقواس.
fn pours(p: &[Piece]) -> Vec<usize> {
    let (mut depth, mut out) = (0, vec![]);
    for (i, x) in p.iter().enumerate() {
        match x.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            Kind::Pour if depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

/// سلسلة `|>`: القيمة في سطر، وكل خطوة بعدها في سطر يبدأ بالرمز.
fn steps(p: &[Piece], indent: usize, after: usize, out: &mut String) -> bool {
    let mut cuts = pours(p);
    if cuts.is_empty() {
        return false;
    }
    cuts.push(p.len());
    lay(&p[..cuts[0]], indent, 0, out);
    for w in cuts.windows(2) {
        newline(out, indent + STEP);
        out.push_str("|> ");
        let last = w[1] == p.len();
        lay(
            &p[w[0] + 1..w[1]],
            indent + STEP,
            if last { after } else { 0 },
            out,
        );
    }
    true
}

pub(crate) fn statement(p: &[Piece], indent: usize) -> String {
    let mut out = String::new();
    lay(p, indent, 0, &mut out);
    out
}

fn column(out: &str, indent: usize) -> usize {
    match out.rfind('\n') {
        Some(i) => out[i + 1..].chars().count(),
        None => indent + out.chars().count(),
    }
}

fn lay(p: &[Piece], indent: usize, after: usize, out: &mut String) {
    let one = flat(p);
    let at = column(out, indent);
    if !has_magic(p) && !has_steps(p) && fits(&one, at, after) {
        out.push_str(&one);
        return;
    }
    if steps(p, indent, after, out) {
        return;
    }
    // «أو» و«و» خارج الأقواس: كل طرف في سطر.
    for level in [0, 1] {
        if split_at(p, indent, after, level, out) {
            return;
        }
    }
    let all = groups(p);
    let mut chosen: Vec<bool> = all
        .iter()
        .map(|g| g.magic || has_magic(&p[g.open..=g.close]))
        .collect();
    loop {
        if outside_fits(p, &all, &chosen, at, indent, after) {
            break;
        }
        // أطول قوس لم يُفتح بعد، والأخير عند التساوي.
        let longest = (0..all.len())
            .filter(|i| !chosen[*i])
            .max_by_key(|i| flat(&p[all[*i].open..=all[*i].close]).chars().count());
        match longest {
            Some(i) => chosen[i] = true,
            None => break,
        }
    }
    if !chosen.contains(&true) {
        for level in 2..=5 {
            if split_at(p, indent, after, level, out) {
                return;
            }
        }
        out.push_str(&one);
        return;
    }
    let mut from = 0;
    for (g, _) in all.iter().zip(&chosen).filter(|(_, c)| **c) {
        push_flat(&p[from..=g.open], from, out);
        inside(&p[g.open + 1..g.close], indent + STEP, out);
        newline(out, indent);
        out.push_str(&p[g.close].text);
        from = g.close + 1;
    }
    push_flat(&p[from..], from, out);
}

fn push_flat(p: &[Piece], at: usize, out: &mut String) {
    if at > 0 && p.first().is_some_and(|x| x.space) {
        out.push(' ');
    }
    out.push_str(&flat(p));
}

/// هل تتسع الأسطر التي خارج الأقواس المفتوحة؟
fn outside_fits(
    p: &[Piece],
    all: &[Group],
    chosen: &[bool],
    at: usize,
    indent: usize,
    after: usize,
) -> bool {
    let (mut from, mut start) = (0, at);
    for (g, _) in all.iter().zip(chosen).filter(|(_, c)| **c) {
        if !fits(&flat(&p[from..=g.open]), start, 0) {
            return false;
        }
        from = g.close;
        start = indent;
    }
    fits(&flat(&p[from..]), start, after)
}

/// محتوى قوس مفتوح: عنصر في كل سطر.
fn inside(p: &[Piece], indent: usize, out: &mut String) {
    let mut depth = 0;
    let has_for = p.iter().any(|x| {
        match x.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            _ => {}
        }
        depth == 0 && x.kind == Kind::For
    });
    let (mut from, mut after_for, mut depth) = (0, false, 0);
    let mut cut = |from: usize, to: usize, after: usize| {
        newline(out, indent);
        // عمود البداية يُحسب من السطر الجديد.
        lay(&p[from..to], indent, after, out);
        if after > 0 {
            out.push('،');
        }
    };
    for (i, x) in p.iter().enumerate() {
        match x.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            Kind::Comma if depth == 0 && !has_for => {
                cut(from, i, 1);
                from = i + 1;
            }
            Kind::For if depth == 0 && i > from => {
                cut(from, i, 0);
                from = i;
                after_for = true;
            }
            Kind::If if depth == 0 && after_for => {
                cut(from, i, 0);
                from = i;
            }
            _ => {}
        }
        after_for |= depth == 0 && x.kind == Kind::For;
    }
    if from < p.len() {
        cut(from, p.len(), 0);
    }
}

/// يكسر بعد كل عامل من هذه الأولوية خارج الأقواس. السطر الناقص بعد عامل يكمل في التالي.
fn split_at(p: &[Piece], indent: usize, after: usize, level: u8, out: &mut String) -> bool {
    let mut depth = 0;
    let mut cuts = vec![];
    for (i, x) in p.iter().enumerate() {
        match x.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            Kind::Op(l) if depth == 0 && l == level && i + 1 < p.len() => cuts.push(i + 1),
            // ما بعد «إذا» أو «لكل» داخل تعبير له أولوية أخرى، فلا نكسر هنا.
            Kind::For if depth == 0 && i > 0 => return false,
            _ => {}
        }
    }
    if cuts.is_empty() {
        return false;
    }
    cuts.push(p.len());
    let mut from = 0;
    for (n, to) in cuts.iter().enumerate() {
        let last = n + 1 == cuts.len();
        if n > 0 {
            newline(out, indent + STEP);
        }
        let inner = if n > 0 { indent + STEP } else { indent };
        lay(&p[from..*to], inner, if last { after } else { 0 }, out);
        from = *to;
    }
    true
}
