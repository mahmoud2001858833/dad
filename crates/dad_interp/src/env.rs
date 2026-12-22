use crate::builtins::BUILTINS;
use crate::Value;
use dad_lexer::normalize_ident;
use dad_span::{Interner, Span, Symbol};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Binding {
    pub value: Value,
    pub is_const: bool,
    /// مكان التعريف. None للدوال المدمجة.
    pub defined: Option<Span>,
}

/// سلسلة نطاقات. الأول للدوال المدمجة، والثاني للبرنامج، وكل كتلة تضيف نطاقاً.
pub struct Env {
    scopes: Vec<HashMap<Symbol, Binding>>,
}

impl Env {
    pub fn with_builtins(names: &mut Interner) -> Self {
        let builtins = BUILTINS
            .iter()
            .map(|f| {
                let b = Binding {
                    value: Value::Native(f),
                    is_const: true,
                    defined: None,
                };
                (names.intern(&normalize_ident(f.name)), b)
            })
            .collect();
        Env {
            scopes: vec![builtins, HashMap::new()],
        }
    }

    pub fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn pop(&mut self) {
        self.scopes.pop();
    }

    /// من النطاق الأعمق صعوداً.
    pub fn get(&self, name: Symbol) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|s| s.get(&name))
    }

    pub fn get_mut(&mut self, name: Symbol) -> Option<&mut Binding> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(&name))
    }

    /// التعريف الموجود في النطاق الحالي وحده.
    pub fn in_current(&self, name: Symbol) -> Option<&Binding> {
        self.scopes.last().and_then(|s| s.get(&name))
    }

    pub fn define(&mut self, name: Symbol, binding: Binding) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name, binding);
        }
    }

    /// كل الأسماء المرئية، الأقرب أولاً، بترتيب ثابت داخل النطاق الواحد.
    pub fn visible(&self) -> Vec<Symbol> {
        let mut all = vec![];
        for s in self.scopes.iter().rev() {
            let mut names: Vec<Symbol> = s.keys().copied().collect();
            names.sort();
            all.extend(names);
        }
        all
    }
}
