//! `dad run --watch`: يعيد تشغيل البرنامج كلما تغيرت شيفرته، ويحدّث صفحاته في المتصفح.
//!
//! البرنامج يعمل في عملية وحدها، فيبدأ كل مرة نظيفاً. وتحديث المتصفح يفعله خادم http نفسه، بعد أن
//! نخبره بمتغير بيئة (`dad_std::LIVE_ENV`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const LOOK: Duration = Duration::from_millis(150);
/// أكثر ما ننظر فيه كل مرة.
const MOST: usize = 20_000;

static STOPPED: AtomicBool = AtomicBool::new(false);

type Files = BTreeMap<PathBuf, (Option<SystemTime>, u64)>;

/// شيفرة المشروع: ملفات ضاد وضاد.toml.
fn code(folder: &Path) -> Files {
    let (mut found, mut left) = (Files::new(), MOST);
    walk(folder, &mut found, &mut left);
    found
}

fn walk(folder: &Path, found: &mut Files, left: &mut usize) {
    let Ok(all) = std::fs::read_dir(folder) else {
        return;
    };
    for e in all.flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        let (path, name) = (e.path(), e.file_name());
        let name = name.to_string_lossy();
        if name.starts_with('.') || matches!(&*name, "node_modules" | "target") {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            walk(&path, found, left);
        } else if name.ends_with(".dad") || name.ends_with(".toml") {
            // محررات كثيرة تكتب ملفاً مؤقتاً ثم تسميه، فقد يختفي بين السؤالين.
            let info = std::fs::metadata(&path).ok();
            let when = info.as_ref().and_then(|i| i.modified().ok());
            found.insert(path, (when, info.map_or(0, |i| i.len())));
        }
    }
}

/// اسم ملف اختلف بين المرتين.
fn changed(before: &Files, now: &Files) -> Option<PathBuf> {
    let new = now.iter().find(|(p, v)| before.get(*p) != Some(v));
    let gone = || before.iter().find(|(p, _)| !now.contains_key(*p));
    let path = new.or_else(gone)?.0;
    Some(path.file_name().map_or(path.clone(), PathBuf::from))
}

pub fn watch(file: &Path) -> ExitCode {
    let folder = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_owned(),
        _ => PathBuf::from("."),
    };
    let folder = std::path::absolute(&folder).unwrap_or(folder);
    let Ok(me) = std::env::current_exe() else {
        eprintln!("تعذر تشغيل البرنامج مرة أخرى");
        return ExitCode::FAILURE;
    };
    // ما قبل الملف لنا، وما بعده للبرنامج.
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(at) = args.iter().position(|a| a == "--watch") {
        args.remove(at);
    }
    let _ = ctrlc::set_handler(|| STOPPED.store(true, Ordering::Relaxed));
    loop {
        // قبل التشغيل، فلا يفوتنا تغيير أثناءه.
        let before = code(&folder);
        let started = Command::new(&me)
            .args(&args)
            .env(dad_std::LIVE_ENV, &folder)
            .spawn();
        let mut child = match started {
            Ok(c) => c,
            Err(e) => {
                eprintln!("تعذر تشغيل البرنامج: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut running = true;
        let what = loop {
            std::thread::sleep(LOOK);
            if running && !matches!(child.try_wait(), Ok(None)) {
                running = false;
                if !STOPPED.load(Ordering::Relaxed) {
                    eprintln!("── انتهى البرنامج. يعمل من جديد حين تحفظ تعديلاً، ولإنهائه Ctrl+C");
                }
            }
            if STOPPED.load(Ordering::Relaxed) {
                return farewell(child);
            }
            if let Some(what) = changed(&before, &code(&folder)) {
                break what;
            }
        };
        settle(&folder);
        let _ = child.kill();
        let _ = child.wait();
        eprintln!("── تغير {}، نعيد التشغيل", what.display());
    }
}

/// المحرر قد يحفظ عدة ملفات معاً. ننتظر حتى يهدأ.
fn settle(folder: &Path) {
    let mut last = code(folder);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(50));
        let now = code(folder);
        if now == last {
            return;
        }
        last = now;
    }
}

/// Ctrl+C يصل إلى البرنامج أيضاً، فنعطيه وقتاً ليودّع.
fn farewell(mut child: Child) -> ExitCode {
    let until = Instant::now() + Duration::from_secs(5);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    ExitCode::from(130)
}

/// في البرنامج نفسه: ينتهي إن أُغلق من يراقبه بلا وداع، فلا يبقى خادم قديم على المنفذ.
#[cfg(unix)]
pub fn follow_parent() {
    if std::env::var_os(dad_std::LIVE_ENV).is_none() {
        return;
    }
    let parent = std::os::unix::process::parent_id();
    let _ = std::thread::Builder::new().spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        if std::os::unix::process::parent_id() != parent {
            std::process::exit(129);
        }
    });
}

#[cfg(not(unix))]
pub fn follow_parent() {}
