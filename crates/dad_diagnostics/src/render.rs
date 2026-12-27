use crate::{count_errors, Diagnostic, Severity};
use dad_span::{eastern, SourceMap, Span};
use std::fmt::Write;
use unicode_width::UnicodeWidthChar;

/// أقصى عدد من التشخيصات يُعرض مفصلاً، والباقي يُلخَّص.
pub const MAX_SHOWN: usize = 20;

/// شكل عرض التشخيص. واجهة منفصلة حتى نستبدل العارض دون لمس بقية المترجم.
pub trait Renderer {
    fn render(&self, d: &Diagnostic, sm: &SourceMap) -> String;
}

fn title(d: &Diagnostic) -> String {
    let kind = match (d.severity, d.runtime) {
        (Severity::Error, true) => "خطأ تشغيل",
        (Severity::Error, false) => "خطأ",
        (Severity::Warning, _) => "تحذير",
        (Severity::Note, _) => "ملاحظة",
    };
    match &d.kind {
        Some(name) => format!("{kind}[{name}]"),
        None => format!("{kind}[{}]", d.code),
    }
}

/// أسطر سلسلة الاستدعاء. الأسطر المتكررة تُجمع، والسلسلة الطويلة يُحذف وسطها.
fn trace_lines(d: &Diagnostic, sm: &SourceMap) -> Vec<String> {
    let mut lines: Vec<(String, usize)> = vec![];
    for (name, span) in &d.trace {
        let line = sm.line_col(span.file, span.start as usize).line;
        let text = format!("{name} ← {}:{}", sm.file(span.file).name, eastern(line));
        match lines.last_mut() {
            Some((last, n)) if *last == text => *n += 1,
            _ => lines.push((text, 1)),
        }
    }
    let mut out: Vec<String> = lines
        .into_iter()
        .map(|(text, n)| match n {
            1 => text,
            _ => format!("{text} (تكرر {} مرة)", eastern(n)),
        })
        .collect();
    const FIRST: usize = 8;
    const LAST: usize = 4;
    if out.len() > FIRST + LAST + 1 {
        let hidden = out.len() - FIRST - LAST;
        let gap = format!("... {} استدعاء آخر ...", eastern(hidden));
        out.splice(FIRST..FIRST + hidden, [gap]);
    }
    out
}

fn location(span: Span, sm: &SourceMap) -> String {
    let lc = sm.line_col(span.file, span.start as usize);
    format!(
        "{}، السطر {}، العمود {}",
        sm.file(span.file).name,
        eastern(lc.line),
        eastern(lc.col)
    )
}

/// محرف لا يُرى أو يعبث باتجاه السطر، فنعرض رمزه بدلاً منه.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
        || (c.is_control() && c != '\t')
}

/// النص كما يظهر في الطرفية، وعرضه بالخانات.
fn visible(text: &str) -> (String, usize) {
    let mut out = String::new();
    let mut width = 0;
    for c in text.chars() {
        if c == '\t' {
            out.push_str("    ");
            width += 4;
        } else if is_invisible(c) {
            let shown = format!("‹U+{:04X}›", c as u32);
            width += shown.chars().count();
            out.push_str(&shown);
        } else {
            out.push(c);
            width += c.width().unwrap_or(0);
        }
    }
    (out, width)
}

/// السطر الأطول من هذا يُقتطع حول موضع الخطأ، حتى لا يملأ الشاشة.
const MAX_LINE: usize = 120;
const BEFORE: usize = 40;

/// الجزء المعروض من السطر (بالبايت) حول الموضع `at`.
fn window(text: &str, at: usize) -> std::ops::Range<usize> {
    if text.chars().nth(MAX_LINE).is_none() {
        return 0..text.len();
    }
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(BEFORE - 1)
        .map_or(0, |(i, _)| i);
    let end = text[start..]
        .char_indices()
        .nth(MAX_LINE)
        .map_or(text.len(), |(i, _)| start + i);
    start..end
}

/// الجزء المعروض، مع «...» حيث اقتُطع.
fn cut(text: &str, w: &std::ops::Range<usize>) -> String {
    let dots = |yes| if yes { "..." } else { "" };
    format!(
        "{}{}{}",
        dots(w.start > 0),
        visible(&text[w.clone()]).0,
        dots(w.end < text.len())
    )
}

/// النمط الكامل: مقتطف من الشيفرة وخط تحت موضع الخطأ.
pub struct FullRenderer {
    pub color: bool,
}

impl FullRenderer {
    fn paint(&self, style: &str, text: &str) -> String {
        if self.color && !text.is_empty() {
            format!("\x1b[{style}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

const BLUE: &str = "1;34";

impl Renderer for FullRenderer {
    fn render(&self, d: &Diagnostic, sm: &SourceMap) -> String {
        let main = match d.severity {
            Severity::Error => "1;31",
            Severity::Warning => "1;33",
            Severity::Note => "1;36",
        };
        let mut out = format!(
            "{}: {}\n",
            self.paint(main, &title(d)),
            self.paint("1", &d.message)
        );
        let mut margin = 1;

        if let Some(first) = d.primary_span() {
            let file = sm.file(first.file);
            let mut marks: Vec<(usize, &crate::Label)> = d
                .labels
                .iter()
                .filter(|l| l.span.file == first.file)
                .map(|l| (file.line_col(l.span.start as usize).line, l))
                .collect();
            marks.sort_by_key(|(line, l)| (*line, l.span.start, !l.primary));
            let widest = marks
                .iter()
                .map(|(line, _)| eastern(*line).chars().count())
                .max()
                .unwrap_or(1);
            margin = widest;
            let pad = " ".repeat(widest);
            let bar = self.paint(BLUE, "│");
            let _ = writeln!(
                out,
                "{pad} {} {}",
                self.paint(BLUE, "┌─"),
                location(first, sm)
            );
            let _ = writeln!(out, "{pad} {bar}");

            let mut previous: Option<usize> = None;
            let mut shown = 0..0;
            for (line, label) in marks {
                let text = file.line_text(line);
                let line_start = file.line_start(line);
                // مكان في وسط حرف خلل عندنا، ولا يستحق أن نفقد الرسالة كلها.
                let whole = |i: usize| {
                    (0..=i)
                        .rev()
                        .find(|i| text.is_char_boundary(*i))
                        .unwrap_or(0)
                };
                let from = whole((label.span.start as usize - line_start).min(text.len()));
                if previous != Some(line) || from < shown.start || from > shown.end {
                    match previous {
                        // سطر واحد بين موضعين: نعرضه بدل علامة الحذف.
                        Some(p) if line == p + 2 => {
                            let between = file.line_text(p + 1);
                            self.source_line(
                                &mut out,
                                p + 1,
                                &cut(between, &window(between, 0)),
                                widest,
                            );
                        }
                        Some(p) if line > p + 2 => {
                            let _ = writeln!(out, "{pad} {}", self.paint(BLUE, "·"));
                        }
                        _ => {}
                    }
                    shown = window(text, from);
                    self.source_line(&mut out, line, &cut(text, &shown), widest);
                    previous = Some(line);
                }
                let to = (label.span.end as usize)
                    .saturating_sub(line_start)
                    .clamp(from, shown.end.max(from));
                let to = whole(to).max(from);
                let dots = if shown.start > 0 { 3 } else { 0 };
                let indent = dots + visible(&text[shown.start..from]).1;
                let len = visible(&text[from..to]).1.max(1);
                let (mark, style) = if label.primary {
                    ("^", main)
                } else {
                    ("-", BLUE)
                };
                let _ = writeln!(
                    out,
                    "{pad} {bar} {}{}",
                    " ".repeat(indent),
                    self.paint(
                        style,
                        format!("{} {}", mark.repeat(len), label.text).trim_end()
                    )
                );
            }
            let _ = writeln!(out, "{pad} {bar}");
        }
        let pad = " ".repeat(margin);
        for h in &d.help {
            let _ = writeln!(out, "{pad} = {}: {h}", self.paint("1;32", "مساعدة"));
        }
        for n in &d.notes {
            let _ = writeln!(out, "{pad} = {}: {n}", self.paint("1;36", "ملاحظة"));
        }
        let trace = trace_lines(d, sm);
        if !trace.is_empty() {
            let title = self.paint("1;36", "سلسلة الاستدعاء (الأحدث أولاً)");
            let _ = writeln!(out, "{pad} = {title}:");
            for t in trace {
                let _ = writeln!(out, "{pad}     {t}");
            }
        }
        for (title, cause) in &d.causes {
            let _ = writeln!(out, "\n{}:", self.paint("1;36", title));
            out.push_str(&self.render(cause, sm));
        }
        out
    }
}

impl FullRenderer {
    fn source_line(&self, out: &mut String, line: usize, text: &str, widest: usize) {
        let num = eastern(line);
        let pad = " ".repeat(widest - num.chars().count());
        let row = format!(
            "{pad}{} {} {text}",
            self.paint(BLUE, &num),
            self.paint(BLUE, "│")
        );
        out.push_str(row.trim_end());
        out.push('\n');
    }
}

/// النمط البسيط: بلا خطوط تحتية، للطرفيات التي لا تعرض العربية جيداً.
pub struct SimpleRenderer;

impl Renderer for SimpleRenderer {
    fn render(&self, d: &Diagnostic, sm: &SourceMap) -> String {
        let mut out = format!("{}: {}\n", title(d), d.message);
        let main = d.primary_span();
        if let Some(span) = main {
            let _ = writeln!(out, "  المكان: {}", location(span, sm));
            let file = sm.file(span.file);
            let line = sm.line_col(span.file, span.start as usize).line;
            let text = file.line_text(line);
            let at = (span.start as usize - file.line_start(line)).min(text.len());
            let _ = writeln!(out, "  السطر: {}", cut(text, &window(text, at)).trim());
        }
        for l in &d.labels {
            let part = sm.text(l.span).lines().next().unwrap_or("").trim();
            let part = if part.is_empty() {
                String::new()
            } else {
                format!(" ‹{}›", cut(part, &window(part, 0)))
            };
            if l.primary {
                let _ = writeln!(out, "  في:{part} {}", l.text);
            } else {
                let lc = sm.line_col(l.span.file, l.span.start as usize);
                let _ = writeln!(out, "  وانظر السطر {}:{part} {}", eastern(lc.line), l.text);
            }
        }
        for h in &d.help {
            let _ = writeln!(out, "  مساعدة: {h}");
        }
        for n in &d.notes {
            let _ = writeln!(out, "  ملاحظة: {n}");
        }
        let trace = trace_lines(d, sm);
        if !trace.is_empty() {
            let _ = writeln!(out, "  سلسلة الاستدعاء (الأحدث أولاً):");
            for t in trace {
                let _ = writeln!(out, "    {t}");
            }
        }
        for (title, cause) in &d.causes {
            let _ = writeln!(out, "{title}:\n{}", self.render(cause, sm));
        }
        out.lines().map(|l| format!("{}\n", l.trim_end())).collect()
    }
}

/// نمط JSON: كائن واحد لكل تشخيص، للمحررات والأدوات.
pub struct JsonRenderer;

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 || is_invisible(c) => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(f).collect::<Vec<_>>().join(","))
}

fn json_span(s: Span, sm: &SourceMap) -> String {
    let (a, b) = (
        sm.line_col(s.file, s.start as usize),
        sm.line_col(s.file, s.end as usize),
    );
    format!(
        "\"file\":{},\"start\":{},\"end\":{},\"line\":{},\"column\":{},\"end_line\":{},\"end_column\":{}",
        quote(&sm.file(s.file).name),
        s.start,
        s.end,
        a.line,
        a.col,
        b.line,
        b.col
    )
}

impl Renderer for JsonRenderer {
    fn render(&self, d: &Diagnostic, sm: &SourceMap) -> String {
        let severity = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        format!(
            "{{\"severity\":\"{severity}\",\"code\":{},\"runtime\":{},\"message\":{},\"labels\":{},\"help\":{},\"notes\":{},\"fixes\":{},\"kind\":{},\"trace\":{},\"causes\":{}}}",
            quote(&d.code.to_string()),
            d.runtime,
            quote(&d.message),
            list(&d.labels, |l| format!(
                "{{\"primary\":{},\"text\":{},{}}}",
                l.primary,
                quote(&l.text),
                json_span(l.span, sm)
            )),
            list(&d.help, |h| quote(h)),
            list(&d.notes, |n| quote(n)),
            list(&d.fixes, |f| format!(
                "{{\"title\":{},\"edits\":{}}}",
                quote(&f.title),
                list(&f.edits, |(s, t)| format!("{{{},\"text\":{}}}", json_span(*s, sm), quote(t)))
            )),
            d.kind.as_deref().map_or("null".into(), quote),
            list(&d.trace, |(name, s)| format!("{{\"name\":{},{}}}", quote(name), json_span(*s, sm))),
            list(&d.causes, |(_, c)| self.render(c, sm)),
        )
    }
}

/// يعرض قائمة تشخيصات مرتبة حسب الموقع. نمط JSON يعرضها كلها، وغيره يكتفي بأول ٢٠.
pub fn render_all(
    diags: &[Diagnostic],
    sm: &SourceMap,
    renderer: &dyn Renderer,
    json: bool,
) -> String {
    let mut sorted: Vec<&Diagnostic> = diags.iter().collect();
    sorted.sort_by_key(|d| d.primary_span().map(|s| (s.file.0, s.start)));
    if json {
        return format!("{}\n", list(&sorted, |d| renderer.render(d, sm)));
    }
    let mut out: Vec<String> = sorted
        .iter()
        .take(MAX_SHOWN)
        .map(|d| renderer.render(d, sm))
        .collect();
    let hidden = &sorted[sorted.len().min(MAX_SHOWN)..];
    if !hidden.is_empty() {
        let errors = hidden.iter().filter(|d| d.is_error()).count();
        let rest = if errors > 0 {
            count_errors(errors)
        } else {
            crate::count_warnings(hidden.len())
        };
        out.push(format!(
            "وبقي أيضاً: {rest}. أصلح ما سبق أولاً، فقد يختفي بعضها معه.\n"
        ));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorCode;
    use dad_span::FileId;

    fn sample() -> (SourceMap, Diagnostic) {
        let mut sm = SourceMap::new();
        let src = "متغير المجموع = ٠\nلكل د في مدى(٣)\n    المجمع = المجمع + د\n";
        let f = sm.add("درجات.dad", src);
        let at = |n: &str, len: usize| {
            let i = src.find(n).unwrap();
            Span::new(f, i, i + len)
        };
        let d = Diagnostic::error(ErrorCode::UNDEFINED, "المتغير «المجمع» غير معرّف")
            .label(at("المجمع", 12), "هذا الاسم غير معروف")
            .secondary(at("المجموع", 14), "عُرّف «المجموع» هنا")
            .help("هل تقصد «المجموع»؟")
            .fix("استبدل بـ «المجموع»", at("المجمع", 12), "المجموع");
        (sm, d)
    }

    #[test]
    fn a_place_inside_a_letter_still_shows() {
        let mut sm = SourceMap::new();
        let f = sm.add("أ.dad", "قلم = ١");
        for (from, to) in [(1, 3), (0, 1), (3, 200), (200, 300)] {
            let d =
                Diagnostic::error(ErrorCode::UNDEFINED, "خلل").label(Span::new(f, from, to), "هنا");
            let got = FullRenderer { color: false }.render(&d, &sm);
            assert!(got.contains("قلم = ١"), "{got}");
        }
    }

    #[test]
    fn full_format() {
        let (sm, d) = sample();
        let got = FullRenderer { color: false }.render(&d, &sm);
        let want = "\
خطأ[ض٠٣٠١]: المتغير «المجمع» غير معرّف
  ┌─ درجات.dad، السطر ٣، العمود ٥
  │
١ │ متغير المجموع = ٠
  │       ------- عُرّف «المجموع» هنا
٢ │ لكل د في مدى(٣)
٣ │     المجمع = المجمع + د
  │     ^^^^^^ هذا الاسم غير معروف
  │
  = مساعدة: هل تقصد «المجموع»؟
";
        assert_eq!(got, want);
        assert!(FullRenderer { color: true }
            .render(&d, &sm)
            .contains("\x1b["));
    }

    #[test]
    fn simple_format() {
        let (sm, d) = sample();
        let got = SimpleRenderer.render(&d, &sm);
        assert!(got.contains("في: ‹المجمع› هذا الاسم غير معروف"), "{got}");
        assert!(got.contains("وانظر السطر ١: ‹المجموع›"), "{got}");
    }

    #[test]
    fn json_is_valid_and_complete() {
        let (sm, d) = sample();
        let text = render_all(&[d], &sm, &JsonRenderer, true);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v[0]["code"], "ض٠٣٠١");
        assert_eq!(v[0]["labels"][0]["line"], 3);
        assert_eq!(v[0]["labels"][0]["column"], 5);
        assert_eq!(v[0]["fixes"][0]["edits"][0]["text"], "المجموع");
        for key in ["severity", "message", "help", "notes", "runtime"] {
            assert!(!v[0][key].is_null(), "{key}");
        }
    }

    #[test]
    fn diacritics_take_no_width() {
        let mut sm = SourceMap::new();
        let f = sm.add("a.dad", "مُتَغَيِّر س");
        let s = "مُتَغَيِّر ".len();
        let d = Diagnostic::error(ErrorCode::UNDEFINED, "x").label(Span::new(f, s, s + 2), "هنا");
        let got = FullRenderer { color: false }.render(&d, &sm);
        assert!(got.contains("│       ^ هنا"), "{got}");
    }

    #[test]
    fn hidden_characters_are_shown() {
        let mut sm = SourceMap::new();
        let f = sm.add("a.dad", "س\u{202E} = ١");
        let d = Diagnostic::error(ErrorCode::HIDDEN_DIRECTION, "x").label(Span::new(f, 2, 5), "");
        let got = FullRenderer { color: false }.render(&d, &sm);
        assert!(
            got.contains("‹U+202E›") && !got.contains('\u{202E}'),
            "{got}"
        );
    }

    #[test]
    fn long_lists_are_summarised() {
        let mut sm = SourceMap::new();
        let f = sm.add("a.dad", "س");
        let one = Diagnostic::error(ErrorCode::UNDEFINED, "رسالة")
            .label(Span::new(FileId(f.0), 0, 2), "");
        let got = render_all(&vec![one; 50], &sm, &SimpleRenderer, false);
        assert_eq!(got.matches("رسالة").count(), 20);
        assert!(got.contains("٣٠ خطأً"), "{got}");
    }
}
