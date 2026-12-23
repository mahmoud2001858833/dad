//! جلسة عمل واحدة: مصادر، ووحدات محمّلة، ومفسّر، وعرض أخطاء.

use crate::{EngineKind, Format, Input, Options, COMMAND_LINE};
use dad_ast::ModuleId;
use dad_diagnostics::{
    render_all, Diagnostic, FullRenderer, JsonRenderer, Renderer, SimpleRenderer,
};
use dad_loader::{read_source, Loaded, Loader, Shared};
use dad_runtime::{Engine, Runtime, Signal, Stop};
use dad_span::{FileId, SourceMap};
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

pub struct Session {
    pub interp: Runtime,
    pub loader: Loader,
    pub format: Format,
}

impl Session {
    pub fn new(opts: Options, args: Vec<String>) -> Self {
        // في الطرفية يظهر كل سطر فوراً، وفي الملفات والأنابيب نجمع الكتابة لتكون أسرع.
        let out: Box<dyn Write> = if io::stdout().is_terminal() {
            Box::new(io::stdout())
        } else {
            Box::new(BufWriter::new(io::stdout()))
        };
        Self::with_output(opts, args, out)
    }

    pub fn with_output(opts: Options, args: Vec<String>, out: Box<dyn Write>) -> Self {
        // القراءة المباشرة من stdin تشارك الطرفية التفاعلية مخزنها المؤقت.
        let input = Box::new(|line: &mut String| io::stdin().read_line(line));
        let engine: &'static dyn Engine = match opts.engine {
            EngineKind::Vm => &dad_vm::VmEngine,
            EngineKind::Tree => &dad_interp::TreeEngine,
        };
        let mut interp = Runtime::new(out, input, interrupted(), args, engine);
        if let Some(n) = opts.max_depth {
            interp.max_calls = n;
        }
        interp.show_error = match opts.format {
            Format::Full => |sm, d| show(sm, std::slice::from_ref(d), Format::Full),
            Format::Simple => |sm, d| show(sm, std::slice::from_ref(d), Format::Simple),
            Format::Json => |sm, d| show(sm, std::slice::from_ref(d), Format::Json),
        };
        let loader = Loader::new(interp.builtin_ids(), interp.install(dad_std::MODULES));
        Session {
            interp,
            loader,
            format: opts.format,
        }
    }

    /// يضيف المصدر المطلوب، ويرجع رقمه ومساره.
    pub fn open(&mut self, input: Input) -> Result<(FileId, Option<PathBuf>), ExitCode> {
        if let Some(code) = input.code {
            return Ok((self.interp.sm.add(COMMAND_LINE, code), None));
        }
        let Some(path) = input.file else {
            return Err(ExitCode::from(2));
        };
        self.open_file(&path).map(|f| (f, Some(path)))
    }

    pub fn open_file(&mut self, path: &Path) -> Result<FileId, ExitCode> {
        match read_source(path) {
            Ok(src) => Ok(self.interp.sm.add(path.display().to_string(), src)),
            Err(d) => {
                self.show(&[*d]);
                Err(ExitCode::FAILURE)
            }
        }
    }

    pub fn load(&mut self, file: FileId, path: Option<&Path>) -> Loaded {
        let mut shared = Shared {
            sm: &mut self.interp.sm,
            names: &mut self.interp.names,
        };
        self.loader.load(&mut shared, file, path)
    }

    /// مدخل جديد في وحدة الطرفية التفاعلية.
    pub fn load_more(&mut self, file: FileId, id: ModuleId) -> Loaded {
        let mut shared = Shared {
            sm: &mut self.interp.sm,
            names: &mut self.interp.names,
        };
        self.loader.load_more(&mut shared, file, id)
    }

    pub fn show(&self, diags: &[Diagnostic]) {
        show(&self.interp.sm, diags, self.format);
    }

    /// يعرض التشخيصات، ويرجع رمز الخروج: ١ عند وجود خطأ، والتحذيرات لا تُحسب.
    pub fn finish(&self, diags: &[Diagnostic]) -> ExitCode {
        self.show(diags);
        if diags.iter().any(Diagnostic::is_error) {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }

    /// كيف انتهى التشغيل، بعد عرض الخطأ إن وُجد.
    pub fn stopped(&self, result: Result<(), Stop>) -> ExitCode {
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(Stop::Exit(code)) => ExitCode::from(code as u8),
            Err(Stop::Interrupted) => {
                eprintln!("\nتوقف البرنامج بطلب منك.");
                ExitCode::from(130)
            }
            Err(Stop::Error(d)) => self.finish(&[*d]),
        }
    }
}

pub fn show(sm: &SourceMap, diags: &[Diagnostic], format: Format) {
    if diags.is_empty() {
        return;
    }
    let color =
        io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    let text = rendered(sm, diags, format, color);
    let _ = io::stderr().write_all(text.as_bytes());
}

pub fn rendered(sm: &SourceMap, diags: &[Diagnostic], format: Format, color: bool) -> String {
    let renderer: &dyn Renderer = match format {
        Format::Full => &FullRenderer { color },
        Format::Simple => &SimpleRenderer,
        Format::Json => &JsonRenderer,
    };
    render_all(diags, sm, renderer, format == Format::Json)
}

/// إشارة واحدة لكل الجلسات، لأن النظام لا يقبل إلا معالجاً واحداً لـ Ctrl+C.
pub fn interrupted() -> Arc<Signal> {
    static FLAG: OnceLock<Arc<Signal>> = OnceLock::new();
    FLAG.get_or_init(Arc::default).clone()
}

pub fn was_interrupted() -> bool {
    interrupted().stopped()
}

/// الضغطة الأولى على Ctrl+C توقف البرنامج عند أقرب نقطة آمنة، والثانية فوراً.
pub fn watch_interrupt() {
    let flag = interrupted();
    let _ = ctrlc::set_handler(move || {
        if flag.stop() || dad_runtime::reading_input() {
            eprintln!("\nتوقف البرنامج بطلب منك.");
            std::process::exit(130);
        }
    });
}
