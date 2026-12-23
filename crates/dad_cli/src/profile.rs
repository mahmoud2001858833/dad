//! `dad run --profile`: أين يذهب وقت البرنامج، من عيّنات كل مللي ثانية تقريباً.

use crate::session::interrupted;
use dad_runtime::{Place, Profile, Runtime};
use dad_span::{eastern, SourceMap};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(1);
/// كم سطراً في كل جدول.
const SHOWN: usize = 10;

/// يطلب العيّنات من خيط آخر حتى ينتهي البرنامج.
pub struct Sampler {
    done: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    started: Instant,
}

impl Sampler {
    pub fn start(rt: &mut Runtime) -> Self {
        rt.start_profile();
        let done = Arc::new(AtomicBool::new(false));
        let (stop, signal) = (done.clone(), interrupted());
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(EVERY);
                signal.sample();
            }
        });
        Sampler {
            done,
            thread,
            started: Instant::now(),
        }
    }

    /// يطبع التقرير على مخرج الأخطاء، فلا يختلط بناتج البرنامج.
    pub fn report(self, rt: &mut Runtime) {
        let took = self.started.elapsed();
        self.done.store(true, Ordering::Relaxed);
        let _ = self.thread.join();
        if let Some(p) = rt.take_profile() {
            eprint!("{}", table(&p, took, &rt.sm));
        }
    }
}

/// الأكثر أولاً، ثم بالنص الظاهر، فالترتيب ثابت.
fn top<K: Hash + Eq>(all: &HashMap<K, usize>, shown: impl Fn(&K) -> String) -> Vec<(String, &K)> {
    let mut rows: Vec<_> = all.iter().map(|(k, n)| (shown(k), k, *n)).collect();
    rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(SHOWN);
    rows.into_iter().map(|(name, k, _)| (name, k)).collect()
}

fn table(p: &Profile, took: Duration, sm: &SourceMap) -> String {
    let mut out = String::new();
    let ms = eastern(took.as_millis() as usize);
    let _ = writeln!(
        out,
        "\n───── أين ذهب الوقت ({ms} مللي ثانية، {} عيّنة) ─────",
        eastern(p.samples)
    );
    if p.samples == 0 {
        out += "انتهى البرنامج قبل أول عيّنة. جرّب بيانات أكثر.\n";
        return out;
    }
    let part = |n: usize| {
        let tenths = (n * 1000 + p.samples / 2) / p.samples;
        format!("{}٫{}٪", eastern(tenths / 10), eastern(tenths % 10))
    };
    let place = |f: &Place| match f.at {
        Some(at) => {
            let line = sm.line_col(at.file, at.start as usize).line;
            let file = short(&sm.file(at.file).name);
            format!("{}  ({file}، السطر {})", f.name, eastern(line))
        }
        None => f.name.to_string(),
    };
    out += "\nالدوال: وقتها وحدها، ثم مع ما تستدعيه\n";
    for (name, f) in top(&p.own, place) {
        let (own, total) = (part(p.own[f]), part(p.total[f]));
        let _ = writeln!(out, "  {own:>6}  {total:>6}  {name}");
    }
    // العيّنة تُؤخذ عند نقطة فحص، فوقت جسم الحلقة يظهر على سطر رأسها.
    out += "\nالأسطر: أقرب دورة حلقة أو استدعاء أو رجوع\n";
    let line = |(file, line): &(dad_span::FileId, usize)| {
        let f = sm.file(*file);
        let text = f.line_text(*line).trim();
        format!("{}، السطر {}: {text}", short(&f.name), eastern(*line))
    };
    for (name, l) in top(&p.lines, line) {
        let _ = writeln!(out, "  {:>6}  {name}", part(p.lines[l]));
    }
    out
}

fn short(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
