//! الأمر `dad`: تشغيل البرامج وفحصها، وأوامر تشخيصية للمطورين.

mod tokens;

use clap::error::ErrorKind;
use clap::{Args, Parser, Subcommand, ValueEnum};
use dad_ast::Program;
use dad_diagnostics::{
    count_errors, count_warnings, explain, find_code, render_all, Diagnostic, ErrorCode,
    FullRenderer, JsonRenderer, Renderer, SimpleRenderer,
};
use dad_interp::{unsupported, Interp, STACK_SIZE};
use dad_lexer::{tokenize, Token};
use dad_span::{FileId, Interner, SourceMap};
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HELP: &str = "\
{about}

الاستخدام: dad <أمر> [خيارات]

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
    command: Command,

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
    Run(Input),
    /// فحص برنامج وعرض أخطائه دون تشغيله
    #[command(help_template = SUB_HELP, override_usage = "dad check [خيارات] <ملف>")]
    Check(Input),
    /// شرح خطأ برمزه، مثل: dad explain ض٠٣٠١
    #[command(help_template = SUB_HELP, override_usage = "dad explain <رمز>")]
    Explain {
        /// رمز الخطأ، مثل ض٠٣٠١ أو 0301
        #[arg(value_name = "رمز", help_heading = "المدخلات")]
        code: String,
    },
    /// طباعة رموز المحلل اللفظي (للمطورين)
    #[command(help_template = SUB_HELP, override_usage = "dad tokens [خيارات] <ملف>")]
    Tokens(Input),
    /// طباعة شجرة البرنامج (للمطورين)
    #[command(help_template = SUB_HELP, override_usage = "dad ast [خيارات] <ملف>")]
    Ast(Input),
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
enum Format {
    Full,
    Simple,
    Json,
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

fn real_main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => return usage_error(&e),
    };
    let format = cli.error_format.unwrap_or(Format::Full);
    let mut s = Session {
        sm: SourceMap::new(),
        names: Interner::new(),
        format,
    };
    match cli.command {
        Command::Explain { code } => explain_command(&code),
        Command::Run(i) => s.with(i, Session::run),
        Command::Check(i) => s.with(i, Session::check),
        Command::Tokens(i) => s.with(i, Session::tokens),
        Command::Ast(i) => s.with(i, Session::ast),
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

struct Session {
    sm: SourceMap,
    names: Interner,
    format: Format,
}

impl Session {
    fn with(&mut self, input: Input, f: fn(&mut Self, FileId) -> ExitCode) -> ExitCode {
        let loaded = match (input.code, input.file) {
            (Some(code), _) => Ok(("<سطر الأوامر>".to_owned(), code)),
            (None, Some(path)) => read(&path).map(|src| (path.display().to_string(), src)),
            (None, None) => return ExitCode::from(2),
        };
        match loaded {
            Ok((name, src)) => {
                let file = self.sm.add(name, src);
                f(self, file)
            }
            Err(d) => {
                self.show(&[*d]);
                ExitCode::FAILURE
            }
        }
    }

    fn show(&self, diags: &[Diagnostic]) {
        if diags.is_empty() {
            return;
        }
        let color =
            io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
        let renderer: &dyn Renderer = match self.format {
            Format::Full => &FullRenderer { color },
            Format::Simple => &SimpleRenderer,
            Format::Json => &JsonRenderer,
        };
        let text = render_all(diags, &self.sm, renderer, self.format == Format::Json);
        let _ = io::stderr().write_all(text.as_bytes());
    }

    fn lex(&mut self, file: FileId) -> (Vec<Token>, Vec<Diagnostic>) {
        tokenize(&self.sm.file(file).src, file, &mut self.names)
    }

    fn parse(&mut self, file: FileId) -> (Program, Vec<Diagnostic>) {
        let (tokens, mut diags) = self.lex(file);
        let (program, more) = dad_parser::parse(tokens, &self.sm.file(file).src);
        diags.extend(more);
        (program, diags)
    }

    /// كل ما يمنع تشغيل البرنامج، ويُعرف دون تشغيله.
    fn diagnose(&mut self, file: FileId) -> (Program, Vec<Diagnostic>) {
        let (program, mut diags) = self.parse(file);
        if !diags.iter().any(Diagnostic::is_error) {
            diags.extend(unsupported(&program));
        }
        (program, diags)
    }

    /// يعرض التشخيصات، ويرجع رمز الخروج: ١ عند وجود خطأ، والتحذيرات لا تُحسب.
    fn finish(&self, diags: &[Diagnostic]) -> ExitCode {
        self.show(diags);
        if diags.iter().any(Diagnostic::is_error) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }

    fn tokens(&mut self, file: FileId) -> ExitCode {
        let (tokens, diags) = self.lex(file);
        print_out(&tokens::dump(&tokens, &self.sm, &self.names));
        self.finish(&diags)
    }

    fn ast(&mut self, file: FileId) -> ExitCode {
        let (program, diags) = self.parse(file);
        print_out(&dad_ast::print_program(&program, &self.sm, &self.names));
        self.finish(&diags)
    }

    fn check(&mut self, file: FileId) -> ExitCode {
        let diags = self.diagnose(file).1;
        let code = self.finish(&diags);
        if self.format != Format::Json {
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
        } else if diags.is_empty() {
            eprintln!("[]");
        }
        code
    }

    fn run(&mut self, file: FileId) -> ExitCode {
        let (program, diags) = self.diagnose(file);
        if diags.iter().any(Diagnostic::is_error) {
            return self.finish(&diags);
        }
        self.show(&diags);
        // في الطرفية يظهر كل سطر فوراً، وفي الملفات والأنابيب نجمع الكتابة لتكون أسرع.
        let mut line;
        let mut block;
        let out: &mut dyn Write = if io::stdout().is_terminal() {
            line = io::stdout();
            &mut line
        } else {
            block = BufWriter::new(io::stdout());
            &mut block
        };
        let mut input = io::stdin().lock();
        let result = Interp::new(&self.sm, &mut self.names, out, &mut input).run(&program);
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(d) => self.finish(&[*d]),
        }
    }
}

fn read(path: &Path) -> Result<String, Box<Diagnostic>> {
    let shown = path.display();
    let bytes = std::fs::read(path).map_err(|e| {
        let d = |m: String| Diagnostic::error(ErrorCode::FILE_READ, m);
        let d = match e.kind() {
            io::ErrorKind::NotFound => {
                let d = d(format!("لم أجد الملف «{shown}»"));
                let with_ext = path.with_extension("dad");
                if path.extension().is_none() && with_ext.exists() {
                    d.help(format!("هل تقصد «{}»؟", with_ext.display()))
                } else {
                    d.help("تأكد من اسم الملف، ومن أنك في المجلد الصحيح")
                }
            }
            _ if path.is_dir() => {
                d(format!("«{shown}» مجلد وليس ملفاً")).help("اكتب اسم ملف داخله، مثل: برنامج.dad")
            }
            _ => d(format!("تعذرت قراءة الملف «{shown}»"))
                .note(format!("السبب من نظام التشغيل: {e}")),
        };
        Box::new(d)
    })?;
    String::from_utf8(bytes).map_err(|_| {
        Box::new(
            Diagnostic::error(
                ErrorCode::FILE_ENCODING,
                format!("الملف «{shown}» ليس نصاً بترميز UTF-8"),
            )
            .help("افتحه في محررك واحفظه من جديد بترميز UTF-8"),
        )
    })
}
