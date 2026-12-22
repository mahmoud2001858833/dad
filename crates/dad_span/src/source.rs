#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId(pub u32);

/// جزء من ملف، من البايت `start` إلى ما قبل البايت `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(file: FileId, start: usize, end: usize) -> Self {
        Span {
            file,
            start: start as u32,
            end: end as u32,
        }
    }

    /// مدى يغطي الاثنين معاً.
    pub fn to(self, other: Span) -> Span {
        Span {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    /// موضع فارغ في نهاية المدى.
    pub fn end_point(self) -> Span {
        Span {
            start: self.end,
            ..self
        }
    }
}

/// سطر وعمود يبدآن من ١. العمود بالمحارف.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCol {
    pub line: usize,
    pub col: usize,
}

#[derive(Debug)]
pub struct SourceFile {
    pub name: String,
    pub src: String,
    line_starts: Vec<usize>,
}

const BOM: &str = "\u{FEFF}";

impl SourceFile {
    fn new(name: String, src: String) -> Self {
        // علامة BOM ليست محرفاً يراه المستخدم، فلا تُحسب في عمود السطر الأول.
        let first = if src.starts_with(BOM) { BOM.len() } else { 0 };
        let mut line_starts = vec![first];
        line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
        SourceFile {
            name,
            src,
            line_starts,
        }
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn line_col(&self, byte: usize) -> LineCol {
        let mut byte = byte.min(self.src.len());
        while !self.src.is_char_boundary(byte) {
            byte -= 1;
        }
        let idx = self
            .line_starts
            .partition_point(|&s| s <= byte)
            .saturating_sub(1);
        let start = self.line_starts[idx].min(byte);
        LineCol {
            line: idx + 1,
            col: self.src[start..byte].chars().count() + 1,
        }
    }

    /// بداية السطر بالبايت (السطر يبدأ من ١).
    pub fn line_start(&self, line: usize) -> usize {
        self.line_starts
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or(self.src.len())
    }

    /// نص السطر بلا علامة نهايته.
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_start(line);
        let end = self
            .line_starts
            .get(line)
            .copied()
            .unwrap_or(self.src.len());
        self.src[start..end].trim_end_matches(['\n', '\r'])
    }
}

#[derive(Default, Debug)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, src: impl Into<String>) -> FileId {
        self.files.push(SourceFile::new(name.into(), src.into()));
        FileId(self.files.len() as u32 - 1)
    }

    /// نص جديد للملف نفسه: المحرر يرسل كل تعديل، ومن أشار إلى الملف يبقى رقمه صحيحاً.
    pub fn replace(&mut self, id: FileId, src: impl Into<String>) {
        let file = &mut self.files[id.0 as usize];
        *file = SourceFile::new(std::mem::take(&mut file.name), src.into());
    }

    pub fn file(&self, id: FileId) -> &SourceFile {
        &self.files[id.0 as usize]
    }

    pub fn line_col(&self, file: FileId, byte: usize) -> LineCol {
        self.file(file).line_col(byte)
    }

    /// النص كما كتبه المستخدم حرفياً.
    pub fn text(&self, span: Span) -> &str {
        self.file(span.file)
            .src
            .get(span.start as usize..span.end as usize)
            .unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(src: &str, needle: &str) -> (usize, usize) {
        let mut m = SourceMap::new();
        let f = m.add("a.dad", src);
        let lc = m.line_col(f, src.find(needle).unwrap());
        (lc.line, lc.col)
    }

    #[test]
    fn columns_count_chars_not_bytes() {
        assert_eq!(at("متغير س = ٥", "س"), (1, 7));
        assert_eq!(at("متغير س = ٥", "٥"), (1, 11));
    }

    #[test]
    fn mixed_text_and_emoji() {
        assert_eq!(at("abc مرحبا 🎉 x\nثانٍ y", "x"), (1, 13));
        assert_eq!(at("abc مرحبا 🎉 x\nثانٍ y", "y"), (2, 6));
    }

    #[test]
    fn crlf_and_last_line() {
        let mut m = SourceMap::new();
        let f = m.add("a", "أ\r\nب");
        assert_eq!(m.file(f).line_text(1), "أ");
        assert_eq!(m.file(f).line_text(2), "ب");
        assert_eq!(m.line_col(f, 999), LineCol { line: 2, col: 2 });
    }

    #[test]
    fn bom_is_not_a_column() {
        assert_eq!(at("\u{FEFF}س = ١", "س"), (1, 1));
        assert_eq!(at("\u{FEFF}س = ١", "="), (1, 3));
    }

    #[test]
    fn empty_file_and_middle_of_char() {
        let mut m = SourceMap::new();
        let e = m.add("e", "");
        assert_eq!(m.line_col(e, 0), LineCol { line: 1, col: 1 });
        let f = m.add("f", "سص");
        assert_eq!(m.line_col(f, 3), LineCol { line: 1, col: 2 });
    }
}
