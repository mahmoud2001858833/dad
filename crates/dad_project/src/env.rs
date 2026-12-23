//! بيئة المشروع: أي مجلد يعطيه «استورد س» لكل ملف. لا تثبيت عام، فكل مشروع يرى ما في قفله وحده.

use crate::{name_key, Lock, Locked, Manifest, Source, Version, LOCK, MANIFEST};
use dad_host::fs;
use dad_lexer::normalize_ident;
use dad_span::FileId;
use std::path::{Component, Path, PathBuf};

/// مجلد ضاد في مجلد المستخدم، أو ما في `DAD_HOME`.
pub fn home() -> Option<PathBuf> {
    let set = dad_host::env::var("DAD_HOME").filter(|v| !v.trim().is_empty());
    match set {
        Some(p) => fs::absolute(Path::new(&p)).ok(),
        None => dad_host::env::home_dir().map(|h| h.join(".dad")),
    }
}

/// الذاكرة المؤقتة المشتركة: كل حزمة تُنزَّل مرة واحدة على الجهاز.
pub fn cache() -> Option<PathBuf> {
    home().map(|h| h.join("cache"))
}

/// بلا `.` و`..`، دون لمس القرص.
pub fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(out.components().next_back(), Some(Component::Normal(_))) =>
            {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// مجلد الحزمة. البصمة في اسمه، فلا يختلط محتويان لإصدار واحد.
pub fn package_dir(root: &Path, p: &Locked) -> Option<PathBuf> {
    match &p.from {
        Source::Path(path) => Some(tidy(&root.join(path))),
        _ => {
            let hash = p.hash.strip_prefix("sha256:")?.get(..16)?;
            Some(
                cache()?
                    .join(name_key(&p.name))
                    .join(format!("{}-{hash}", p.version)),
            )
        }
    }
}

pub struct Placed {
    pub name: String,
    pub version: Version,
    pub dir: PathBuf,
    /// أسماء ما تحتاجه، كما تُقارن بعد «استورد».
    deps: Vec<String>,
}

pub struct Env {
    pub packages: Vec<Placed>,
    /// ما يذكره المشروع نفسه: الاسم مطبَّعاً، وكما كُتب.
    direct: Vec<(String, String)>,
    /// لماذا لم نقرأ أحد الملفين.
    trouble: Option<String>,
}

pub enum Answer {
    /// لا علاقة للحزم بهذا الاسم.
    Nothing,
    Ready(PathBuf),
    /// مذكورة في ضاد.toml، ولم تُثبَّت.
    Missing(String),
    /// مثبتة لأن حزمة أخرى تحتاجها، ومن يستوردها لم يذكرها.
    Undeclared(String),
    /// ملف المشروع أو القفل فيه خطأ.
    Trouble(String),
}

impl Env {
    /// `None` إن لم يكن للمشروع اعتماديات.
    pub fn read(root: &Path) -> Option<Env> {
        let text = |name: &str| {
            fs::read(root.join(name))
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
        };
        let mut env = Env {
            packages: vec![],
            direct: vec![],
            trouble: None,
        };
        match Manifest::read(&text(MANIFEST)?, FileId(0)) {
            Ok(m) => {
                let all = m.deps.iter().chain(&m.dev);
                env.direct = all
                    .map(|d| (normalize_ident(&d.name), d.name.clone()))
                    .collect();
            }
            Err(d) => env.trouble = Some(format!("{MANIFEST}: {}", d.message)),
        }
        if env.direct.is_empty() && env.trouble.is_none() {
            return None;
        }
        match text(LOCK).map(|t| Lock::read(&t, FileId(0))) {
            Some(Ok(lock)) => {
                for p in &lock.packages {
                    env.packages.push(Placed {
                        name: p.name.clone(),
                        version: p.version.clone(),
                        dir: package_dir(root, p)?,
                        deps: p.deps.iter().map(|d| normalize_ident(d)).collect(),
                    });
                }
            }
            Some(Err(d)) => env.trouble = Some(format!("{LOCK}: {}", d.message)),
            None => {}
        }
        Some(env)
    }

    /// الحزمة التي فيها هذا المجلد.
    pub fn owner(&self, dir: &Path) -> Option<usize> {
        let inside = |p: &Placed| dir.starts_with(&p.dir);
        // حزمة داخل حزمة: الأعمق.
        (0..self.packages.len())
            .filter(|i| inside(&self.packages[*i]))
            .max_by_key(|i| self.packages[*i].dir.components().count())
    }

    /// `from` من يستورد: حزمة، أو المشروع نفسه. و`wanted` مطبَّع.
    pub fn find(&self, from: Option<usize>, wanted: &str) -> Answer {
        let declared = match from {
            Some(i) => self.packages[i].deps.iter().any(|d| d == wanted),
            None => self.direct.iter().any(|(d, _)| d == wanted),
        };
        let placed = self
            .packages
            .iter()
            .find(|p| normalize_ident(&p.name) == wanted);
        if let (Some(why), None) = (&self.trouble, from) {
            return Answer::Trouble(why.clone());
        }
        match placed {
            Some(p) if !declared => Answer::Undeclared(p.name.clone()),
            Some(p) if fs::is_dir(&p.dir) => Answer::Ready(p.dir.clone()),
            Some(p) => Answer::Missing(p.name.clone()),
            None => match self.direct.iter().find(|(d, _)| d == wanted) {
                Some((_, name)) if from.is_none() => Answer::Missing(name.clone()),
                _ => Answer::Nothing,
            },
        }
    }

    /// أسماء ما يستطيع المشروع استيراده.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.direct.iter().map(|(_, n)| n.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::tidy;
    use std::path::Path;

    #[test]
    fn dots_are_removed() {
        for (from, to) in [
            ("/أ/ب/../ج", "/أ/ج"),
            ("/أ/./ب", "/أ/ب"),
            ("../أ", "../أ"),
            ("أ/../../ب", "../ب"),
        ] {
            assert_eq!(tidy(Path::new(from)), Path::new(to));
        }
    }
}
