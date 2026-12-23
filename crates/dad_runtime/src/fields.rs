//! خصائص الكائنات والأصناف.

use crate::value::{Quick, Value};
use dad_span::Symbol;
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// أكثر من هذا نبني له فهرساً. تحته المرور على كل الأسماء أسرع من حساب التجزئة.
const FEW: usize = 8;

type Index = HashMap<Symbol, usize, BuildHasherDefault<Quick>>;

/// أسماء وقيمها بترتيب إضافتها.
#[derive(Default)]
pub struct Attrs {
    entries: Vec<(Symbol, Value)>,
    index: Option<Box<Index>>,
}

impl Attrs {
    #[inline]
    fn find(&self, name: Symbol) -> Option<usize> {
        match &self.index {
            None => self.entries.iter().position(|(n, _)| *n == name),
            Some(index) => index.get(&name).copied(),
        }
    }

    #[inline]
    pub fn get(&self, name: Symbol) -> Option<&Value> {
        self.find(name).map(|i| &self.entries[i].1)
    }

    /// مثل [`Attrs::get`]، ومعها أين وجدناه آخر مرة: كائنات الصنف الواحد حقولها بترتيب واحد غالباً.
    #[inline]
    pub fn get_near(&self, name: Symbol, hint: &Cell<u32>) -> Option<&Value> {
        match self.entries.get(hint.get() as usize) {
            Some((n, v)) if *n == name => Some(v),
            _ => {
                let i = self.find(name)?;
                hint.set(i as u32);
                Some(&self.entries[i].1)
            }
        }
    }

    /// يغيّر قيمة موجودة. `false` إن لم يوجد الاسم.
    #[inline]
    pub fn set_near(&mut self, name: Symbol, v: Value, hint: &Cell<u32>) -> bool {
        let i = match self.entries.get(hint.get() as usize) {
            Some((n, _)) if *n == name => hint.get() as usize,
            _ => match self.find(name) {
                Some(i) => i,
                None => return false,
            },
        };
        hint.set(i as u32);
        self.entries[i].1 = v;
        true
    }

    /// يرجع القيمة القديمة إن وُجدت.
    pub fn insert(&mut self, name: Symbol, v: Value) -> Option<Value> {
        if let Some(i) = self.find(name) {
            return Some(std::mem::replace(&mut self.entries[i].1, v));
        }
        self.entries.push((name, v));
        let last = self.entries.len() - 1;
        match &mut self.index {
            Some(index) => {
                index.insert(name, last);
            }
            None if self.entries.len() > FEW => self.build(),
            None => {}
        }
        None
    }

    pub fn remove(&mut self, name: Symbol) -> Option<Value> {
        let (_, v) = self.entries.remove(self.find(name)?);
        self.index = None;
        if self.entries.len() > FEW {
            self.build();
        }
        Some(v)
    }

    fn build(&mut self) {
        let all = self.entries.iter().enumerate();
        self.index = Some(Box::new(all.map(|(i, (n, _))| (*n, i)).collect()));
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.entries.iter().map(|(_, v)| v)
    }

    /// حجمها في الذاكرة تقريباً.
    pub fn weight(&self) -> usize {
        let index = self.index.as_ref().map_or(0, |i| i.capacity() * 24);
        self.entries.capacity() * size_of::<(Symbol, Value)>() + index
    }

    pub fn keys(&self) -> impl Iterator<Item = Symbol> + '_ {
        self.entries.iter().map(|(n, _)| *n)
    }
}

impl FromIterator<(Symbol, Value)> for Attrs {
    fn from_iter<I: IntoIterator<Item = (Symbol, Value)>>(all: I) -> Self {
        let mut made = Attrs::default();
        for (name, v) in all {
            made.insert(name, v);
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_answers_with_and_without_the_index() {
        let mut names = dad_span::Interner::default();
        let all: Vec<Symbol> = (0..30).map(|i| names.intern(&format!("س{i}"))).collect();
        let mut a = Attrs::default();
        for (i, s) in all.iter().enumerate() {
            assert!(a.insert(*s, Value::Int(i as i64)).is_none());
        }
        assert!(matches!(a.insert(all[3], Value::Null), Some(Value::Int(3))));
        // الحذف يحافظ على ترتيب الباقي، ويعيد الجدول إلى قائمة قصيرة.
        for s in &all[5..28] {
            assert!(a.remove(*s).is_some() && a.get(*s).is_none());
        }
        assert!(a.remove(all[9]).is_none());
        let left: Vec<Symbol> = a.keys().collect();
        assert_eq!(left, [&all[..5], &all[28..]].concat());
        assert!(matches!(a.get(all[29]), Some(Value::Int(29))));
    }
}
