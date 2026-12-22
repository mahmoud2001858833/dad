//! النص الداخلي. كل ما يعرف أن النص مخزن بـ UTF-8 موجود هنا، فيمكن تغيير التخزين لاحقاً.

use std::cell::{Cell, OnceCell};

/// نص ثابت. الطول والفهرسة بنقاط Unicode لا بالبايتات.
pub struct DadStr {
    text: Box<str>,
    /// مكان بداية كل محرف، يُحسب عند أول فهرسة. غائب إن كان كل محرف بايتاً واحداً.
    starts: OnceCell<Option<Box<[u32]>>>,
    /// التجزئة بعد أول حساب لها، فالنص نفسه مفتاح مرات كثيرة. ٠ إن لم تُحسب.
    hash: Cell<u64>,
}

impl DadStr {
    pub fn new(s: impl Into<Box<str>>) -> Self {
        DadStr {
            text: s.into(),
            starts: OnceCell::new(),
            hash: Cell::new(0),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// حجم النص في الذاكرة.
    pub fn weight(&self) -> usize {
        let starts = self.starts.get().and_then(Option::as_ref);
        self.text.len() + starts.map_or(0, |s| s.len() * 4)
    }

    pub fn hash(&self, make: impl FnOnce(&str) -> u64) -> u64 {
        if self.hash.get() == 0 {
            self.hash.set(make(&self.text));
        }
        self.hash.get()
    }

    fn starts(&self) -> Option<&[u32]> {
        self.starts
            .get_or_init(|| {
                if self.text.is_ascii() {
                    return None;
                }
                let all: Box<[u32]> = self.text.char_indices().map(|(i, _)| i as u32).collect();
                crate::heap::heap().charge(all.len() * 4);
                Some(all)
            })
            .as_deref()
    }

    /// عدد المحارف.
    pub fn len(&self) -> usize {
        if let Some(known) = self.starts.get() {
            return known.as_ref().map_or(self.text.len(), |s| s.len());
        }
        self.text.chars().count()
    }

    /// المحارف من `from` إلى ما قبل `to`. الحدود ضمن الطول.
    pub fn slice(&self, from: usize, to: usize) -> &str {
        let at = |i: usize| match self.starts() {
            None => i,
            Some(s) => s.get(i).map_or(self.text.len(), |b| *b as usize),
        };
        self.text.get(at(from)..at(to)).unwrap_or("")
    }

    /// المحرف الذي يبدأ عند البايت `at`، للمرور على النص.
    pub fn char_at_byte(&self, at: usize) -> Option<char> {
        self.text.get(at..)?.chars().next()
    }
}

/// النص كما يُكتب في الشيفرة، بين علامتي تنصيص.
pub fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:04X}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_slices_by_character() {
        let s = DadStr::new("مُحَمَّد");
        assert_eq!(s.len(), 8);
        assert_eq!(s.slice(0, 1), "م");
        assert_eq!(s.slice(7, 8), "د");
        assert_eq!(s.len(), 8);
        let a = DadStr::new("abc");
        assert_eq!((a.len(), a.slice(1, 3)), (3, "bc"));
    }
}
