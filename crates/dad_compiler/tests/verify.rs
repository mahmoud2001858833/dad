//! كل ملف في المستودع يُترجم، ويقبله المدقق. وشيفرة أفسدناها يرفضها.

use dad_ast::BinOp;
use dad_bytecode::{arith, verify, CodeObject, Constant, Op};
use dad_compiler::Mode;
use dad_diagnostics::Diagnostic;
use dad_loader::{Loader, Shared};
use dad_runtime::Runtime;
use dad_span::Span;
use std::path::{Path, PathBuf};

/// كل وحدات البرنامج مترجمة، ثم مترجمة للمنقّح، أو None إن كان فيه خطأ يمنع تشغيله.
fn compile(name: &str, src: &str, path: Option<&Path>) -> Option<Vec<CodeObject>> {
    let mut i = Runtime::new(
        Box::new(std::io::sink()),
        Box::new(|_| Ok(0)),
        Default::default(),
        vec![],
        &dad_interp::TreeEngine,
    );
    let mut loader = Loader::new(i.builtin_ids(), i.install(dad_std::MODULES));
    let file = i.sm.add(name, src);
    let mut shared = Shared {
        sm: &mut i.sm,
        names: &mut i.names,
    };
    let loaded = loader.load(&mut shared, file, path);
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return None;
    }
    let at = Span::new(file, 0, 0);
    let mut all = vec![];
    for mode in [Mode::Normal, Mode::Debug] {
        let modules = loader.modules.iter().filter(|m| !m.native);
        all.extend(
            modules.map(|m| dad_compiler::compile(&m.program, &m.name, at, &i.names, 10_000, mode)),
        );
    }
    Some(all)
}

fn main_of(src: &str) -> CodeObject {
    let all = compile("اختبار", src, None).expect("برنامج الاختبار فيه خطأ");
    all.into_iter().next().expect("لا توجد وحدة")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("مجلد غير موجود") {
        let p = e.expect("تعذرت القراءة").path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "dad") {
            out.push(p);
        }
    }
}

/// المحلل والمترجم تكراريان، ومكدس خيط الاختبار صغير.
fn deep(f: impl FnOnce() + Send + 'static) {
    let worker = std::thread::Builder::new()
        .stack_size(dad_runtime::STACK_SIZE)
        .spawn(f);
    worker.expect("تعذر إنشاء خيط").join().expect("فشل الاختبار");
}

#[test]
fn every_file_compiles_and_verifies() {
    deep(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut all = vec![];
        for dir in ["tests", "examples", "benches", "std"] {
            files(&root.join(dir), &mut all);
        }
        let mut compiled = 0;
        for path in all {
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue; // ملفات تختبر الترميز الخاطئ
            };
            let Some(modules) = compile("ملف", &src, Some(&path)) else {
                continue;
            };
            compiled += 1;
            for code in modules {
                if let Err(why) = verify(&code) {
                    panic!("{}: {why}", path.display());
                }
            }
        }
        assert!(compiled > 250, "ترجمنا {compiled} ملفاً فقط");
    });
}

#[test]
fn constants_fold_like_the_runtime() {
    let code = main_of("اطبع(٦٠ * ٦٠ * ٢٤، -٧ // ٢، ١ / ٤، ٢٫٥ * ٢٫٠)");
    let has = |c: Constant| code.constants.contains(&c);
    assert!(has(Constant::Int(86_400)) && has(Constant::Int(-4)));
    assert!(has(Constant::Float(0.25)) && has(Constant::Float(5.0)));
    assert_eq!(code.constants.len(), 4, "بقيت ثوابت لا يستعملها أحد");
    // القسمة على صفر والفيضان يُتركان لوقت التشغيل.
    assert_eq!(arith::ints(BinOp::Div, 1, 0), None);
    let code = main_of("اطبع(١ / ٠، ٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧ + ١)");
    let ops: Vec<Op> = code.instructions().unwrap().iter().map(|i| i.op).collect();
    assert!(ops.contains(&Op::Div) && ops.contains(&Op::Add));
}

/// أكثر من ٦٥٥٣٥ ثابتاً، وقفزة أطول من ٦٥٥٣٥ بايتاً.
#[test]
fn wide_operands_use_extended() {
    deep(|| {
        let mut src = String::from("متغير س = صح\nإذا س\n");
        for n in 0..70_000 {
            src.push_str(&format!("    اطبع({n})\n"));
        }
        src.push_str("انتهى\n");
        let code = main_of(&src);
        verify(&code).expect("شيفرة واسعة مرفوضة");
        let all = code.instructions().unwrap();
        let widest = all.iter().filter(|i| i.op == Op::LoadConst).map(|i| i.arg);
        assert_eq!(widest.max(), Some(69_999));
        let jump = all.iter().find(|i| i.op == Op::JumpIfFalse).unwrap();
        assert!(jump.arg > u32::from(u16::MAX));
        assert!(all.iter().any(|i| Some(i.at) == jump.target()));
    });
}

#[test]
fn verifier_rejects_broken_code() {
    let good = main_of("لكل س في مدى(٣)\n    إذا س > ١\n        اطبع(س)\n    انتهى\nانتهى\n");
    assert!(verify(&good).is_ok());
    let at = |op: Op| {
        let all = good.instructions().unwrap();
        all.iter().find(|i| i.op == op).unwrap().at as usize
    };
    let broken = |change: &dyn Fn(&mut CodeObject)| {
        let mut c = good.clone();
        change(&mut c);
        verify(&c).expect_err("قبل المدقق شيفرة تالفة")
    };
    broken(&|c| c.code[0] = 255);
    broken(&|c| c.max_stack = 1);
    // قفزة إلى منتصف تعليمة.
    broken(&|c| c.code[at(Op::JumpIfFalse) + 1] += 1);
    // تعليمة تسحب ما ليس موجوداً.
    broken(&|c| c.code[at(Op::EndIter)] = Op::RotThree as u8);
    // عمقان مختلفان عند المكان نفسه.
    broken(&|c| c.code[at(Op::Pop)] = Op::Dup as u8);
    broken(&|c| c.constants.clear());
    broken(&|c| c.num_locals = 0);
    broken(&|c| {
        c.code.pop();
    });
}
