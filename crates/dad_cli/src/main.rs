//! الأمر `dad`: تشغيل البرامج وفحصها، وأوامر تشخيصية للمطورين.

mod bridge;
mod doc;
mod files;
mod grade;
mod repl;
mod session;
mod test;
mod tokens;

use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand, ValueEnum};
use dad_diagnostics::{explain, find_code, Diagnostic};
use dad_lexer::tokenize;
use dad_runtime::STACK_SIZE;
use session::{watch_interrupt, Session};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const COMMAND_LINE: &str = "<سطر الأوامر>";

const HELP: &str = "\
{about}

الاستخدام: dad                  الطرفية التفاعلية
           dad برنامج.dad       تشغيل برنامج
           dad <أمر> [خيارات]

الأوامر:
{subcommands}

الخيارات:
{options}
";
const SUB_HELP: &str = "{about}\n\nالاستخدام: {usage}\n\n{all-args}\n";

#[derive(Parser)]
#[command(name = "dad", version, about = "ضاد: لغة برمجة عربية", help_template = HELP)]
#[command(
    disable_help_subcommand = true,
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// شكل عرض الأخطاء: full أو simple أو json
    #[arg(
        long,
        global = true,
        value_name = "شكل",
        env = "DAD_ERROR_FORMAT",
        hide_env = true
    )]
    #[arg(hide_possible_values = true, help_heading = "الخيارات")]
    error_format: Option<Format>,

    /// ما ينفذ البرنامج: vm الآلة الافتراضية، أو tree المفسّر الشجري الأبطأ
    #[arg(long, global = true, value_name = "محرك", default_value = "vm")]
    #[arg(hide_default_value = true, hide_possible_values = true)]
    #[arg(help_heading = "الخيارات")]
    interp: EngineKind,

    /// أقصى عدد من استدعاءات الدوال المتداخلة
    #[arg(long, global = true, value_name = "عدد", help_heading = "الخيارات")]
    max_depth: Option<usize>,

    /// عرض هذه المساعدة
    #[arg(short, long, global = true, action = clap::ArgAction::Help, help_heading = "الخيارات")]
    help: Option<bool>,

    /// عرض رقم الإصدار
    #[arg(short = 'V', long, action = clap::ArgAction::Version, help_heading = "الخيارات")]
    version: Option<bool>,
}

#[derive(Subcommand)]
enum Command {
    /// تشغيل برنامج
    #[command(help_template = SUB_HELP, override_usage = "dad run [خيارات] <ملف>")]
    Run(RunInput),
    /// فحص ملف أو مجلد وعرض أخطائه دون تشغيله
    #[command(help_template = SUB_HELP, override_usage = "dad check [خيارات] [ملف أو مجلد]")]
    Check(Paths),
    /// إعادة كتابة الشيفرة بالشكل القياسي
    #[command(help_template = SUB_HELP, override_usage = "dad fmt [خيارات] [ملف أو مجلد]")]
    Fmt {
        #[command(flatten)]
        paths: Paths,
        /// لا تغيّر شيئاً، وافشل إن وُجد ملف غير منسّق
        #[arg(long, help_heading = "الخيارات")]
        check: bool,
        /// نظام أرقام الشيفرة: eastern أو western
        #[arg(
            long,
            value_name = "نظام",
            default_value = "eastern",
            hide_default_value = true,
            hide_possible_values = true,
            help_heading = "الخيارات"
        )]
        digits: Digits,
    },
    /// نصائح لتحسين شيفرة صحيحة
    #[command(help_template = SUB_HELP, override_usage = "dad lint [خيارات] [ملف أو مجلد]")]
    Lint(Paths),
    /// فحص الأنواع: القيم التي لا تناسب النوع المكتوب لها أو العملية عليها
    #[command(help_template = SUB_HELP, override_usage = "dad typecheck [خيارات] [ملف أو مجلد]")]
    Typecheck(Paths),
    /// تشغيل دوال «اختبار_*» في ملفات «اختبار_*.dad»
    #[command(help_template = SUB_HELP, override_usage = "dad test [خيارات] [ملف أو مجلد]")]
    Test(Paths),
    /// تصحيح حل طالب باختبارات المعلم في وضع معزول، وإعطاؤه درجة
    #[command(help_template = SUB_HELP, override_usage = "dad grade [خيارات] <حل> <اختبارات>")]
    Grade(grade::GradeInput),
    /// اختبار واحد في عملية معزولة، يشغّلها dad grade
    #[command(hide = true)]
    GradeOne,
    /// شرح خطأ برمزه، مثل: dad explain ض٠٣٠١
    #[command(help_template = SUB_HELP, override_usage = "dad explain <رمز>")]
    Explain {
        /// رمز الخطأ، مثل ض٠٣٠١ أو 0301
        #[arg(value_name = "رمز", help_heading = "المدخلات")]
        code: String,
    },
    /// صفحات HTML من شرح الدوال المكتوب بعد ##
    #[command(help_template = SUB_HELP, override_usage = "dad doc [خيارات] [وحدة أو ملف أو مجلد]")]
    Doc {
        /// اسم وحدة قياسية، أو مسار. بلا شيء: المكتبة القياسية كلها
        #[arg(value_name = "وحدة", help_heading = "المدخلات")]
        what: Option<String>,
        /// المجلد الذي تُكتب فيه الصفحات
        #[arg(short, long, value_name = "مجلد", default_value = "توثيق")]
        #[arg(hide_default_value = true, help_heading = "الخيارات")]
        out: PathBuf,
    },
    /// خادم اللغة للمحررات، يعمل عبر stdin وstdout
    #[command(help_template = SUB_HELP, override_usage = "dad lsp")]
    Lsp {
        /// تضيفه بعض المحررات، ولا يغيّر شيئاً
        #[arg(long, hide = true)]
        stdio: bool,
    },
    /// يشغّله import dad في بايثون، ويتحدث معه عبر stdin وstdout
    #[command(hide = true, help_template = SUB_HELP, override_usage = "dad python-bridge")]
    PythonBridge,
    /// طباعة رموز المحلل اللفظي (للمطورين)
    #[command(help_template = SUB_HELP, override_usage = "dad tokens [خيارات] <ملف>")]
    Tokens(Input),
    /// طباعة شجرة البرنامج (للمطورين)
    #[command(help_template = SUB_HELP, override_usage = "dad ast [خيارات] <ملف>")]
    Ast(Input),
    /// طباعة تعليمات الآلة الافتراضية مع المصدر بجانبها (للمطورين)
    #[command(help_template = SUB_HELP, override_usage = "dad dis [خيارات] <ملف>")]
    Dis(Input),
}

#[derive(Args)]
struct Paths {
    /// ملفات أو مجلدات. بلا مسار: المجلد الحالي
    #[arg(help_heading = "المدخلات", value_name = "مسار")]
    paths: Vec<PathBuf>,
    /// شيفرة تُكتب مباشرة بدل الملف
    #[arg(
        short,
        long,
        help_heading = "الخيارات",
        value_name = "شيفرة",
        conflicts_with = "paths",
        allow_hyphen_values = true
    )]
    code: Option<String>,
}

#[derive(Args)]
struct RunInput {
    #[command(flatten)]
    source: Input,
    /// قيم تصل إلى البرنامج في: من نظام استورد معاملات
    #[arg(
        help_heading = "المدخلات",
        value_name = "معاملات",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    args: Vec<String>,
}

#[derive(Args)]
struct Input {
    /// ملف البرنامج، مثل: برنامج.dad
    #[arg(
        help_heading = "المدخلات",
        value_name = "ملف",
        required_unless_present = "code"
    )]
    file: Option<PathBuf>,
    /// شيفرة تُكتب مباشرة بدل الملف
    #[arg(
        short,
        long,
        help_heading = "الخيارات",
        value_name = "شيفرة",
        conflicts_with = "file",
        allow_hyphen_values = true
    )]
    code: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Digits {
    #[value(alias = "مشرقية")]
    Eastern,
    #[value(alias = "غربية")]
    Western,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Full,
    Simple,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum EngineKind {
    Vm,
    Tree,
}

/// خيارات كل الأوامر.
#[derive(Clone, Copy)]
struct Options {
    format: Format,
    engine: EngineKind,
    max_depth: Option<usize>,
}

fn main() -> ExitCode {
    // المحلل النحوي والمفسّر تكراريان، ومكدس الخيط الرئيسي صغير على ويندوز.
    let worker = std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(real_main);
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        _ => {
            eprintln!("حدث خلل داخلي في ضاد نفسها، وليس في برنامجك. نرجو إبلاغنا به مع البرنامج الذي سببه.");
            ExitCode::from(101)
        }
    }
}

/// «dad برنامج.dad» اختصار لـ «dad run برنامج.dad»، ويحتاجه سطر #! في أول الملف.
fn arguments() -> Vec<std::ffi::OsString> {
    let mut all: Vec<_> = std::env::args_os().collect();
    let is_file = all.get(1).is_some_and(|a| {
        let path = Path::new(a);
        path.extension().is_some_and(|x| x == "dad") || path.is_file()
    });
    if is_file {
        all.insert(1, "run".into());
    }
    all
}

fn real_main() -> ExitCode {
    let cli = match Cli::try_parse_from(arguments()) {
        Ok(cli) => cli,
        Err(e) => return usage_error(&e),
    };
    let opts = Options {
        format: cli.error_format.unwrap_or(Format::Full),
        engine: cli.interp,
        max_depth: cli.max_depth,
    };
    let Some(command) = cli.command else {
        return repl::repl_command(opts);
    };
    match command {
        Command::Explain { code } => explain_command(&code),
        Command::Run(i) => run_command(i, opts),
        Command::Check(p) => files::check_command(p, opts),
        Command::Fmt {
            paths,
            check,
            digits,
        } => files::fmt_command(paths, check, digits, opts),
        Command::Lint(p) => files::lint_command(p, opts),
        Command::Typecheck(p) => files::types_command(p, opts),
        Command::Test(p) => test::test_command(p, opts),
        Command::Grade(i) => grade::grade_command(i, opts),
        Command::GradeOne => grade::child_command(opts),
        Command::Doc { what, out } => doc::doc_command(what, &out, opts),
        Command::Lsp { .. } => match dad_lsp::stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("توقف خادم اللغة: {why}");
                ExitCode::FAILURE
            }
        },
        Command::PythonBridge => bridge::bridge_command(opts),
        Command::Tokens(i) => tokens_command(i, opts),
        Command::Ast(i) => ast_command(i, opts),
        Command::Dis(i) => dis_command(i, opts),
    }
}

/// أخطاء سطر الأوامر نفسه، بالعربية بدل رسائل clap الإنجليزية.
fn usage_error(e: &clap::Error) -> ExitCode {
    use clap::error::{ContextKind, ContextValue};
    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        let _ = e.print();
        return ExitCode::SUCCESS;
    }
    let text = |k| match e.get(k) {
        Some(ContextValue::String(s)) => s.clone(),
        Some(ContextValue::Strings(v)) => v.join(" "),
        _ => String::new(),
    };
    let message = match e.kind() {
        ErrorKind::InvalidSubcommand => {
            format!("الأمر «{}» غير معروف", text(ContextKind::InvalidSubcommand))
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "لم تحدد أي أمر".into()
        }
        ErrorKind::MissingRequiredArgument => {
            format!("ينقص الأمر: {}", text(ContextKind::InvalidArg))
        }
        ErrorKind::InvalidValue => format!(
            "القيمة «{}» غير مقبولة هنا",
            text(ContextKind::InvalidValue)
        ),
        ErrorKind::UnknownArgument => format!("«{}» غير معروف", text(ContextKind::InvalidArg)),
        ErrorKind::ArgumentConflict => "اختر واحداً فقط: ملفاً أو شيفرة مباشرة".into(),
        _ => "لم أفهم الأمر".into(),
    };
    eprintln!("{message}\n\nلتشغيل برنامج: dad run برنامج.dad\nلكل الأوامر:    dad --help");
    ExitCode::from(2)
}

fn explain_command(code: &str) -> ExitCode {
    match find_code(code).and_then(explain) {
        Some(text) => {
            print_out(text);
            ExitCode::SUCCESS
        }
        None => {
            eprintln!(
                "لا يوجد خطأ برمز «{code}». الرمز يظهر بين قوسين في أول رسالة الخطأ، مثل ض٠٣٠١"
            );
            ExitCode::from(2)
        }
    }
}

/// يطبع نصاً دون انهيار إن أُغلق الأنبوب، مثل: dad ast ملف | head
fn print_out(text: &str) {
    let _ = io::stdout().write_all(text.as_bytes());
}

fn tokens_command(input: Input, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let (file, _) = match s.open(input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let src = s.interp.sm.file(file).src.clone();
    let (tokens, diags) = tokenize(&src, file, &mut s.interp.names);
    print_out(&tokens::dump(&tokens, &s.interp.sm, &s.interp.names));
    s.finish(&diags)
}

fn ast_command(input: Input, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let (file, _) = match s.open(input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let src = s.interp.sm.file(file).src.clone();
    let (tokens, mut diags) = tokenize(&src, file, &mut s.interp.names);
    let (program, more) = dad_parser::parse(tokens, &src, &mut s.interp.names);
    diags.extend(more);
    print_out(&dad_ast::print_program(
        &program,
        &s.interp.sm,
        &s.interp.names,
    ));
    s.finish(&diags)
}

fn dis_command(input: Input, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, vec![]);
    let (file, path) = match s.open(input) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let loaded = s.load(file, path.as_deref());
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return s.finish(&loaded.diags);
    }
    let module = &s.loader.modules[loaded.id.0 as usize];
    let code = dad_compiler::compile(
        &module.program,
        &module.name,
        dad_span::Span::new(file, 0, 0),
        &s.interp.names,
        dad_runtime::MAX_DEPTH,
        false,
    );
    if let Err(why) = dad_bytecode::verify(&code) {
        eprintln!("خلل داخلي في المترجم: {why}");
        return ExitCode::from(101);
    }
    let builtins = s.interp.builtin_names();
    print_out(&dad_bytecode::disassemble(
        &code,
        &s.interp.sm,
        &s.interp.names,
        &builtins,
    ));
    s.finish(&loaded.diags)
}

fn run_command(input: RunInput, opts: Options) -> ExitCode {
    let mut s = Session::new(opts, input.args);
    let (file, path) = match s.open(input.source) {
        Ok(f) => f,
        Err(code) => return code,
    };
    let loaded = s.load(file, path.as_deref());
    if loaded.diags.iter().any(Diagnostic::is_error) {
        return s.finish(&loaded.diags);
    }
    s.show(&loaded.diags);
    s.interp.take_modules(&s.loader.modules);
    watch_interrupt();
    let result = s.interp.run(loaded.id);
    s.stopped(result)
}
