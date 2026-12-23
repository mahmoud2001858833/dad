//! البحث عن ملفات الوحدات. الأسماء تُقارن بعد التطبيع، لأن أنظمة الملفات تخزن العربية
//! بأشكال مختلفة: macOS قد يفكك الحروف (NFD)، وغيره يحفظها مركبة (NFC).

use dad_host::fs;
use dad_lexer::normalize_ident;
use std::path::{Path, PathBuf};

const PACKAGE_FILE: &str = "__وحدة__";

pub enum Found {
    Nothing,
    File(PathBuf),
    Many(PathBuf, PathBuf),
    Native(usize),
    Std(usize),
}

pub fn parent(p: &Path) -> PathBuf {
    p.parent().unwrap_or(Path::new("")).to_owned()
}

pub fn stem(p: &Path) -> String {
    p.file_stem()
        .map_or(String::new(), |s| s.to_string_lossy().into_owned())
}

/// المسار الحقيقي، لنعرف أن مسارين يشيران إلى الملف نفسه.
pub fn real(p: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(p) {
        return real;
    }
    // ملف حُذف أو لم يُحفظ بعد: مجلده موجود.
    match (p.parent().map(fs::canonicalize), p.file_name()) {
        (Some(Ok(dir)), Some(name)) => dir.join(name),
        _ => p.to_owned(),
    }
}

fn is_dad(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "dad")
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let place = if dir == Path::new("") {
        Path::new(".")
    } else {
        dir
    };
    let Ok(read) = fs::read_dir(place) else {
        return vec![];
    };
    let mut all: Vec<PathBuf> = read.flatten().map(|e| dir.join(e.file_name())).collect();
    all.sort();
    all
}

pub fn is_package_file(p: &Path) -> bool {
    is_dad(p) && normalize_ident(&stem(p)) == normalize_ident(PACKAGE_FILE)
}

fn package_file(dir: &Path) -> Option<PathBuf> {
    entries(dir).into_iter().find(|p| is_package_file(p))
}

pub fn is_package(dir: &Path) -> bool {
    package_file(dir).is_some()
}

/// `wanted` اسم مطبَّع. نقبل ملفاً `أ.dad`، أو مجلداً `أ` فيه ملف الحزمة.
pub fn in_dir(dir: &Path, wanted: &str) -> Found {
    let mut found = entries(dir).into_iter().filter_map(|p| {
        if is_dad(&p) {
            return (normalize_ident(&stem(&p)) == wanted && fs::is_file(&p)).then_some(p);
        }
        let name = p.file_name()?.to_string_lossy().into_owned();
        if normalize_ident(&name) != wanted || !fs::is_dir(&p) {
            return None;
        }
        package_file(&p)
    });
    match (found.next(), found.next()) {
        (None, _) => Found::Nothing,
        (Some(a), None) => Found::File(a),
        (Some(a), Some(b)) => Found::Many(a, b),
    }
}

pub fn is_plain_dir(dir: &Path, wanted: &str) -> bool {
    entries(dir).iter().any(|p| {
        fs::is_dir(p)
            && p.file_name()
                .is_some_and(|n| normalize_ident(&n.to_string_lossy()) == wanted)
    })
}

/// أسماء الوحدات الموجودة في مجلد، للاقتراحات.
pub fn modules_in(dir: &Path) -> Vec<String> {
    entries(dir)
        .iter()
        .filter(|p| !is_package_file(p) && (is_dad(p) || (fs::is_dir(p) && is_package(p))))
        .map(|p| stem(p))
        .collect()
}

/// أقرب مجلد أعلى فيه ملف المشروع ضاد.toml.
pub fn project_root(dir: &Path) -> Option<PathBuf> {
    let start = real(if dir == Path::new("") {
        Path::new(".")
    } else {
        dir
    });
    let wanted = normalize_ident("ضاد");
    start
        .ancestors()
        .find(|d| {
            entries(d).iter().any(|p| {
                p.extension().is_some_and(|e| e == "toml") && normalize_ident(&stem(p)) == wanted
            })
        })
        .map(Path::to_owned)
}

/// ملف `اسم.dad` في مجلد، مهما كان شكل كتابة الاسم على القرص.
pub fn file_in(dir: &Path, name: &str) -> Option<PathBuf> {
    match in_dir(dir, &normalize_ident(name)) {
        Found::File(p) => Some(p),
        _ => None,
    }
}
