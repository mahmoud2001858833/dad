//! الأوامر التي تعمل على ملفات أو مجلدات كاملة: check وfmt وlint.

use crate::session::Session;
use crate::{print_out, Digits, Format, Options, Paths, COMMAND_LINE};
use dad_ast::ModuleId;
use dad_diagnostics::{count_errors, count_warnings, Diagnostic};
use dad_lexer::{normalize_ident, DigitSystem};
use dad_lint::File;
use dad_loader::Module;
use dad_span::{eastern, FileId};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// كل ملفات `.dad` في المسارات، مرتبة. المجلدات المخفية ومجلدات البناء تُترك.
pub fn find(paths: &[PathBuf], keep: impl Fn(&str) -> bool) -> io::Result<Vec<PathBuf>> {
    fn walk(dir: &Path, keep: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) -> io::Result<()> {
        let mut all: Vec<_> = std::fs::read_dir(dir)?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|e| e.path())
            .collect();
        all.sort();
        for p in all {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            // is_symlink: رابط إلى مجلد أعلى يجعل المرور بلا نهاية.
            if p.is_dir() && !p.is_symlink() {
                if !name.starts_with('.') && name != "target" && name != "node_modules" {
                    walk(&p, keep, out)?;
                }
            } else if p.extension().is_some_and(|x| x == "dad") && keep(&name) {
                out.push(p);
            }
        }
        Ok(())
    }
    let here = [PathBuf::from(".")];
    let mut out = vec![];
    for p in if paths.is_empty() { &here } else { paths } {
        if p.is_dir() {
            walk(p, &keep, &mut out)?;
        } else {
            out.push(p.clone());
        }
    }
    Ok(out)
}

/// ما طلبه المستخدم: شيفرة في سطر الأوامر، أو ملفات.
fn sources(s: &mut Session, input: Paths) -> Result<Vec<(FileId, Option<PathBuf>)>, ExitCode> {
    if let Some(code) = input.code {
        return Ok(vec![(s.interp.sm.add(COMMAND_LINE, code), None)]);
    }
    let files = found(&input.paths, |_| true)?;
    let mut out = vec![];
    for f in files {
        out.push((s.open_file(&f)?, Some(f)));
    }
    Ok(out)
}

/// ملفات المسارات، ورسالة إن لم يوجد شيء.
pub fn found(paths: &[PathBuf], keep: impl Fn(&str) -> bool) -> Result<Vec<PathBuf>, ExitCode> {
    match find(paths, keep) {
        Ok(files) if files.is_empty() => {
            eprintln!("لا توجد ملفات .dad مناسبة في هذا المجلد");
            Err(ExitCode::FAILURE)
        }
        Ok(files) => Ok(files),
        Err(e) => {
            eprintln!("تعذرت قراءة المجلد. السبب من نظام التشغيل: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

pub fn check_command(input: Paths, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let files = match sources(&mut s, input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let mut diags = vec![];
    for (file, path) in files {
        // ملف استورده ملف سابق ظهرت أخطاؤه معه.
        if path.as_ref().is_some_and(|p| s.loader.has(p)) {
            continue;
        }
        diags.extend(s.load(file, path.as_deref()).diags);
    }
    // الأنواع بعد تحميل الكل، وفيها ما استورده غيره فلم نمر عليه هنا. وملف فيه خطأ، أو يستورد
    // ملفاً مكسوراً، لا نحكم عليه: قد يكون خطأ النوع من ذلك الخطأ.
    let errors = diags.iter().filter(|d| d.is_error());
    let wrong: HashSet<FileId> = errors
        .flat_map(|d| &d.labels)
        .map(|l| l.span.file)
        .collect();
    let all = &s.loader.modules;
    let whole = |m: &Module| {
        let deps = &mut m.deps.iter();
        m.is_own()
            && !m.missing
            && !m.file.is_some_and(|f| wrong.contains(&f))
            && !deps.any(|(d, _)| all[d.0 as usize].broken)
    };
    let modules = all.iter().enumerate().filter(|(_, m)| whole(m));
    let ids: Vec<_> = modules.map(|(i, _)| ModuleId(i as u32)).collect();
    diags.extend(with_types(&s, |cx| {
        let all = ids.iter().flat_map(|id| dad_types::check(*id, cx));
        all.collect::<Vec<_>>()
    }));
    let code = s.finish(&diags);
    if opts.format == Format::Json {
        if diags.is_empty() {
            eprintln!("[]");
        }
        return code;
    }
    let errors = diags.iter().filter(|d| d.is_error()).count();
    let warnings = diags.len() - errors;
    let warned = if warnings > 0 {
        format!("، و{}", count_warnings(warnings))
    } else {
        String::new()
    };
    if errors == 0 {
        print_out(&format!("لا توجد أخطاء{warned}\n"));
    } else {
        let _ = writeln!(io::stderr(), "\nالمجموع: {}{warned}", count_errors(errors));
    }
    code
}

pub fn lint_command(input: Paths, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let files = match sources(&mut s, input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let (mut errors, mut advice) = (vec![], vec![]);
    for (file, path) in files {
        let loaded = s.load(file, path.as_deref());
        if loaded.diags.iter().any(Diagnostic::is_error) {
            errors.extend(loaded.diags.into_iter().filter(Diagnostic::is_error));
            continue;
        }
        let module = &s.loader.modules[loaded.id.0 as usize];
        let src = s.interp.sm.file(file).src.clone();
        let stem = path.as_deref().and_then(Path::file_stem);
        let stem = stem.unwrap_or_default().to_string_lossy();
        let file = File {
            src: &src,
            tokens: &loaded.tokens,
            program: &module.program,
            facts: &loaded.facts,
            exports: &module.exports,
            package: normalize_ident(&stem) == "__وحدة__",
        };
        advice.extend(dad_lint::lint(&file, &s.interp.sm, &s.interp.names));
    }
    if !errors.is_empty() {
        eprintln!("النصائح تحتاج شيفرة صحيحة. أصلح هذه الأخطاء أولاً:\n");
        return s.finish(&errors);
    }
    s.show(&advice);
    if opts.format == Format::Json {
        if advice.is_empty() {
            eprintln!("[]");
        }
    } else if advice.is_empty() {
        print_out("لا توجد نصائح\n");
    }
    if advice.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn with_types<T>(s: &Session, work: impl FnOnce(&dad_types::Context<'_>) -> T) -> T {
    let modules = s.loader.modules.iter().map(|m| dad_types::Module {
        name: m.name.clone(),
        program: (!m.native).then(|| m.program.clone()),
        broken: m.broken,
        standard: m.standard,
        exports: m.known_exports(),
    });
    let modules: Vec<_> = modules.collect();
    let methods = s.interp.builtin_methods();
    let methods: Vec<_> = methods
        .into_iter()
        .map(|(ty, names)| dad_types::Methods { ty, names })
        .collect();
    work(&dad_types::Context {
        sm: &s.interp.sm,
        names: &s.interp.names,
        modules: &modules,
        methods: &methods,
        errors: dad_runtime::HIERARCHY,
        returns: &Default::default(),
    })
}

pub fn types_command(input: Paths, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let files = match sources(&mut s, input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let (mut errors, mut ids) = (vec![], vec![]);
    for (file, path) in files {
        // ملف استورده ملف سابق محمّل من قبل.
        if let Some(id) = path.as_deref().and_then(|p| s.loader.id(p)) {
            ids.push(id);
            continue;
        }
        let loaded = s.load(file, path.as_deref());
        ids.push(loaded.id);
        errors.extend(loaded.diags.into_iter().filter(Diagnostic::is_error));
    }
    if !errors.is_empty() {
        eprintln!("فحص الأنواع يحتاج شيفرة صحيحة. أصلح هذه الأخطاء أولاً:\n");
        return s.finish(&errors);
    }
    let found = with_types(&s, |cx| {
        let all = ids.iter().flat_map(|id| dad_types::check(*id, cx));
        all.collect::<Vec<_>>()
    });
    let code = s.finish(&found);
    if opts.format == Format::Json {
        if found.is_empty() {
            eprintln!("[]");
        }
    } else if found.is_empty() {
        print_out("الأنواع سليمة\n");
    } else {
        let _ = writeln!(io::stderr(), "\nالمجموع: {}", count_errors(found.len()));
    }
    code
}

pub fn fmt_command(input: Paths, check: bool, digits: Digits, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let files = match sources(&mut s, input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let opts = dad_fmt::Options {
        digits: match digits {
            Digits::Eastern => DigitSystem::Eastern,
            Digits::Western => DigitSystem::Western,
        },
    };
    let builtins: HashMap<String, String> = s
        .interp
        .builtin_names()
        .into_iter()
        .map(|n| (normalize_ident(&n), n))
        .collect();
    let (mut changed, mut same, mut failed) = (0, 0, false);
    for (file, path) in files {
        let src = s.interp.sm.file(file).src.clone();
        let diags = syntax_errors(&mut s, file);
        if !diags.is_empty() {
            s.show(&diags);
            failed = true;
            continue;
        }
        let Ok(new) = dad_fmt::format(&src, opts, &builtins) else {
            failed = true;
            continue;
        };
        // ضمان أخير: لا نكتب ملفاً تغيّر معناه، حتى لو كان في المنسّق عطل.
        if dad_fmt::tree(&src) != dad_fmt::tree(&new) {
            let name = &s.interp.sm.file(file).name;
            eprintln!("عطل في المنسّق: كان سيغيّر معنى {name}، فتركته كما هو. نرجو إبلاغنا به.");
            failed = true;
            continue;
        }
        let Some(path) = path else {
            print_out(&new);
            continue;
        };
        if new == *src {
            same += 1;
            continue;
        }
        changed += 1;
        if check {
            print_out(&format!("يحتاج تنسيقاً: {}\n", path.display()));
        } else if let Err(e) = std::fs::write(&path, new) {
            eprintln!("تعذرت الكتابة إلى {}: {e}", path.display());
            failed = true;
        } else {
            print_out(&format!("نُسّق: {}\n", path.display()));
        }
    }
    if changed == 0 && same > 0 && !failed {
        print_out(&format!("كل الملفات منسّقة ({})\n", eastern(same)));
    }
    if failed || check && changed > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn syntax_errors(s: &mut Session, file: FileId) -> Vec<Diagnostic> {
    let src = s.interp.sm.file(file).src.clone();
    let (tokens, mut diags) = dad_lexer::tokenize(&src, file, &mut s.interp.names);
    let (_, more) = dad_parser::parse(tokens, &src, &mut s.interp.names);
    diags.extend(more);
    diags.retain(Diagnostic::is_error);
    diags
}
