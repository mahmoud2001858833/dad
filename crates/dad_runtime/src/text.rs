//! النص الداخلي. كل ما يعرف أن النص مخزن بـ UTF-8 موجود هنا، فيمكن تغيير التخزين لاحقاً.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

/// أقصر من هذا يُنسخ عند الجمع: النسخ أسرع من مخزن مشترك.
const SHORT: usize = 256;

/// نص ثابت. الطول والفهرسة بنقاط Unicode لا بالبايتات.
pub struct DadStr {
    /// غائب في نص بُني بالجمع ولم يقرأه أحد بعد، ومحتواه في `grown`.
    text: OnceCell<Box<str>>,
    /// مكان بداية كل محرف، يُحسب عند أول فهرسة. غائب إن كان كل محرف بايتاً واحداً.
    starts: OnceCell<Option<Box<[u32]>>>,
    /// التجزئة بعد أول حساب لها، فالنص نفسه مفتاح مرات كثيرة. ٠ إن لم تُحسب.
    hash: Cell<u64>,
    grown: OnceCell<Box<Grown>>,
}

/// نص طويل ناتج من جمع: أول `bytes` من مخزن يُضاف إلى آخره فقط.
///
/// «النص += قطعة» في حلقة تضيف القطعة إلى المخزن ولا تنسخ ما قبلها. والنص القديم لا يتغير، لأنه
/// يرى ما كان في المخزن عند إنشائه وحده. وإن جُمع القديم مرة ثانية فآخر المخزن ليس آخره، فيُنسخ.
struct Grown {
    buffer: Rc<RefCell<String>>,
    bytes: usize,
    chars: usize,
    /// ما أضافه هذا النص إلى المخزن. مجموعها في كل من يشتركون فيه حجمه.
    added: usize,
}

impl DadStr {
    pub fn new(s: impl Into<Box<str>>) -> Self {
        DadStr {
            text: OnceCell::from(s.into()),
            starts: OnceCell::new(),
            hash: Cell::new(0),
            grown: OnceCell::new(),
        }
    }

    /// هذا النص وبعده `more`.
    pub fn joined(&self, more: &str) -> DadStr {
        let bytes = self.bytes() + more.len();
        if bytes < SHORT {
            return DadStr::new([self.as_str(), more].concat());
        }
        let chars = self.len() + more.chars().count();
        let tip = self
            .grown
            .get()
            .filter(|g| g.buffer.borrow().len() == g.bytes);
        let (buffer, added) = match tip {
            Some(g) => {
                g.buffer.borrow_mut().push_str(more);
                (g.buffer.clone(), more.len())
            }
            None => {
                let all = [self.as_str(), more].concat();
                (Rc::new(RefCell::new(all)), bytes)
            }
        };
        DadStr {
            text: OnceCell::new(),
            starts: OnceCell::new(),
            hash: Cell::new(0),
            grown: OnceCell::from(Box::new(Grown {
                buffer,
                bytes,
                chars,
                added,
            })),
        }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        match self.text.get() {
            Some(t) => t,
            None => self.read(),
        }
    }

    /// أول قراءة لنص في مخزن مشترك.
    #[cold]
    fn read(&self) -> &str {
        self.text.get_or_init(|| {
            let Some(g) = self.grown.get() else {
                return Box::default();
            };
            crate::heap::heap().charge(g.bytes);
            g.buffer.borrow().get(..g.bytes).unwrap_or("").into()
        })
    }

    fn bytes(&self) -> usize {
        match self.text.get() {
            Some(t) => t.len(),
            None => self.grown.get().map_or(0, |g| g.bytes),
        }
    }

    /// حجم النص في الذاكرة.
    pub fn weight(&self) -> usize {
        let starts = self.starts.get().and_then(Option::as_ref);
        let grown = self.grown.get().map_or(0, |g| g.added + size_of::<Grown>());
        self.text.get().map_or(0, |t| t.len()) + starts.map_or(0, |s| s.len() * 4) + grown
    }

    pub fn hash(&self, make: impl FnOnce(&str) -> u64) -> u64 {
        if self.hash.get() == 0 {
            self.hash.set(make(self.as_str()));
        }
        self.hash.get()
    }

    fn starts(&self) -> Option<&[u32]> {
        self.starts
            .get_or_init(|| {
                if self.as_str().is_ascii() {
                    return None;
                }
                let all: Box<[u32]> = self
                    .as_str()
                    .char_indices()
                    .map(|(i, _)| i as u32)
                    .collect();
                crate::heap::heap().charge(all.len() * 4);
                Some(all)
            })
            .as_deref()
    }

    /// عدد المحارف.
    pub fn len(&self) -> usize {
        if let Some(known) = self.starts.get() {
            return known.as_ref().map_or(self.bytes(), |s| s.len());
        }
        match self.grown.get() {
            Some(g) => g.chars,
            None => self.as_str().chars().count(),
        }
    }

    /// المحارف من `from` إلى ما قبل `to`. الحدود ضمن الطول.
    pub fn slice(&self, from: usize, to: usize) -> &str {
        let at = |i: usize| match self.starts() {
            None => i,
            Some(s) => s.get(i).map_or(self.bytes(), |b| *b as usize),
        };
        self.as_str().get(at(from)..at(to)).unwrap_or("")
    }

    /// المحرف الذي يبدأ عند البايت `at`، للمرور على النص.
    pub fn char_at_byte(&self, at: usize) -> Option<char> {
        self.as_str().get(at..)?.chars().next()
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
    #[test]
    fn joining_shares_one_buffer_and_never_changes_the_old_text() {
        let base = "ض".repeat(200);
        let first = DadStr::new(base.clone()).joined("أ");
        let second = first.joined("بب");
        // «first» لم يعد آخر المخزن، فالجمع الثاني عليه ينسخ.
        let other = first.joined("ج");
        assert_eq!((first.len(), second.len(), other.len()), (201, 203, 202));
        assert_eq!(first.as_str(), format!("{base}أ"));
        assert_eq!(second.as_str(), format!("{base}أبب"));
        assert_eq!(other.as_str(), format!("{base}أج"));
        assert_eq!(second.slice(200, 203), "أبب");
        let shared = |a: &DadStr, b: &DadStr| {
            let buffer = |s: &DadStr| s.grown.get().map(|g| g.buffer.clone());
            Rc::ptr_eq(&buffer(a).unwrap(), &buffer(b).unwrap())
        };
        assert!(shared(&first, &second) && !shared(&first, &other));
    }
}
