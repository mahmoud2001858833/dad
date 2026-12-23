//! المشروع الذي نعمل عليه: مجلده، وملفاه.

use crate::{error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_host::fs;
use dad_project::{Lock, Manifest, LOCK, MANIFEST};
use dad_span::{FileId, SourceMap};
use std::path::{Path, PathBuf};

pub struct Project {
    pub root: PathBuf,
    /// لعرض الأخطاء بأماكنها.
    pub sm: SourceMap,
    pub file: FileId,
    pub manifest: Manifest,
    pub lock: Option<Lock>,
}

pub(crate) fn write(path: &Path, text: &str) -> Res<()> {
    // ملف كامل أو لا شيء: انقطاع في الوسط لا يفسد ملف المستخدم.
    let new = path.with_extension(format!("new-{}", std::process::id()));
    let made = fs::write(&new, text).and_then(|()| fs::rename(&new, path));
    made.map_err(|e| {
        let _ = fs::remove_file(&new);
        let m = format!("تعذرت كتابة «{}»", path.display());
        Box::new(error(ErrorCode::PROJECT_STATE, m).note(format!("السبب من نظام التشغيل: {e}")))
    })
}

fn text(path: &Path) -> Res<Option<String>> {
    let failed = |why: String| {
        let m = format!("تعذرت قراءة «{}»", path.display());
        Box::new(error(ErrorCode::PROJECT_STATE, m).note(why))
    };
    match fs::read(path) {
        Ok(b) => String::from_utf8(b)
            .map(Some)
            .map_err(|_| failed("ليس نصاً بترميز UTF-8".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(format!("السبب من نظام التشغيل: {e}"))),
    }
}

impl Project {
    /// المشروع الذي فيه `dir`. الخطأ في أحد الملفين يعود ومعه ما يُعرض به.
    pub fn open(dir: &Path) -> Result<Project, (Box<Diagnostic>, SourceMap)> {
        let mut sm = SourceMap::new();
        match Self::read(dir, &mut sm) {
            Ok((root, file, manifest, lock)) => Ok(Project {
                root,
                sm,
                file,
                manifest,
                lock,
            }),
            Err(d) => Err((d, sm)),
        }
    }

    #[allow(clippy::type_complexity)]
    fn read(dir: &Path, sm: &mut SourceMap) -> Res<(PathBuf, FileId, Manifest, Option<Lock>)> {
        let Some(root) = dad_loader::project_root(dir) else {
            return Err(Box::new(
                error(ErrorCode::PROJECT_STATE, "لا يوجد مشروع هنا")
                    .note(format!("بحثت عن {MANIFEST} في هذا المجلد وما فوقه"))
                    .help("لمشروع جديد: dad new مشروعي"),
            ));
        };
        let src = text(&root.join(MANIFEST))?.unwrap_or_default();
        let file = sm.add(MANIFEST, src);
        let manifest = Manifest::read(&sm.file(file).src, file)?;
        let lock = match text(&root.join(LOCK))? {
            Some(src) => {
                let file = sm.add(LOCK, src);
                Some(Lock::read(&sm.file(file).src, file)?)
            }
            None => None,
        };
        Ok((root, file, manifest, lock))
    }

    pub fn source(&self) -> &str {
        &self.sm.file(self.file).src
    }

    /// يجرب نصاً آخر لـ `ضاد.toml` دون أن يكتبه.
    pub(crate) fn try_source(&mut self, src: String) -> Res<()> {
        let file = self.sm.add(MANIFEST, src);
        self.manifest = Manifest::read(&self.sm.file(file).src, file)?;
        self.file = file;
        Ok(())
    }
}
