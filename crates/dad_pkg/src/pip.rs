//! قسم `[بايثون]`: بيئة خاصة بالمشروع في `.dad/python-env`، يستعملها الجسر وحده.
//!
//! `--only-binary :all:` شرط لا خيار: حزمة مصدرية تشغّل `setup.py` من كاتبها وقت التثبيت.

use crate::install::Mode;
use crate::{clean, error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_host::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// ما في البيئة الآن، فلا نشغّل pip إن لم يتغير شيء.
const STAMP: &str = "ضاد.txt";

fn failed(message: &str) -> Diagnostic {
    error(ErrorCode::FETCH_FAILED, message)
}

fn candidates() -> Vec<(String, Vec<&'static str>)> {
    if let Some(p) = dad_host::env::var("DAD_PYTHON").filter(|p| !p.trim().is_empty()) {
        return vec![(p, vec![])];
    }
    let mut all = vec![
        ("python3".to_owned(), vec![]),
        ("python".to_owned(), vec![]),
    ];
    if cfg!(windows) {
        all.push(("py".to_owned(), vec!["-3"]));
    }
    all
}

fn make(env: &Path) -> Res<()> {
    let mut why = String::new();
    for (program, args) in candidates() {
        let mut c = Command::new(&program);
        c.args(args).args(["-I", "-m", "venv", "--clear"]).arg(env);
        match c.stdin(Stdio::null()).output() {
            Ok(o) if o.status.success() => return Ok(()),
            Ok(o) => why = String::from_utf8_lossy(&o.stderr).into_owned(),
            Err(e) => why = e.to_string(),
        }
    }
    Err(Box::new(
        error(
            ErrorCode::NO_PYTHON,
            "المشروع يحتاج مكتبات بايثون، ولم أستطع تجهيز بيئة لها",
        )
        .note(format!("السبب: {}", clean(why.trim())))
        .help("ثبّت Python 3.8 أو أحدث من python.org")
        .help("إن كانت مثبتة في مكان آخر، فضع مسارها في متغير البيئة DAD_PYTHON"),
    ))
}

fn pip(env: &Path) -> Command {
    let mut c = Command::new(dad_std::project_python(env));
    c.args([
        "-I",
        "-m",
        "pip",
        "--disable-pip-version-check",
        "--no-input",
    ]);
    c.env("PYTHONIOENCODING", "utf-8").stdin(Stdio::null());
    c
}

/// ما ثُبّت: الاسم والإصدار، بلا أدوات البيئة نفسها.
fn listed(env: &Path) -> Res<Vec<(String, String)>> {
    let bad = |why: String| Box::new(failed("تعذرت معرفة مكتبات بايثون المثبتة").note(clean(&why)));
    let out = pip(env)
        .args(["list", "--format=json"])
        .output()
        .map_err(|e| bad(e.to_string()))?;
    let all: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| bad(e.to_string()))?;
    let mut found: Vec<(String, String)> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["name"].as_str()?.to_owned(),
                p["version"].as_str()?.to_owned(),
            ))
        })
        .filter(|(n, _)| !["pip", "setuptools", "wheel"].contains(&n.as_str()))
        .collect();
    found.sort();
    Ok(found)
}

fn stamp(wants: &[String], pins: &[(String, String)]) -> String {
    let pins = pins.iter().map(|(n, v)| format!("{n}=={v}\n"));
    wants
        .iter()
        .map(|w| format!("{w}\n"))
        .chain(["\n".into()])
        .chain(pins)
        .collect()
}

/// يثبّت المطلوب، ويرجع الإصدارات الدقيقة لملف القفل.
pub fn install(
    root: &Path,
    wants: &[String],
    pins: &[(String, String)],
    mode: &Mode,
) -> Res<Vec<(String, String)>> {
    let env: PathBuf = root.join(dad_std::PYTHON_ENV);
    if wants.is_empty() {
        return Ok(vec![]);
    }
    let note = env.join(STAMP);
    let update = mode.update.as_ref().is_some_and(Vec::is_empty);
    let ready = fs::read(&note).is_ok_and(|b| b == stamp(wants, pins).as_bytes());
    if ready && !update {
        return Ok(pins.to_vec());
    }
    // بيئة جديدة كل مرة: ما أزيل من ضاد.toml يذهب معها.
    let fail = |e: std::io::Error| Box::new(failed("تعذر تجهيز بيئة بايثون").note(e.to_string()));
    fs::create_dir_all(&env).map_err(fail)?;
    make(&env)?;
    let limits = env.join("limits.txt");
    let text: String = pins.iter().map(|(n, v)| format!("{n}=={v}\n")).collect();
    fs::write(&limits, text).map_err(fail)?;
    let run = |with_limits: bool| {
        let mut c = pip(&env);
        c.args(["install", "--quiet", "--only-binary", ":all:"]);
        if with_limits {
            c.arg("--constraint").arg(&limits);
        }
        c.arg("--").args(wants).output()
    };
    let keep = !update && !pins.is_empty();
    let mut out = run(keep).map_err(fail)?;
    if !out.status.success() && keep && !mode.locked {
        out = run(false).map_err(fail)?;
    }
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let last = said
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .unwrap_or("");
        return Err(Box::new(
            failed("تعذر تثبيت مكتبات بايثون التي يحتاجها المشروع")
                .note(format!("المطلوب: {}", wants.join("، ")))
                .note(format!("قالت pip: {}", clean(last)))
                .help("تأكد من الاسم والإصدار ومن اتصالك")
                .help("نقبل المكتبات الجاهزة فقط (wheel)، لأن غيرها يشغّل شيفرة وقت التثبيت"),
        ));
    }
    let found = listed(&env)?;
    if mode.locked && found != pins {
        return Err(Box::new(
            error(
                ErrorCode::PROJECT_STATE,
                "مكتبات بايثون التي ثُبّتت ليست ما في ضاد.lock",
            )
            .help("شغّل على جهازك: dad install، ثم أضف ضاد.lock إلى git"),
        ));
    }
    fs::write(&note, stamp(wants, &found)).map_err(fail)?;
    Ok(found)
}
