//! `dad doc`: صفحات HTML من توثيق المكتبة القياسية، أو من ملفات المستخدم.

use crate::session::Session;
use crate::{files, Options};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub fn doc_command(what: Option<String>, out: &Path, opts: Options) -> ExitCode {
    let modules = match what {
        None => dad_doc::library(),
        Some(name) => {
            let wanted = dad_lexer::normalize_ident(&name);
            let mut library = dad_doc::library();
            library.retain(|m| dad_lexer::normalize_ident(&m.name) == wanted);
            let path = PathBuf::from(&name);
            if !library.is_empty() && !path.exists() {
                library
            } else if path.exists() {
                match read(&path, opts) {
                    Ok(m) => m,
                    Err(code) => return code,
                }
            } else {
                eprintln!("لا توجد وحدة قياسية ولا ملف ولا مجلد باسم «{name}»");
                return ExitCode::from(2);
            }
        }
    };
    let written = std::fs::create_dir_all(out).and_then(|()| {
        let pages = dad_doc::site(&modules);
        for (name, text) in &pages {
            // وحدة داخل حزمة اسمها فيه نقطة لا شرطة مائلة، فالصفحات كلها في مجلد واحد.
            std::fs::write(out.join(name), text)?;
        }
        Ok(pages.len())
    });
    match written {
        Ok(n) => {
            let index = out.join("index.html");
            println!(
                "كُتبت {} صفحة. ابدأ من {}",
                dad_span::eastern(n),
                index.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!(
                "تعذرت الكتابة في {}. السبب من نظام التشغيل: {e}",
                out.display()
            );
            ExitCode::FAILURE
        }
    }
}

fn read(path: &Path, opts: Options) -> Result<Vec<dad_doc::Module>, ExitCode> {
    let is_test = |name: &str| dad_lexer::normalize_ident(name).starts_with("اختبار_");
    let mut s = Session::new(opts, vec![]);
    let mut all = vec![];
    for file in files::found(&[path.to_owned()], |name| !is_test(name))? {
        let id = s.open_file(&file)?;
        let src = s.interp.sm.file(id).src.clone();
        let inside = file
            .strip_prefix(path)
            .ok()
            .filter(|p| p.components().count() > 0);
        let name = inside.unwrap_or(Path::new(file.file_name().unwrap_or_default()));
        let parts: Vec<_> = (name.with_extension("").components())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .filter(|c| c != "__وحدة__")
            .collect();
        let name = match parts.is_empty() {
            true => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            false => parts.join("."),
        };
        match dad_doc::read(&name, &src, dad_std::MODULES) {
            Ok(m) => all.push(m),
            Err(_) => {
                let diags = s.load(id, Some(&file)).diags;
                s.show(&diags);
                return Err(ExitCode::FAILURE);
            }
        }
    }
    Ok(all)
}
