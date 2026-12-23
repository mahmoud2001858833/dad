//! `dad python-bridge`: ضاد في خدمة برنامج بايثون كتب `import dad`. الطرف الآخر python/dad.

use crate::session::{watch_interrupt, Session};
use crate::Options;
use dad_ast::ModuleId;
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_loader::{read_source, Loader, Shared};
use dad_runtime::{error, Eval, Raise, Runtime, State, Value};
use dad_span::{FileId, Span};
use dad_std::python::{frame, serve};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

const NAME: &str = "<بايثون>";
/// اسم داخلي فيه ناتج آخر `dad.eval`.
const RESULT: &str = "_ناتج_التعبير";

/// ما تطبعه ضاد يصل إلى sys.stdout في بايثون، فيظهر بترتيبه بين ما تطبعه هي.
struct Printed;

impl Write for Printed {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        frame(&mut io::stdout(), b'O', text)?;
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn bridge_command(opts: Options) -> ExitCode {
    let mut s = Session::with_output(opts, vec![], Box::new(Printed));
    // الإدخال أنبوب الرسائل، فلا تقرأ منه «اقرأ».
    s.interp.set_input(Box::new(|_| Ok(0)));
    let file = s.interp.sm.add(NAME, String::new());
    let main = s.load(file, None).id;
    s.interp.take_modules(&s.loader.modules);
    s.interp.modules[main.0 as usize].state = State::Done;
    watch_interrupt();
    let Session {
        mut interp,
        mut loader,
        ..
    } = s;
    let at = Span::new(file, 0, 0);
    serve(
        &mut interp,
        at,
        Box::new(move |rt, what, text, at| match what {
            "module" => import(rt, &mut loader, Path::new(text), at),
            _ => entry(rt, &mut loader, main, what, text),
        }),
    );
    ExitCode::SUCCESS
}

/// أول خطأ في الملف، ومعه عدد ما بقي.
fn refuse(diags: Vec<Diagnostic>) -> Eval<()> {
    let mut all = diags.into_iter().filter(Diagnostic::is_error);
    let Some(first) = all.next() else {
        return Ok(());
    };
    let more = all.count();
    let first = match more {
        0 => first,
        n => first.note(format!("وفي الشيفرة أخطاء أخرى: {}", dad_span::eastern(n))),
    };
    Err(Box::<Raise>::from(first).class("خطأ_استيراد"))
}

fn import(rt: &mut Runtime, loader: &mut Loader, path: &Path, at: Span) -> Eval<Value> {
    let id = match loader.id(path) {
        Some(id) => id,
        None => {
            let src = read_source(path).map_err(|d| {
                let d = error(ErrorCode::MODULE_NOT_FOUND, d.message.clone());
                Box::<Raise>::from(d.label(at, "طلبته بايثون"))
            })?;
            let file = rt.sm.add(path.display().to_string(), src);
            let loaded = load(rt, |cx| loader.load(cx, file, Some(path)));
            refuse(loaded.diags)?;
            rt.take_modules(&loader.modules);
            loaded.id
        }
    };
    rt.run_module(id)?;
    Ok(Value::Module(id))
}

fn load<T>(rt: &mut Runtime, work: impl FnOnce(&mut Shared) -> T) -> T {
    work(&mut Shared {
        sm: &mut rt.sm,
        names: &mut rt.names,
    })
}

fn entry(
    rt: &mut Runtime,
    loader: &mut Loader,
    main: ModuleId,
    what: &str,
    text: &str,
) -> Eval<Value> {
    let wants = what == "eval";
    let src = match wants {
        true => format!("متغير {RESULT} = ({text}\n)"),
        false => text.to_owned(),
    };
    let file: FileId = rt.sm.add(NAME, src);
    let loaded = load(rt, |cx| loader.load_more(cx, file, main));
    refuse(loaded.diags)?;
    rt.take_modules(&loader.modules);
    let engine = rt.engine();
    engine.run(rt, main, false)?;
    let made = wants.then(|| rt.top_level(main, &dad_lexer::normalize_ident(RESULT)));
    Ok(made.flatten().unwrap_or(Value::Null))
}
