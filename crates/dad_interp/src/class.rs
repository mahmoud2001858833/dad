//! تعريف الأصناف.

use crate::Tree;
use dad_ast::{ClassDecl, Expr, StmtKind};
use dad_runtime::{Args, Eval, Value};
use dad_span::Span;

impl Tree<'_> {
    pub fn class_decl(&mut self, c: &ClassDecl) -> Eval<Value> {
        let above = self.decorators(&c.decorators)?;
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
                    Some(n) => {
                        let above = self.decorators(&f.decorators)?;
                        let made = self.function(f, Some(class));
                        (n.sym, self.decorate(above, made)?)
                    }
                    None => continue,
                },
                _ => continue,
            };
            class.put(sym, v);
        }
        self.decorate(above, Value::Class(class))
    }

    /// قيم المزخرفات ومكان كل منها، من الأعلى إلى الأسفل.
    pub fn decorators(&mut self, all: &[Expr]) -> Eval<Vec<(Value, Span)>> {
        all.iter().map(|d| Ok((self.eval(d)?, d.span))).collect()
    }

    /// الأقرب إلى الدالة يعمل أولاً.
    pub fn decorate(&mut self, above: Vec<(Value, Span)>, mut made: Value) -> Eval<Value> {
        let _hold = self.heap.hold();
        for (d, at) in above.into_iter().rev() {
            made = self.call_with(&d, None, Args::inner(at, &[made]))?;
        }
        Ok(made)
    }
}
