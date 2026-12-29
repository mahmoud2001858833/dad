//! استدعاء الدوال: النطاق الجديد، والقيم الافتراضية، وحدود التكرار.

use crate::exec::ControlFlow;
use crate::Tree;
use dad_runtime::{Args, Body, Eval, Func, FuncKind, Function, Gc, Scope, TreeFrame, Value};

impl Tree<'_> {
    pub fn call_function(&mut self, f: Gc<Func>, a: &Args) -> Eval<Value> {
        // المستدعي قد يكون وسط تعبير يحمل قيماً لا يعرفها الجامع.
        let _hold = self.heap.hold_unless_trusted();
        let f = f.object().get();
        let Body::Tree(decl, scope) = &f.body else {
            return Ok(Value::Null);
        };
        if decl.is_async || decl.generator {
            return Err(crate::beyond_core(a.span, "المولدات والدوال غير المتزامنة"));
        }
        self.step(a.span)?;
        if self.calls >= self.max_calls || self.stack_low() {
            return Err(self.too_deep(a.span));
        }
        let slots = decl.body.slots as usize;
        let scope = if slots == 0 {
            *scope
        } else {
            Some(Scope::new(slots, *scope))
        };
        let this = f
            .owner
            .and_then(|c| Some((*a.first()?, c)))
            .filter(|_| f.info.kind != FuncKind::Static);
        let frame = TreeFrame {
            scope,
            module: f.module,
            this,
            owner: f.owner,
            info: Some((f.info.clone(), f.name.clone())),
        };
        let outer = std::mem::replace(&mut self.tree, frame);
        let depth = std::mem::take(&mut self.depth);
        self.calls += 1;
        let result = match self.fill_params(&f, decl, a) {
            // الخطأ في عدد القيم يخص مكان الاستدعاء، لا الدالة.
            Err(r) => Err(r),
            Ok(()) => match self.exec_all(&decl.body.stmts) {
                Ok(ControlFlow::Return(v)) => Ok(v),
                Ok(_) => match &f.info.ret {
                    Some(t) if !t.allows_null() => {
                        let mut r = self.no_return(&f.name, t.span);
                        r.leave(format!("«{}»", f.name), a.span);
                        Err(r)
                    }
                    _ => Ok(Value::Null),
                },
                Err(mut r) => {
                    r.leave(format!("«{}»", f.name), a.span);
                    Err(r)
                }
            },
        };
        self.calls -= 1;
        self.depth = depth;
        self.tree = outer;
        result
    }

    /// يضع كل قيمة في معاملها. نطاق الدالة الجديد هو الحالي الآن.
    fn fill_params(&mut self, f: &Function, decl: &dad_ast::FuncDecl, a: &Args) -> Eval<()> {
        let given = self.bind(f, a)?;
        if f.info.typed {
            self.check_types(f, &given, a)?;
        }
        for (p, v) in decl.params.iter().zip(given) {
            let v = match (v, &p.default) {
                // تُحسب عند كل استدعاء، فلا تتشارك الاستدعاءات قائمة واحدة.
                (Value::Unset, Some(e)) => self.eval(e)?,
                (v, _) => v,
            };
            self.store(&p.name, v);
        }
        Ok(())
    }
}
