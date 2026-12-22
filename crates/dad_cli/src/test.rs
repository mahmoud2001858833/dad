//! `dad test`: يجد ملفات «اختبار_*.dad»، ويشغّل كل دالة «اختبار_*» فيها بمعزل عن غيرها.

use crate::session::{watch_interrupt, Session};
use crate::{files, print_out, Format, Paths};
use dad_ast::{ModuleId, StmtKind};
use dad_diagnostics::Diagnostic;
use dad_interp::Stop;
use dad_lexer::normalize_ident;
use dad_span::eastern;
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Instant;

const PREFIX: &str = "اختبار_";

/// ما يطبعه الاختبار، ولا نعرضه إلا إن فشل.
#[derive(Clone, Default)]
struct Captured(Rc<RefCell<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// جلسة جديدة فيها الملف محمّلاً، أو ما يجب عرضه إن لم يُحمَّل.
fn open(path: &Path, format: Format, out: &Captured) -> Result<(Session, ModuleId), ExitCode> {
    let mut s = Session::with_output(format, vec![], Box::new(out.clone()));
    let file = s.open_file(path)?;
    let loaded = s.load(file, Some(path));
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return Err(s.finish(&loaded.diags));
    }
    s.interp.take_modules(&s.loader.modules);
    Ok((s, loaded.id))
}

fn tests(s: &Session, id: ModuleId) -> Vec<String> {
    let program = &s.loader.modules[id.0 as usize].program;
    let names = program.stmts.iter().filter_map(|x| match &x.kind {
        StmtKind::FuncDecl(f) => f.name.map(|n| s.interp.names.shown(n.sym).to_owned()),
        _ => None,
    });
    names
        .filter(|n| normalize_ident(n).starts_with(PREFIX))
        .collect()
}

pub fn test_command(input: Paths, format: Format) -> ExitCode {
    let start = Instant::now();
    let files = match files::found(&input.paths, |name| {
        normalize_ident(name).starts_with(PREFIX)
    }) {
        Ok(f) => f,
        Err(code) => return code,
    };
    watch_interrupt();
    let (mut passed, mut failed) = (0, 0);
    for path in files {
        print_out(&format!("{}\n", path.display()));
        let names = match open(&path, format, &Captured::default()) {
            Ok((s, id)) => tests(&s, id),
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        if names.is_empty() {
            print_out("  لا توجد فيه دالة يبدأ اسمها بـ «اختبار_»\n");
        }
        for name in names {
            let out = Captured::default();
            // جلسة لكل دالة: ما تغيّره واحدة لا يصل إلى الأخرى.
            let Ok((mut s, id)) = open(&path, format, &out) else {
                failed += 1;
                continue;
            };
            let result = s.interp.run(id);
            match result.and_then(|()| s.interp.call_global(id, &name)) {
                Ok(()) => {
                    passed += 1;
                    print_out(&format!("  ✓ {name}\n"));
                }
                Err(Stop::Interrupted) => return s.stopped(Err(Stop::Interrupted)),
                Err(stop) => {
                    failed += 1;
                    print_out(&format!("  ✗ {name}\n"));
                    let printed = out.0.borrow();
                    if !printed.is_empty() {
                        print_out(&format!(
                            "ما طبعه الاختبار:\n{}\n",
                            String::from_utf8_lossy(&printed).trim_end()
                        ));
                    }
                    if let Stop::Exit(code) = stop {
                        eprintln!("استدعى الاختبار «اخرج» بالرمز {}", eastern(code as usize));
                    } else {
                        let _ = s.stopped(Err(stop));
                    }
                }
            }
        }
    }
    let seconds = format!("{:.2}", start.elapsed().as_secs_f64()).replace('.', "٫");
    print_out(&format!(
        "\nنجح {}، وفشل {} ({} ثانية)\n",
        eastern(passed),
        eastern(failed),
        dad_span::to_eastern(&seconds)
    ));
    if failed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
