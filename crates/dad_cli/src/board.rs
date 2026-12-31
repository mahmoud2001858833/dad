//! الأمر `dad board`: برنامج ضاد إلى مجلد يفتحه Arduino IDE ويرفعه إلى لوحة ESP32.

use crate::session::Session;
use crate::{print_out, Input, Options};
use clap::Args;
use dad_diagnostics::Diagnostic;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Args)]
pub struct BoardInput {
    #[command(flatten)]
    input: Input,
    /// أين يوضع مجلد البرنامج المترجم. بلا هذا: المجلد الحالي
    #[arg(short, long, value_name = "مجلد", help_heading = "الخيارات")]
    out: Option<PathBuf>,
}

/// لا ملف هنا، أو ملف كتبه هذا الأمر: نعرفه من سطره الأول. فلا نمحو ما كتبه المستخدم.
fn is_ours(path: &Path) -> bool {
    match std::fs::read_to_string(path) {
        Ok(text) => text.starts_with("// برنامج مترجم من ضاد"),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

pub fn board_command(b: BoardInput, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let (file, path) = match s.open(b.input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let loaded = s.load(file, path.as_deref());
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return s.finish(&loaded.diags);
    }
    let cx = dad_board::Context {
        sm: &s.interp.sm,
        names: &s.interp.names,
        standard: &|id| {
            let m = s.loader.modules.get(id.0 as usize);
            m.is_some_and(|m| m.standard)
        },
    };
    let program = &s.loader.modules[loaded.id.0 as usize].program;
    let code = match dad_board::translate(program, &cx) {
        Ok(code) => code,
        Err(mut diags) => {
            diags.splice(0..0, loaded.diags);
            return s.finish(&diags);
        }
    };
    s.show(&loaded.diags);
    if path.is_none() && b.out.is_none() {
        print_out(&code);
        return ExitCode::SUCCESS;
    }
    let stem = path.as_deref().and_then(Path::file_stem);
    let stem = stem.map_or("program".into(), |s| s.to_string_lossy());
    // أردوينو يشترط أن يكون للمجلد اسم الملف نفسه.
    let name = format!("{}_esp32", dad_board::latin(&stem));
    let dir = b.out.unwrap_or_default().join(&name);
    let sketch = dir.join(format!("{name}.ino"));
    let files = [
        (sketch.clone(), code.as_str()),
        (dir.join("dad_board.h"), dad_board::RUNTIME),
    ];
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("تعذر إنشاء المجلد {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    for (path, text) in &files {
        if *path == sketch && !is_ours(path) {
            eprintln!(
                "في {} ملف لم يكتبه dad board، فلم أمحُه.\nانقله، أو اختر مجلداً آخر: dad board -o مجلد ...",
                path.display()
            );
            return ExitCode::FAILURE;
        }
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("تعذرت كتابة {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    println!(
        "تُرجم البرنامج إلى المجلد {}\nافتح {} في Arduino IDE، واختر اللوحة ESP32 Dev Module، ثم ارفعه.",
        dir.display(),
        sketch.display()
    );
    ExitCode::SUCCESS
}
