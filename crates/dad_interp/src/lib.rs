//! المفسّر الشجري: يمشي على الشجرة وينفذها مباشرة.
//!
//! أبطأ من الآلة الافتراضية (dad_vm)، لكنه أبسط، فهو المرجع لصحة نتائجها: كل اختبار يعمل
//! بالطريقتين ويجب أن تتطابقا. الأسماء محلولة مسبقاً (انظر dad_resolver)، فكل اسم يعرف خانته.

mod call;
mod class;
mod eval;
mod exec;

use dad_ast::{ModuleId, Program, StmtKind};
use dad_diagnostics::ErrorCode;
use dad_loader::is_std;
use dad_runtime::{
    error, Args, Engine, Eval, Func, Gc, GenObj, Raise, Resume, Runtime, Step, TreeFrame, Value,
};
use dad_span::Span;
use std::ops::{Deref, DerefMut};

/// أقصى عدد من الاستدعاءات المتداخلة. كل استدعاء هنا يأخذ من مكدس الخيط.
const MAX_CALLS: usize = 10_000;

pub struct TreeEngine;

impl Engine for TreeEngine {
    fn max_calls(&self) -> usize {
        MAX_CALLS
    }

    fn call(&self, rt: &mut Runtime, f: Gc<Func>, a: Args<'_>) -> Eval<Value> {
        Tree(rt).call_function(f, &a)
    }

    fn resume(&self, _: &mut Runtime, _: Gc<GenObj>, _: Resume, span: Span) -> Eval<Step> {
        Err(beyond_core(span, "المولدات"))
    }

    fn run(&self, rt: &mut Runtime, id: ModuleId, interactive: bool) -> Eval<()> {
        if let Some((at, what)) = rt.modules[id.0 as usize].program.beyond_core {
            // وحدات المكتبة تُستورد، ولا نرفض منها إلا ما يحتاج الآلة الافتراضية فعلاً.
            if !is_std(&rt.sm.file(at.file).name) {
                return Err(beyond_core(at, what));
            }
        }
        // المستورد قد يكون وسط تعبير في وحدة أخرى.
        let _hold = (rt.calls > 0 || !rt.is_main(id)).then(|| rt.heap.hold());
        Tree(rt).run(id, interactive)
    }
}

/// هذا المحرك مرجع «نواة اللغة» وحدها، والباقي في الآلة الافتراضية.
fn beyond_core(at: Span, what: &str) -> Box<Raise> {
    error(
        ErrorCode::BEYOND_CORE,
        format!("المفسّر الشجري لا يدعم {what}"),
    )
    .label(at, "خارج نواة اللغة")
    .help("شغّل البرنامج بالآلة الافتراضية: احذف --interp tree")
    .into()
}

/// وقت التشغيل، ومعه دوال المشي على الشجرة.
struct Tree<'a>(&'a mut Runtime);

impl Deref for Tree<'_> {
    type Target = Runtime;
    fn deref(&self) -> &Runtime {
        self.0
    }
}

impl DerefMut for Tree<'_> {
    fn deref_mut(&mut self) -> &mut Runtime {
        self.0
    }
}

impl Tree<'_> {
    fn run(&mut self, id: ModuleId, interactive: bool) -> Eval<()> {
        let program = self.modules[id.0 as usize].program.clone();
        let frame = TreeFrame {
            module: id,
            ..TreeFrame::default()
        };
        let outer = std::mem::replace(&mut self.tree, frame);
        let depth = std::mem::take(&mut self.depth);
        let result = self.program(&program, interactive);
        self.tree = outer;
        self.depth = depth;
        result
    }

    fn program(&mut self, program: &Program, interactive: bool) -> Eval<()> {
        // دوال المستوى الأعلى تُعرَّف أولاً، فيجوز استدعاؤها قبل مكان كتابتها.
        for s in &program.stmts {
            match &s.kind {
                StmtKind::FuncDecl(f) if f.decorators.is_empty() => {
                    self.exec(s)?;
                }
                _ => {}
            }
        }
        for s in &program.stmts {
            self.safepoint();
            match &s.kind {
                StmtKind::Expr(e) if interactive => {
                    let v = self.eval(e)?;
                    self.print_result(&v, e.span)?;
                }
                _ => {
                    self.exec(s)?;
                }
            }
        }
        Ok(())
    }

    fn deeper<T>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> Eval<T>) -> Eval<T> {
        self.enter(span)?;
        let r = f(self);
        self.depth -= 1;
        r
    }
}
