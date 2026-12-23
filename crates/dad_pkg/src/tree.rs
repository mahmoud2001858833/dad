//! ملفات حزمة في الذاكرة. كل مصدر (مجلد، أو git، أو أرشيف) يمر من [`Tree::add`]، فالفحص واحد لها كلها.

use crate::{clean, error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_host::fs;
use dad_lexer::normalize_ident;
use dad_project::{name_key, Manifest, LOCK, MANIFEST};
use dad_span::FileId;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;
use zip::write::SimpleFileOptions;

pub const MOST_BYTES: usize = 64 << 20;
const MOST_IN_FILE: usize = 16 << 20;
const MOST_FILES: usize = 10_000;
const DEEPEST: usize = 24;

#[derive(Default, Debug)]
pub struct Tree {
    /// المسار بـ `/` وبشكل NFC.
    files: BTreeMap<String, Vec<u8>>,
    /// المسارات بأحرف صغيرة: ماك وويندوز لا يفرّقان بينها. والقيمة: أهو ملف أم مجلد؟
    seen: HashMap<String, (String, bool)>,
    bytes: usize,
}

fn refused(message: String) -> Diagnostic {
    error(ErrorCode::PACKAGE_REFUSED, message)
}

/// ما لا يدخل الحزمة: كل ما يبدأ بنقطة (ومنه .git و.env)، ومجلدات البناء، وملف القفل.
pub fn left_out(name: &str) -> bool {
    name.starts_with('.')
        || ["target", "node_modules", "__pycache__"].contains(&name)
        || normalize_ident(name) == normalize_ident(LOCK)
}

/// لماذا لا نكتب جزء المسار هذا على أي نظام.
fn bad_part(part: &str) -> Option<&'static str> {
    let device = |s: &str| {
        let s = s
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        ["CON", "PRN", "AUX", "NUL"].contains(&s.as_str())
            || (s.len() == 4
                && (s.starts_with("COM") || s.starts_with("LPT"))
                && s.as_bytes()[3].is_ascii_digit())
    };
    let hidden = |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    match part {
        "" => Some("فيه جزء فارغ، أو يبدأ من جذر القرص"),
        "." | ".." => Some("يخرج من مجلد الحزمة"),
        p if p.chars().any(|c| c.is_control() || hidden(c)) => Some("فيه محرف خفي"),
        p if p.contains(['\\', ':', '<', '>', '"', '|', '?', '*']) => {
            Some("فيه محرف لا يُقبل في أسماء الملفات")
        }
        p if p.ends_with(['.', ' ']) => Some("ينتهي بنقطة أو فراغ"),
        p if p.len() > 255 => Some("أطول من اللازم"),
        p if device(p) => Some("اسم يحجزه ويندوز"),
        _ => None,
    }
}

impl Tree {
    pub fn add(&mut self, path: &str, bytes: Vec<u8>) -> Res<()> {
        let shown = clean(path);
        let fail = |why: &str| {
            Box::new(
                refused(format!("في الحزمة ملف لا يُقبل: «{shown}»"))
                    .note(format!("السبب: {why}"))
                    .help("لم يُكتب شيء من الحزمة. أبلغ صاحبها"),
            )
        };
        let path: String = path.nfc().collect();
        let parts: Vec<&str> = path.split('/').collect();
        if let Some(why) = parts.iter().find_map(|p| bad_part(p)) {
            return Err(fail(why));
        }
        if parts.len() > DEEPEST || path.len() > 1024 {
            return Err(fail("مجلدات متداخلة أكثر من اللازم"));
        }
        if bytes.len() > MOST_IN_FILE {
            return Err(fail("أكبر من ١٦ ميجابايت"));
        }
        self.bytes += bytes.len();
        if self.bytes > MOST_BYTES || self.files.len() >= MOST_FILES {
            return Err(Box::new(too_big()));
        }
        // كل مجلد في الطريق، ثم الملف نفسه.
        for i in 1..=parts.len() {
            let here = parts[..i].join("/");
            let is_file = i == parts.len();
            let same = self.seen.entry(here.to_lowercase());
            let first = same.or_insert_with(|| (here.clone(), is_file));
            if (is_file && self.files.contains_key(&path)) || *first != (here, is_file) {
                return Err(fail("يشبه اسم ملف أو مجلد آخر في الحزمة"));
            }
        }
        self.files.insert(path, bytes);
        Ok(())
    }

    /// بصمة المحتوى: لا تتبع وقتاً ولا ترتيباً ولا ضغطاً، فالحزمة نفسها من أي مصدر لها بصمة واحدة.
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        for (path, bytes) in &self.files {
            h.update((path.len() as u64).to_le_bytes());
            h.update(path);
            h.update((bytes.len() as u64).to_le_bytes());
            h.update(bytes);
        }
        let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        format!("sha256:{hex}")
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, usize)> {
        self.files.iter().map(|(p, b)| (p.as_str(), b.len()))
    }

    /// مجلد على الجهاز. الرابط الرمزي مرفوض: قد يدخل إلى الحزمة ملفاً من خارجها.
    pub fn from_dir(dir: &Path) -> Res<Tree> {
        fn walk(dir: &Path, prefix: &str, tree: &mut Tree) -> Res<()> {
            let failed = |e: std::io::Error| {
                Box::new(
                    error(
                        ErrorCode::PACKAGE_NOT_FOUND,
                        format!("تعذرت قراءة «{}»", dir.display()),
                    )
                    .note(format!("السبب من نظام التشغيل: {e}")),
                )
            };
            for e in fs::read_dir(dir).map_err(failed)? {
                let e = e.map_err(failed)?;
                let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                    return Err(Box::new(refused(format!(
                        "في «{}» ملف اسمه ليس نصاً صحيحاً",
                        dir.display()
                    ))));
                };
                if left_out(&name) {
                    continue;
                }
                let kind = e.file_type().map_err(failed)?;
                let full = format!("{prefix}{name}");
                if kind.is_symlink() {
                    return Err(Box::new(link(&full)));
                }
                if kind.is_dir() {
                    if prefix.split('/').count() > DEEPEST {
                        return Err(Box::new(too_big()));
                    }
                    walk(&e.path(), &format!("{full}/"), tree)?;
                } else if kind.is_file() {
                    let size = e.metadata().map_err(failed)?.len() as usize;
                    // ملف ضخم يُرفض قبل أن نقرأه.
                    let bytes = match size > MOST_IN_FILE {
                        true => vec![0; MOST_IN_FILE + 1],
                        false => fs::read(e.path()).map_err(failed)?,
                    };
                    tree.add(&full, bytes)?;
                }
            }
            Ok(())
        }
        let mut tree = Tree::default();
        walk(dir, "", &mut tree)?;
        Ok(tree)
    }

    pub fn from_zip(bytes: &[u8]) -> Res<Tree> {
        let damaged = || {
            Box::new(refused("أرشيف الحزمة تالف".into()).help("أعد المحاولة، فربما انقطع التنزيل"))
        };
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| damaged())?;
        if z.len() > MOST_FILES {
            return Err(Box::new(too_big()));
        }
        let mut tree = Tree::default();
        for i in 0..z.len() {
            let f = z.by_index(i).map_err(|_| damaged())?;
            let name = f.name().map_err(|_| damaged())?.into_owned();
            if f.is_symlink() {
                return Err(Box::new(link(&name)));
            }
            if name.split('/').any(left_out) && !name.split('/').any(|p| p == "..") {
                return Err(Box::new(
                    refused(format!("في الأرشيف ملف مخفي: «{}»", clean(&name)))
                        .help("لم يُكتب شيء من الحزمة. أبلغ صاحبها"),
                ));
            }
            if f.is_dir() {
                continue;
            }
            // الحجم المكتوب في الأرشيف قد يكذب، فنعدّ ما يُفك فعلاً.
            let mut out = vec![];
            f.take(MOST_IN_FILE as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| damaged())?;
            tree.add(&name, out)?;
        }
        Ok(tree)
    }

    /// الأرشيف نفسه للملفات نفسها دائماً: بلا أوقات.
    pub fn to_zip(&self) -> Res<Vec<u8>> {
        let failed = |e: &dyn std::fmt::Display| Box::new(refused(format!("تعذر الضغط: {e}")));
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (path, bytes) in &self.files {
            z.start_file(path.as_str(), SimpleFileOptions::default())
                .map_err(|e| failed(&e))?;
            z.write_all(bytes).map_err(|e| failed(&e))?;
        }
        Ok(z.finish().map_err(|e| failed(&e))?.into_inner())
    }

    /// يكتب في مجلد جديد بجانب `to` ثم يسمّيه، فلا يُرى ناقصاً أبداً.
    pub fn write(&self, to: &Path) -> std::io::Result<()> {
        let parent = to.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let stamp = dad_host::seed();
        let new = parent.join(format!(".new-{}-{stamp:x}", std::process::id()));
        let made = (|| {
            for (path, bytes) in &self.files {
                let p = new.join(path);
                fs::create_dir_all(p.parent().unwrap_or(&new))?;
                fs::write(&p, bytes)?;
            }
            if fs::present(to) {
                fs::remove_dir_all(to)?;
            }
            fs::rename(&new, to)
        })();
        if made.is_err() {
            let _ = fs::remove_dir_all(&new);
        }
        made
    }

    /// `ضاد.toml` الذي فيها، بعد التأكد أن فيها ما يُستورد.
    pub fn manifest(&self, whose: &str) -> Res<(Manifest, String, dad_project::Version)> {
        let at = |d: Diagnostic| Box::new(d.note(format!("في الحزمة: {whose}")));
        let wanted = normalize_ident(MANIFEST);
        let found = self
            .files
            .iter()
            .find(|(p, _)| normalize_ident(p) == wanted);
        let Some((_, bytes)) = found else {
            return Err(at(error(
                ErrorCode::PACKAGE_REFUSED,
                format!("ليس فيها ملف {MANIFEST}، فليست حزمة"),
            )
            .help("تأكد من المجلد أو العنوان")));
        };
        let text = String::from_utf8_lossy(bytes);
        // مكان الخطأ في ملف ليس عند المستخدم لا يفيده، والرسالة تكفي.
        let m = Manifest::read(&text, FileId(0)).map_err(|d| {
            let mut d = d;
            d.labels.clear();
            at(*d)
        })?;
        let (Some(name), Some(version)) = (m.name.clone(), m.version.clone()) else {
            return Err(at(error(
                ErrorCode::MANIFEST_VALUE,
                "ضاد.toml فيها بلا اسم أو بلا إصدار",
            )
            .help("اكتب في قسم [حزمة]: الاسم والإصدار")));
        };
        let module = normalize_ident(&name);
        let importable = |p: &str| {
            let p = normalize_ident(p);
            p == format!("{module}.dad")
                || p == format!("{module}/{}.dad", normalize_ident("__وحدة__"))
        };
        if !self.files.keys().any(|p| importable(p)) {
            return Err(at(refused(format!(
                "ليس فيها ما يُستورد: لا يوجد {name}.dad ولا {name}/__وحدة__.dad"
            ))
            .help("اسم الوحدة مثل اسم الحزمة، ليعرف من يستوردها ماذا يكتب")));
        }
        Ok((m, name, version))
    }

    /// تتأكد أنها الحزمة المطلوبة، لا غيرها.
    pub fn is_named(name: &str, wanted: &str, whose: &str) -> Res<()> {
        if name_key(name) == name_key(wanted) {
            return Ok(());
        }
        Err(Box::new(
            refused(format!(
                "طلبت «{wanted}»، والموجود هناك حزمة اسمها «{name}»"
            ))
            .note(format!("في الحزمة: {whose}"))
            .help(format!("اكتب في {MANIFEST} اسمها كما هو: {name}")),
        ))
    }
}

pub fn link(path: &str) -> Diagnostic {
    refused(format!("في الحزمة رابط رمزي: «{}»", clean(path)))
        .note("الرابط قد يشير إلى ملف خارج الحزمة")
        .help("ضع الملف نفسه بدل الرابط")
}

pub fn too_big() -> Diagnostic {
    refused("الحزمة أكبر من اللازم".into())
        .note("الحد ٦٤ ميجابايت و١٠ آلاف ملف، و١٦ ميجابايت للملف الواحد")
        .help("البيانات الكبيرة تُنزَّل وحدها، ولا توضع في الحزمة")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> Res<Tree> {
        let mut t = Tree::default();
        for (p, b) in files {
            t.add(p, b.as_bytes().to_vec())?;
        }
        Ok(t)
    }

    #[test]
    fn unsafe_paths_are_refused() {
        for bad in [
            "../أ",
            "أ/../../ب",
            "/etc/passwd",
            "أ//ب",
            "./أ",
            "C:/أ",
            "أ\\ب",
            "أ/CON",
            "nul.txt",
            "com1",
            "أ.",
            "أ ",
            "أ\u{202e}ب",
            "أ\nب",
            "",
        ] {
            assert!(tree(&[(bad, "س")]).is_err(), "{bad:?}");
        }
        let deep = "أ/".repeat(30) + "ب";
        assert!(tree(&[(&deep, "")]).is_err());
        assert!(tree(&[("أ/ب.dad", "س"), ("console.dad", "ص")]).is_ok());
    }

    #[test]
    fn names_that_meet_on_other_systems_are_refused() {
        for pair in [
            ["A.dad", "a.dad"],
            ["أ/A/ب", "أ/a/ج"],
            ["أ", "أ/ب"],
            ["أ/ب", "أ"],
            ["ب", "ب"],
        ] {
            let files = pair.map(|p| (p, ""));
            assert!(tree(&files).is_err(), "{pair:?}");
        }
        // «آ» حرف واحد أو حرفان: الملف نفسه.
        assert!(tree(&[("\u{0622}", ""), ("\u{0627}\u{0653}", "")]).is_err());
    }

    #[test]
    fn hash_follows_content_only() {
        let a = tree(&[("أ", "١"), ("ب", "٢")]).unwrap();
        let b = tree(&[("ب", "٢"), ("أ", "١")]).unwrap();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(
            Tree::from_zip(&a.to_zip().unwrap()).unwrap().hash(),
            a.hash()
        );
        assert_eq!(a.to_zip().unwrap(), b.to_zip().unwrap());
        for other in [
            tree(&[("أ", "١٢"), ("ب", "")]),
            tree(&[("أ", "١")]),
            tree(&[("أب", "١"), ("ج", "٢")]),
        ] {
            assert_ne!(other.unwrap().hash(), a.hash());
        }
    }

    fn zipped(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        z.start_file(name, SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn hostile_archives() {
        for name in ["../خارج", "/tmp/خارج", ".git/hooks/post-checkout", "أ/.env"] {
            assert!(Tree::from_zip(&zipped(name, b"x")).is_err(), "{name}");
        }
        // قنبلة: ١٧ ميجابايت من الأصفار في بضعة كيلوبايت.
        let bomb = zipped("كبير", &vec![0; 17 << 20]);
        assert!(bomb.len() < 100_000 && Tree::from_zip(&bomb).is_err());
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        z.add_symlink("رابط", "/etc/passwd", SimpleFileOptions::default())
            .unwrap();
        let z = z.finish().unwrap().into_inner();
        let why = Tree::from_zip(&z).unwrap_err();
        assert!(why.message.contains("رابط رمزي"), "{}", why.message);
        assert!(Tree::from_zip(b"PK").is_err());
    }
}
