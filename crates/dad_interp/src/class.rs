//! تعريف الأصناف.

use crate::Tree;
use dad_ast::{ClassDecl, StmtKind};
use dad_runtime::{Eval, Value};

impl Tree<'_> {
    pub fn class_decl(&mut self, c: &ClassDecl) -> Eval<Value> {
        let name = self.names.shown(c.name.sym).to_owned();
        let parent = match &c.parent {
            Some(p) => Some((self.eval(p)?, p.span)),
            None => None,
        };
        let class = self.new_class(name, parent, c.doc.clone())?;
        for s in &c.body.stmts {
            let (sym, v) = match &s.kind {
                StmtKind::VarDecl { name, value, .. } => (name.sym, self.eval(value)?),
                StmtKind::FuncDecl(f) => match &f.name {
                    Some(n) => (n.sym, self.function(f, Some(class))),
                    None => continue,
                },
                _ => continue,
            };
            class.put(sym, v);
        }
        Ok(Value::Class(class))
    }
}
