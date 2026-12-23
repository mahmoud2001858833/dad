//! قارئ لما نحتاجه من TOML: جداول، ونصوص، وأعداد، وقوائم، وجداول في سطر.
//!
//! المعيار لا يقبل مفتاحاً عربياً بلا علامتي تنصيص، والمكتبات الجاهزة ترفضه، ونحن نريد `الاسم = "…"`.
//! وما لا نقبله منه (نصوص في عدة أسطر، ومفاتيح بنقاط، وتواريخ) له رسالة لا صمت.

use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{FileId, Span};

pub type Res<T> = Result<T, Box<Diagnostic>>;

/// أعمق تداخل للقوائم والجداول.
const DEEPEST: usize = 16;

#[derive(Debug, Clone)]
pub enum Item {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<Node>),
    Table(Vec<Entry>),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub item: Item,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub key: String,
    pub key_span: Span,
    pub value: Node,
    /// من أول المفتاح إلى آخر القيمة.
    pub span: Span,
}

/// `[اسم]` أو `[[اسم]]`، وما تحته إلى العنوان التالي. ما قبل أول عنوان جدول بلا اسم.
#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub many: bool,
    pub header: Span,
    pub entries: Vec<Entry>,
}

struct Reader<'a> {
    src: &'a str,
    at: usize,
    file: FileId,
}

pub fn parse(src: &str, file: FileId) -> Res<Vec<Section>> {
    let mut r = Reader { src, at: 0, file };
    if src.starts_with('\u{feff}') {
        r.at = 3;
    }
    // محارف الاتجاه تجعل ما نراه غير ما نقرؤه، في ملف يقرر من أين تأتي الشيفرة.
    let hidden = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if let Some((i, c)) = src.char_indices().find(|(_, c)| hidden(*c)) {
        return Err(r.bad(
            i..i + c.len_utf8(),
            format!("محرف اتجاه خفي ‹U+{:04X}›", c as u32),
            "هنا، ولا يظهر في المحرر",
            "احذفه، أو أعد كتابة السطر",
        ));
    }
    let start = r.span(r.at..r.at);
    let mut out = vec![Section {
        name: String::new(),
        many: false,
        header: start,
        entries: vec![],
    }];
    loop {
        r.blank();
        let Some(c) = r.peek() else { break };
        if c == '[' {
            let section = r.header()?;
            let twice = out
                .iter()
                .find(|s| s.name == section.name && !(s.many && section.many));
            if let (Some(first), false) = (twice, section.name.is_empty()) {
                let d = Diagnostic::error(
                    ErrorCode::MANIFEST_SYNTAX,
                    format!("القسم [{}] مكتوب مرتين", section.name),
                );
                return Err(Box::new(
                    d.label(section.header, "هنا مرة ثانية")
                        .secondary(first.header, "أول مرة")
                        .help("اجمع ما تحتهما في قسم واحد"),
                ));
            }
            out.push(section);
        } else {
            let entry = r.entry(0)?;
            r.end_of_line()?;
            if let Some(last) = out.last_mut() {
                add(&mut last.entries, entry)?;
            }
        }
    }
    Ok(out)
}

fn add(to: &mut Vec<Entry>, e: Entry) -> Res<()> {
    if let Some(first) = to.iter().find(|x| x.key == e.key) {
        let d = Diagnostic::error(
            ErrorCode::MANIFEST_SYNTAX,
            format!("«{}» مكتوب مرتين", e.key),
        );
        return Err(Box::new(
            d.label(e.key_span, "هنا مرة ثانية")
                .secondary(first.key_span, "أول مرة")
                .help("احذف أحدهما"),
        ));
    }
    to.push(e);
    Ok(())
}

impl Reader<'_> {
    fn span(&self, r: std::ops::Range<usize>) -> Span {
        Span::new(self.file, r.start, r.end)
    }

    fn bad(
        &self,
        r: std::ops::Range<usize>,
        message: impl Into<String>,
        label: &str,
        help: &str,
    ) -> Box<Diagnostic> {
        Box::new(
            Diagnostic::error(ErrorCode::MANIFEST_SYNTAX, message)
                .label(self.span(r), label)
                .help(help),
        )
    }

    fn peek(&self) -> Option<char> {
        self.src[self.at..].chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, wanted: char) -> bool {
        let yes = self.peek() == Some(wanted);
        if yes {
            self.at += wanted.len_utf8();
        }
        yes
    }

    /// فاصلة إنجليزية، أو عربية كما تكتبها لوحة المفاتيح.
    fn comma(&mut self) -> bool {
        self.eat(',') || self.eat('،')
    }

    fn while_(&mut self, keep: impl Fn(char) -> bool) -> usize {
        let from = self.at;
        while self.peek().is_some_and(&keep) {
            self.next();
        }
        from
    }

    fn spaces(&mut self) {
        self.while_(|c| c == ' ' || c == '\t');
    }

    /// فراغات وأسطر وتعليقات.
    fn blank(&mut self) {
        loop {
            self.while_(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
            if self.peek() != Some('#') {
                return;
            }
            self.while_(|c| c != '\n');
        }
    }

    /// المحرف التالي وحده، لتوضع تحته العلامة.
    fn here(&self) -> std::ops::Range<usize> {
        self.at..self.at + self.peek().map_or(0, char::len_utf8)
    }

    fn end_of_line(&mut self) -> Res<()> {
        self.spaces();
        match self.peek() {
            None | Some('\n' | '\r' | '#') => Ok(()),
            Some(_) => Err(self.bad(
                self.here(),
                "بقي في السطر ما لم أفهمه",
                "انتهت القيمة قبل هذا",
                "اكتب كل مفتاح في سطر، والنص بين علامتي \" \"",
            )),
        }
    }

    fn header(&mut self) -> Res<Section> {
        let from = self.at;
        self.next();
        let many = self.eat('[');
        self.spaces();
        let (name, _) = self.key()?;
        self.spaces();
        let closed = self.eat(']') && (!many || self.eat(']'));
        if !closed {
            return Err(self.bad(
                from..self.at,
                "عنوان القسم لم يُغلق",
                "هنا",
                "اكتبه هكذا: [اعتماديات]",
            ));
        }
        let header = self.span(from..self.at);
        self.end_of_line()?;
        Ok(Section {
            name,
            many,
            header,
            entries: vec![],
        })
    }

    fn key(&mut self) -> Res<(String, Span)> {
        let from = self.at;
        if let Some(q @ ('"' | '\'')) = self.peek() {
            let text = self.text(q)?;
            return Ok((text, self.span(from..self.at)));
        }
        self.while_(|c| c.is_alphanumeric() || c == '_' || c == '-');
        if self.at == from {
            return Err(self.bad(
                self.here(),
                "توقعت اسماً هنا",
                "ليس اسماً",
                "مثال: الاسم = \"مشروعي\"",
            ));
        }
        if self.peek() == Some('.') {
            return Err(self.bad(
                self.here(),
                "النقطة لا تُقبل في المفاتيح هنا",
                "هنا",
                "ضع الاسم الذي فيه نقطة بين علامتي \" \"",
            ));
        }
        Ok((self.src[from..self.at].to_owned(), self.span(from..self.at)))
    }

    fn entry(&mut self, depth: usize) -> Res<Entry> {
        let from = self.at;
        let (key, key_span) = self.key()?;
        self.spaces();
        if !self.eat('=') {
            return Err(self.bad(
                from..self.at.max(from + 1),
                format!("بعد «{key}» توقعت «=» ثم القيمة"),
                "بلا قيمة",
                "مثال: الاسم = \"مشروعي\"",
            ));
        }
        self.spaces();
        let value = self.value(depth)?;
        Ok(Entry {
            key,
            key_span,
            value,
            span: self.span(from..self.at),
        })
    }

    fn value(&mut self, depth: usize) -> Res<Node> {
        let from = self.at;
        if depth > DEEPEST {
            return Err(self.bad(self.here(), "تداخل عميق أكثر من اللازم", "هنا", "بسّط القيمة"));
        }
        let item = match self.peek() {
            Some(q @ ('"' | '\'')) => Item::Str(self.text(q)?),
            Some('[') => self.list(depth)?,
            Some('{') => self.table(depth)?,
            _ => {
                self.while_(|c| !matches!(c, ',' | '،' | ']' | '}' | '#' | '\n' | '\r' | ' '));
                let word = &self.src[from..self.at];
                match (word, word.parse::<i64>()) {
                    ("true", _) => Item::Bool(true),
                    ("false", _) => Item::Bool(false),
                    (_, Ok(n)) => Item::Int(n),
                    ("", _) => {
                        return Err(self.bad(
                            self.here(),
                            "توقعت قيمة هنا",
                            "لا توجد قيمة",
                            "اكتب النص بين علامتي \" \"",
                        ))
                    }
                    _ => {
                        return Err(self.bad(
                            from..self.at,
                            format!("«{word}» ليست قيمة"),
                            "بلا علامتي تنصيص",
                            &format!("إن كانت نصاً فاكتبها هكذا: \"{word}\""),
                        ))
                    }
                }
            }
        };
        Ok(Node {
            item,
            span: self.span(from..self.at),
        })
    }

    fn list(&mut self, depth: usize) -> Res<Item> {
        let from = self.at;
        self.next();
        let mut all = vec![];
        loop {
            self.blank();
            if self.eat(']') {
                return Ok(Item::List(all));
            }
            if self.peek().is_none() {
                return Err(self.bad(from..from + 1, "القائمة لم تُغلق", "فُتحت هنا", "أغلقها بـ ]"));
            }
            all.push(self.value(depth + 1)?);
            self.blank();
            if !self.comma() && self.peek().is_some_and(|c| c != ']') {
                return Err(self.bad(
                    self.here(),
                    "توقعت فاصلة أو نهاية القائمة",
                    "هنا",
                    "افصل بين القيم بفاصلة، وأغلق القائمة بـ ]",
                ));
            }
        }
    }

    fn table(&mut self, depth: usize) -> Res<Item> {
        let from = self.at;
        self.next();
        let mut all = vec![];
        loop {
            self.blank();
            if self.eat('}') {
                return Ok(Item::Table(all));
            }
            if self.peek().is_none() {
                return Err(self.bad(from..from + 1, "القوس «{» لم يُغلق", "فُتح هنا", "أغلقه بـ }"));
            }
            let entry = self.entry(depth + 1)?;
            add(&mut all, entry)?;
            self.blank();
            if !self.comma() && self.peek().is_some_and(|c| c != '}') {
                return Err(self.bad(
                    self.here(),
                    "توقعت فاصلة أو «}»",
                    "هنا",
                    "مثال: { مسار = \"../أدوات\" }",
                ));
            }
        }
    }

    fn text(&mut self, quote: char) -> Res<String> {
        let from = self.at;
        self.next();
        let mut out = String::new();
        loop {
            let at = self.at;
            match self.next() {
                None | Some('\n' | '\r') => {
                    return Err(self.bad(
                        from..at,
                        "النص لم يُغلق",
                        "بدأ هنا",
                        "أغلقه بعلامة التنصيص نفسها، في السطر نفسه",
                    ))
                }
                Some(c) if c == quote => return Ok(out),
                Some('\\') if quote == '"' => {
                    let made = match self.next() {
                        Some('n') => Some('\n'),
                        Some('t') => Some('\t'),
                        Some('r') => Some('\r'),
                        Some(c @ ('"' | '\\')) => Some(c),
                        Some('u') => {
                            let digits = self.src[self.at..].get(..4);
                            let c = digits
                                .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
                                .and_then(|d| u32::from_str_radix(d, 16).ok())
                                .and_then(char::from_u32);
                            self.at += c.map_or(0, |_| 4);
                            c
                        }
                        _ => None,
                    };
                    let Some(c) = made else {
                        return Err(self.bad(
                            at..self.at,
                            "رمز غير معروف بعد «\\»",
                            "هنا",
                            "للشرطة نفسها اكتب \\\\، أو ضع النص بين ' '",
                        ));
                    };
                    out.push(c);
                }
                Some(c) if c.is_control() && c != '\t' => {
                    return Err(self.bad(
                        at..self.at,
                        format!("محرف خفي ‹U+{:04X}› داخل النص", c as u32),
                        "هنا",
                        "احذفه",
                    ))
                }
                Some(c) => out.push(c),
            }
        }
    }
}

/// النص كما يُكتب في الملف.
pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            '\r' => out += "\\r",
            c if c.is_control() => out += &format!("\\u{:04X}", c as u32),
            c => out.push(c),
        }
    }
    out + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> Result<Vec<Section>, String> {
        parse(src, FileId(0)).map_err(|d| d.message.clone())
    }

    #[test]
    fn reads_what_people_write() {
        let src = "# تعليق\n[حزمة]\nالاسم = \"س\" # آخر\n\"مفتاح بمسافة\" = 'c:\\d'\nأ = [1، \"ب\",\n  true,]\n\n[[x]]\nب = { git = \"u\"، فرع = \"m\" }\n[[x]]\n";
        let all = read(src).unwrap();
        let names: Vec<_> = all.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["", "حزمة", "x", "x"]);
        let e = &all[1].entries;
        assert!(matches!(&e[0].value.item, Item::Str(s) if s == "س"));
        assert!(matches!(&e[1].value.item, Item::Str(s) if s == "c:\\d"));
        assert!(matches!(&e[2].value.item, Item::List(l) if l.len() == 3));
        assert!(matches!(&all[2].entries[0].value.item, Item::Table(t) if t[1].key == "فرع"));
    }

    #[test]
    fn mistakes_have_messages() {
        for (src, part) in [
            ("[حزمة", "لم يُغلق"),
            ("الاسم", "توقعت «=»"),
            ("الاسم = ", "توقعت قيمة"),
            ("الاسم = سارة", "ليست قيمة"),
            ("الاسم = \"س", "النص لم يُغلق"),
            ("أ = 1\nأ = 2", "مرتين"),
            ("[أ]\n[أ]", "مرتين"),
            ("أ = [1", "القائمة لم تُغلق"),
            ("أ = { ب = 1", "لم يُغلق"),
            ("أ = \"\\q\"", "رمز غير معروف"),
            ("أ = \"\\uD800\"", "رمز غير معروف"),
            ("أ = 1 2", "بقي في السطر"),
            ("أ.ب = 1", "النقطة"),
            ("أ = \"ب\u{202e}\"", "U+202E"),
            (&format!("أ = {}", "[".repeat(100_000)), "تداخل"),
        ] {
            let got = read(src).unwrap_err();
            assert!(got.contains(part), "{src:.40}: {got}");
        }
    }

    #[test]
    fn quoted_text_reads_back() {
        for text in ["س", "أ\"ب\\ج", "\n\t\r\u{7}", ""] {
            let all = read(&format!("ن = {}", quoted(text))).unwrap();
            assert!(matches!(&all[0].entries[0].value.item, Item::Str(s) if s == text));
        }
    }
}
