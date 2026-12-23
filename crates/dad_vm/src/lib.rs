//! الآلة الافتراضية: تنفذ تعليمات dad_bytecode على مكدس واحد مشترك لكل الدوال.
//!
//! استدعاء دالة ضاد من دالة ضاد يضيف إطاراً إلى قائمتنا، لا إلى مكدس الخيط، فالتكرار العميق
//! محدود بعدد نختاره. وما يحتاج تشغيل دالة من داخل Rust (المفتاح = ... مثلاً، أو عامل معرّف
//! في صنف) يمر عبر [`Engine::call`]، وهي تبدأ حلقة تنفيذ جديدة فوق المكدس نفسه.
//!
//! المفسّر الشجري هو المرجع: ما اختلف عنه هنا فهو خطأ هنا.

mod call;
mod generator;
mod prepare;
mod run;
mod unwind;

use dad_ast::ModuleId;
use dad_compiler::Mode;
use dad_runtime::{
    Args, Engine, Eval, Frame, FrameKind, Func, Gc, GenObj, Resume, Runtime, Step, Value, MAX_DEPTH,
};
use dad_span::Span;
use std::ops::{Deref, DerefMut};

const MAX_CALLS: usize = 100_000;

pub struct VmEngine;

impl Engine for VmEngine {
    fn max_calls(&self) -> usize {
        MAX_CALLS
    }

    fn call(&self, rt: &mut Runtime, f: Gc<Func>, a: Args<'_>) -> Eval<Value> {
        // ما تحمله دالة Rust التي استدعتنا لا نعرفه، فنحميه.
        let _hold = rt.heap.hold_unless_trusted();
        let mut vm = Vm(rt);
        let ret = vm.vm.stack.len();
        vm.begin(f, &a, ret, FrameKind::Entry)?;
        let depth = std::mem::take(&mut vm.depth);
        let result = vm.execute(a.span);
        vm.depth = depth;
        result
    }

    fn resume(&self, rt: &mut Runtime, g: Gc<GenObj>, how: Resume, span: Span) -> Eval<Step> {
        let _hold = rt.heap.hold_unless_trusted();
        let mut vm = Vm(rt);
        let depth = std::mem::take(&mut vm.depth);
        let result = vm.resume_from_rust(g, how, span);
        vm.depth = depth;
        result
    }

    fn run(&self, rt: &mut Runtime, id: ModuleId, interactive: bool) -> Eval<()> {
        let m = &rt.modules[id.0 as usize];
        let first = m.program.stmts.first().map(|s| s.span);
        let at = first.unwrap_or(Span::new(dad_span::FileId(0), 0, 0));
        let mode = match interactive {
            true => Mode::Interactive,
            false if rt.debugging(at.file) => Mode::Debug,
            false => Mode::Normal,
        };
        let code = dad_compiler::compile(&m.program, &m.name, at, &rt.names, MAX_DEPTH, mode);
        let code = prepare::prepare(code);
        let _hold = (!rt.vm.frames.is_empty()).then(|| rt.heap.hold());
        let mut vm = Vm(rt);
        let base = vm.vm.stack.len();
        vm.vm.stack.resize(base + code.num_locals, Value::Unset);
        vm.vm.frames.push(Frame {
            code,
            func: None,
            module: id,
            ip: 0,
            base,
            ret: base,
            kind: FrameKind::Entry,
        });
        let depth = std::mem::take(&mut vm.depth);
        let result = vm.execute(at);
        vm.depth = depth;
        result.map(|_| ())
    }
}

/// وقت التشغيل، ومعه حلقة التنفيذ.
struct Vm<'a>(&'a mut Runtime);

impl Deref for Vm<'_> {
    type Target = Runtime;
    fn deref(&self) -> &Runtime {
        self.0
    }
}

impl DerefMut for Vm<'_> {
    fn deref_mut(&mut self) -> &mut Runtime {
        self.0
    }
}
