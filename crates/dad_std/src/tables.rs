use dad_macros::dad_module;

#[dad_module("_csv")]
mod module {
    use crate::os::bad_format;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Value};
    use dad_span::eastern;

    fn separator(cx: &Cx, i: usize, s: &str) -> Eval<char> {
        let mut all = s.chars();
        match (all.next(), all.next()) {
            (Some(c), None) if !matches!(c, '"' | '\n' | '\r') => Ok(c),
            _ => Err(cx
                .invalid(i, "الفاصلة محرف واحد، وليست \" ولا سطراً جديداً", "هنا")
                .into()),
        }
    }

    /// أكثر فاصل معروف تكراراً في السطر الأول خارج علامات التنصيص.
    fn guess(text: &str) -> char {
        const KNOWN: [char; 5] = [',', '،', '؛', ';', '\t'];
        let (mut counts, mut quoted) = ([0; 5], false);
        for c in text.chars() {
            match c {
                '"' => quoted = !quoted,
                '\n' if !quoted => break,
                c if !quoted => {
                    if let Some(i) = KNOWN.iter().position(|k| *k == c) {
                        counts[i] += 1;
                    }
                }
                _ => {}
            }
        }
        let most = counts.iter().max().copied().unwrap_or(0);
        let at = counts.iter().position(|n| *n == most).unwrap_or(0);
        KNOWN[at]
    }

    /// صفوف: رقم السطر الذي يبدأ عنده الصف، ثم حقوله.
    #[dad_function("_حلّل")]
    fn parse(
        cx: &mut Cx,
        #[ar("النص")] text: String,
        #[ar("الفاصلة")] by: Option<String>,
    ) -> Eval<Vec<Value>> {
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
        let by = match by {
            Some(s) => separator(cx, 1, &s)?,
            None => guess(text),
        };
        let mut rows = vec![];
        let mut row: Vec<Value> = vec![];
        let mut field = String::new();
        let (mut line, mut row_line) = (1, 1);
        let mut chars = text.chars().peekable();
        // هل كُتب شيء في الصف؟ السطر الفارغ ليس صفاً.
        let mut any = false;
        loop {
            match chars.next() {
                Some('"') if field.is_empty() => {
                    any = true;
                    let start = line;
                    loop {
                        match chars.next() {
                            Some('"') if chars.peek() == Some(&'"') => {
                                chars.next();
                                field.push('"');
                            }
                            Some('"') => break,
                            Some(c) => {
                                line += usize::from(c == '\n');
                                field.push(c);
                            }
                            None => {
                                let m =
                                    format!("علامة تنصيص فُتحت في السطر {} ولم تُغلق", eastern(start));
                                return Err(bad_format(cx, m, "تعذر تحليل هذا النص").into());
                            }
                        }
                    }
                }
                Some('\r') if chars.peek() == Some(&'\n') => {}
                end @ (Some('\n') | None) => {
                    if any || !field.is_empty() {
                        row.push(Value::text(std::mem::take(&mut field)));
                        rows.push(Value::tuple(vec![
                            Value::Int(row_line),
                            Value::list(std::mem::take(&mut row)),
                        ]));
                    }
                    any = false;
                    line += 1;
                    row_line = line as i64;
                    if end.is_none() {
                        return Ok(rows);
                    }
                }
                Some(c) if c == by => {
                    any = true;
                    row.push(Value::text(std::mem::take(&mut field)));
                }
                Some(c) => field.push(c),
            }
        }
    }

    /// يكتب صفوفاً من النصوص.
    #[dad_function("_اكتب")]
    fn write(
        cx: &mut Cx,
        #[ar("الصفوف")] rows: Vec<Vec<String>>,
        #[ar("الفاصلة")] by: String,
    ) -> Eval<String> {
        let by = separator(cx, 1, &by)?;
        let mut out = String::new();
        for row in &rows {
            for (i, f) in row.iter().enumerate() {
                if i > 0 {
                    out.push(by);
                }
                let special = |c: char| c == by || matches!(c, '"' | '\n' | '\r');
                // محرف BOM في أول الملف يُحذف عند القراءة، فنحميه بعلامتين.
                let mark = out.is_empty() && f.starts_with('\u{FEFF}');
                // صف فيه حقل فارغ وحيد يحتاج علامتين، وإلا قُرئ سطراً فارغاً.
                if mark || f.contains(special) || (row.len() == 1 && f.is_empty()) {
                    out.push('"');
                    out.push_str(&f.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(f);
                }
            }
            out.push('\n');
        }
        Ok(out)
    }
}

pub use module::MODULE;
