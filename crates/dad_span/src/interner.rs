use std::collections::HashMap;

/// رقم صغير يمثل اسماً مطبَّعاً. مقارنة اسمين تصبح مقارنة رقمين.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Symbol(pub u32);

#[derive(Default, Debug)]
pub struct Interner {
    ids: HashMap<String, Symbol>,
    names: Vec<String>,
}

impl Interner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern(&mut self, name: &str) -> Symbol {
        if let Some(&s) = self.ids.get(name) {
            return s;
        }
        let s = Symbol(self.names.len() as u32);
        self.names.push(name.to_owned());
        self.ids.insert(name.to_owned(), s);
        s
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
