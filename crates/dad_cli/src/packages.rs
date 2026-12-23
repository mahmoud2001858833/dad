//! أوامر الحزم. العمل كله في `dad_pkg`، وهنا الخيارات وما يُطبع.

use crate::session::show;
use crate::{print_out, Options};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_pkg::{Add, Change, Mode, Project, Report};
use dad_span::{eastern, SourceMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(clap::Args)]
pub struct AddInput {
    /// اسم الحزمة، وبعد @ شرط الإصدار، مثل: عروض@^1.2
    #[arg(value_name = "حزمة", help_heading = "المدخلات")]
    #[arg(required_unless_present_any = ["path", "git"])]
    name: Option<String>,
    /// من مجلد على هذا الجهاز
    #[arg(
        long,
        value_name = "مجلد",
        help_heading = "الخيارات",
        conflicts_with = "git"
    )]
    path: Option<PathBuf>,
    /// من مستودع git
    #[arg(long, value_name = "عنوان", help_heading = "الخيارات")]
    git: Option<String>,
    /// مع --git: آخر ما في هذا الفرع
    #[arg(long, value_name = "فرع", help_heading = "الخيارات", requires = "git")]
    #[arg(conflicts_with_all = ["tag", "commit"])]
    branch: Option<String>,
    /// مع --git: هذا الوسم
    #[arg(long, value_name = "وسم", help_heading = "الخيارات", requires = "git")]
    #[arg(conflicts_with = "commit")]
    tag: Option<String>,
    /// مع --git: هذا الإيداع
    #[arg(
        long,
        value_name = "إيداع",
        help_heading = "الخيارات",
        requires = "git"
    )]
    commit: Option<String>,
    /// للاختبار والتطوير فقط، ولا يحتاجها من يستعمل حزمتك
    #[arg(long, help_heading = "الخيارات")]
    dev: bool,
}

fn fail(d: Diagnostic, sm: &SourceMap, opts: Options) -> ExitCode {
    show(sm, &[d], opts.format);
    ExitCode::FAILURE
}

/// يفتح المشروع، ويعمل عليه، ويعرض الخطأ في مكانه من ضاد.toml.
fn with(
    opts: Options,
    work: impl FnOnce(&mut Project) -> Result<String, Box<Diagnostic>>,
) -> ExitCode {
    let mut project = match Project::open(Path::new("")) {
        Ok(p) => p,
        Err((d, sm)) => return fail(*d, &sm, opts),
    };
    match work(&mut project) {
        Ok(text) => {
            print_out(&text);
            ExitCode::SUCCESS
        }
        Err(d) => fail(*d, &project.sm, opts),
    }
}

fn told(r: &Report) -> String {
    let mut out = String::new();
    for c in &r.changes {
        out += &match c {
            Change::Added(n, v) => format!("  أضيفت   {n} {v}\n"),
            Change::Removed(n, v) => format!("  أزيلت   {n} {v}\n"),
            Change::Moved(n, a, b) => format!("  تغيّرت  {n} من {a} إلى {b}\n"),
            Change::Edited(n, v) => format!("  تغيّرت  {n} {v}، بمحتوى جديد\n"),
        };
    }
    out += &match r.packages {
        0 => "ليس في المشروع حزم.\n".into(),
        n => format!("حزم المشروع جاهزة: {}\n", eastern(n)),
    };
    if r.python > 0 {
        out += &format!("ومكتبات بايثون في بيئة خاصة به: {}\n", eastern(r.python));
    }
    out
}

pub fn new_command(name: &str, opts: Options) -> ExitCode {
    match dad_pkg::create(Path::new(""), name) {
        Ok(_) => {
            print_out(&format!(
                "أنشئ المشروع «{name}».\n\n  cd {name}\n  dad run\n  dad test\n"
            ));
            ExitCode::SUCCESS
        }
        Err(d) => fail(*d, &SourceMap::new(), opts),
    }
}

pub fn add_command(input: AddInput, opts: Options) -> ExitCode {
    with(opts, |p| {
        let what = Add {
            name: input.name,
            path: input.path,
            git: input.git,
            at: Add::reference(input.branch, input.tag, input.commit),
            dev: input.dev,
        };
        let (name, report) = dad_pkg::add(p, what)?;
        Ok(format!(
            "{}استعملها في ملفاتك: استورد {name}\n",
            told(&report)
        ))
    })
}

pub fn remove_command(names: &[String], opts: Options) -> ExitCode {
    with(opts, |p| dad_pkg::remove(p, names).map(|r| told(&r)))
}

pub fn install_command(locked: bool, opts: Options) -> ExitCode {
    let mode = Mode {
        locked,
        update: None,
    };
    with(opts, |p| dad_pkg::install(p, &mode).map(|r| told(&r)))
}

pub fn update_command(names: Vec<String>, opts: Options) -> ExitCode {
    let mode = Mode {
        locked: false,
        update: Some(names),
    };
    with(opts, |p| {
        let r = dad_pkg::install(p, &mode)?;
        Ok(match r.changes.is_empty() {
            true => "لا يوجد أحدث مما عندك ضمن الشروط التي في ضاد.toml.\n".into(),
            false => told(&r),
        })
    })
}

pub fn tree_command(opts: Options) -> ExitCode {
    with(opts, |p| dad_pkg::print_tree(p))
}

pub fn search_command(word: &str, opts: Options) -> ExitCode {
    match dad_pkg::search(word) {
        Ok(all) if all.is_empty() => {
            print_out(&format!("لا توجد حزمة فيها «{word}».\n"));
            ExitCode::SUCCESS
        }
        Ok(all) => {
            for (name, version, about) in all.iter().take(20) {
                print_out(&format!("{name} {version}\n    {about}\n"));
            }
            if all.len() > 20 {
                print_out(&format!("وغيرها: {}\n", eastern(all.len() - 20)));
            }
            ExitCode::SUCCESS
        }
        Err(d) => fail(*d, &SourceMap::new(), opts),
    }
}

pub fn publish_command(dry: bool, opts: Options) -> ExitCode {
    with(opts, |p| {
        let done = dad_pkg::publish(p, dry)?;
        let mut out = String::new();
        for (path, size) in &done.files {
            out += &format!("  {path} ({} بايت)\n", eastern(*size));
        }
        let size = eastern(done.size.div_ceil(1024));
        out += &format!("{}، والأرشيف {size} كيلوبايت\n", done.hash);
        out += &match dry {
            true => format!(
                "«{} {}» جاهزة للنشر. لم يُرسل شيء.\n",
                done.name, done.version
            ),
            false => format!("نُشرت «{} {}».\n", done.name, done.version),
        };
        Ok(out)
    })
}

/// `dad run` بلا ملف.
pub fn main_file(opts: Options) -> Result<PathBuf, ExitCode> {
    let refuse = |m: &str, help: &str| {
        let d = Diagnostic::error(ErrorCode::PROJECT_STATE, m).help(help);
        Err(fail(d, &SourceMap::new(), opts))
    };
    let Some(root) = dad_loader::project_root(Path::new("")) else {
        return refuse("أي ملف نشغّل؟ لا يوجد مشروع هنا", "مثال: dad run برنامج.dad");
    };
    match dad_loader::file_in(&root, "الرئيسي") {
        // من جذر المشروع يكفي اسم الملف، وهو ما يظهر في الرسائل.
        Some(p) => Ok(match p.strip_prefix(dad_loader::real(Path::new("."))) {
            Ok(short) => short.to_owned(),
            Err(_) => p,
        }),
        None => refuse(
            "لا يوجد في المشروع ملف «الرئيسي.dad»",
            "حدد الملف، مثل: dad run برنامج.dad",
        ),
    }
}
