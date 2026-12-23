//! `dad run --sandbox`: ما يُسمح به للبرنامج، والحدود التي يقف عندها. docs/SANDBOX.md

use dad_host::jail::{self, Grants};
use dad_runtime::Runtime;
use dad_span::eastern;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// رمز الخروج عند تجاوز الوقت أو الذاكرة أو المطبوع. الخطأ العادي ١، وخطأ سطر الأوامر ٢.
pub const OVER_LIMIT: u8 = 3;
/// ذاكرة البرنامج المعزول إن لم تُذكر، بالميجابايت.
const MEMORY: usize = 256;

#[derive(clap::Args)]
pub struct Limits {
    /// شغّل برنامجاً لا تثق به: لا ملفات ولا شبكة ولا أوامر إلا ما تسمح به
    #[arg(long, help_heading = "الوضع المعزول")]
    sandbox: bool,
    /// اسمح بقراءة مجلد أو ملف
    #[arg(
        long,
        value_name = "مسار",
        requires = "sandbox",
        help_heading = "الوضع المعزول"
    )]
    allow_read: Vec<PathBuf>,
    /// اسمح بقراءة مجلد أو ملف والكتابة فيه
    #[arg(
        long,
        value_name = "مسار",
        requires = "sandbox",
        help_heading = "الوضع المعزول"
    )]
    allow_write: Vec<PathBuf>,
    /// اسمح بالاتصال بجهاز، مثل example.com أو example.com:443
    #[arg(
        long,
        value_name = "نطاق",
        requires = "sandbox",
        help_heading = "الوضع المعزول"
    )]
    allow_net: Vec<String>,
    /// اسمح برؤية متغير بيئة
    #[arg(
        long,
        value_name = "اسم",
        requires = "sandbox",
        help_heading = "الوضع المعزول"
    )]
    allow_env: Vec<String>,
    /// أكثر عدد من الخطوات، والخطوة دورة حلقة أو استدعاء دالة
    #[arg(long, value_name = "عدد", help_heading = "الحدود")]
    #[arg(value_parser = clap::value_parser!(u64).range(1..))]
    max_steps: Option<u64>,
    /// أطول وقت، بالثواني
    #[arg(long, value_name = "ثوانٍ", help_heading = "الحدود")]
    #[arg(value_parser = clap::value_parser!(u64).range(1..))]
    max_time: Option<u64>,
    /// أكبر ذاكرة، بالميجابايت. في الوضع المعزول ٢٥٦ إن لم تُذكر
    #[arg(long, value_name = "ميجابايت", help_heading = "الحدود")]
    #[arg(value_parser = clap::value_parser!(u32).range(1..))]
    max_memory: Option<u32>,
    /// أكثر ما يُطبع، بالميجابايت
    #[arg(long, value_name = "ميجابايت", help_heading = "الحدود")]
    #[arg(value_parser = clap::value_parser!(u32).range(1..))]
    max_output: Option<u32>,
}

/// ما بقي من المطبوع، بالبايت.
static LEFT: AtomicUsize = AtomicUsize::new(usize::MAX);

/// المخرج مع حد لما يُكتب فيه.
struct Counted(io::Stdout);

impl Write for Counted {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let left = LEFT.load(Ordering::Relaxed);
        if b.len() > left {
            // لا نقطع حرفاً من وسطه.
            let left = (0..=left).rev().find(|i| b[*i] & 0xC0 != 0x80).unwrap_or(0);
            let _ = self.0.write_all(&b[..left]);
            let _ = self.0.flush();
            over("طبع البرنامج أكثر من المسموح");
        }
        LEFT.store(left - b.len(), Ordering::Relaxed);
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn over(why: &str) {
    eprintln!("\nأُوقف البرنامج: {why}.");
    std::process::exit(OVER_LIMIT.into());
}

impl Limits {
    fn memory(&self) -> Option<usize> {
        match self.max_memory {
            Some(n) => Some(n as usize),
            None => self.sandbox.then_some(MEMORY),
        }
    }

    /// المخرج إن كان لأي حد أن ينهي العملية فجأة: بلا تجميع، فلا يضيع ما طُبع قبلها.
    pub fn output(&self) -> Option<Box<dyn Write>> {
        if let Some(n) = self.max_output {
            LEFT.store((n as usize) << 20, Ordering::Relaxed);
        }
        let abrupt =
            self.max_output.is_some() || self.max_time.is_some() || self.memory().is_some();
        abrupt.then(|| Box::new(Counted(io::stdout())) as Box<dyn Write>)
    }

    /// يبدأ العزل والحدود. بعد تحميل البرنامج ووحداته، فلا يحتاج إذناً ليقرأ شيفرته.
    pub fn start(self, rt: &mut Runtime) -> Result<(), ExitCode> {
        if let Some(n) = self.memory() {
            dad_runtime::heap().set_cap(n << 20, || over("احتاج ذاكرة أكثر من المسموح"));
        }
        if let Some(n) = self.max_steps {
            rt.limit_steps(n);
        }
        if let Some(n) = self.max_time {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(n));
                over(&format!("لم ينتهِ خلال {} ثانية", eastern(n as usize)));
            });
        }
        if !self.sandbox {
            return Ok(());
        }
        let grants = Grants {
            read: self.allow_read,
            write: self.allow_write,
            net: self.allow_net,
            env: self.allow_env,
            by_options: true,
        };
        jail::lock(grants).map_err(|(path, e)| {
            eprintln!("لا يمكن السماح بـ «{}»: {}", path.display(), reason(&e));
            ExitCode::from(2)
        })
    }
}

fn reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "غير موجود".into(),
        io::ErrorKind::PermissionDenied => "لا صلاحية للوصول إليه".into(),
        _ => e.to_string(),
    }
}
