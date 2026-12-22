use std::collections::HashMap;

/// رقم صغير يمثل اسماً مطبَّعاً. مقارنة اسمين تصبح مقارنة رقمين.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Symbol(pub u32);

#[derive(Default, Debug)]
pub struct Interner {
    ids: HashMap<String, Symbol>,
    names: Vec<String>,
    /// أول شكل كُتب به الاسم، مثل «أضف» لا «اضف». للعرض فقط.
    shown: Vec<String>,
}

impl Interner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, name: &str) -> Symbol {
        self.intern_as(name, name)
    }

    /// يسجل الاسم المطبَّع `name`، ومعه الشكل الذي يُعرض به إن كان جديداً.
    pub fn intern_as(&mut self, name: &str, shown: &str) -> Symbol {
        if let Some(&s) = self.ids.get(name) {
            return s;
        }
        let s = Symbol(self.names.len() as u32);
        self.names.push(name.to_owned());
        self.shown.push(shown.to_owned());
        self.ids.insert(name.to_owned(), s);
        s
    }

    pub fn find(&self, name: &str) -> Option<Symbol> {
        self.ids.get(name).copied()
    }

    /// الاسم كما كُتب أول مرة، بلا تشكيل ولا تطويل.
    pub fn shown(&self, s: Symbol) -> &str {
        self.shown.get(s.0 as usize).map_or("", String::as_str)
    }

    pub fn resolve(&self, s: Symbol) -> &str {
        self.names.get(s.0 as usize).map_or("", String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_name_same_symbol() {
        let mut i = Interner::new();
        let a = i.intern("المجموع");
        let b = i.intern("العدد");
        assert_eq!(a, i.intern("المجموع"));
        assert_ne!(a, b);
        assert_eq!(i.resolve(b), "العدد");
    }
}
