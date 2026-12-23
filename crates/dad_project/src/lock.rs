//! `ضاد.lock`: الإصدار الدقيق لكل حزمة، ومن أين جاءت، وبصمة محتواها. يكتبه `dad install`.

use crate::manifest::{version, GitRef};
use crate::name::{check_name, name_key};
use crate::toml::{parse, quoted, Entry, Item, Node, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::FileId;
use semver::Version;
use std::fmt::Write;

/// يزيد إن تغير الشكل بما لا تفهمه نسخة أقدم من ضاد.
const FORMAT: i64 = 1;

#[derive(Debug, Default, PartialEq, Clone)]
pub struct Lock {
    /// مرتبة بالاسم.
    pub packages: Vec<Locked>,
    /// مكتبات بايثون كلها: الاسم، والإصدار الذي ثُبِّت.
    pub python: Vec<(String, String)>,
}

#[derive(Debug, PartialEq, Clone)]
pub struct Locked {
    pub name: String,
    pub version: Version,
    pub from: Source,
    /// `sha256:` ثم ٦٤ خانة، من أسماء الملفات ومحتواها.
    pub hash: String,
    pub deps: Vec<String>,
    /// ما تطلبه هذه الحزمة من بايثون.
    pub python: Vec<String>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Source {
    /// نسبة إلى مجلد المشروع. يُستعمل في مكانه ولا يُنسخ.
    Path(String),
    Git {
        url: String,
        at: Option<GitRef>,
        commit: String,
    },
    /// عنوان المستودع.
    Registry(String),
}

impl Lock {
    pub fn get(&self, name: &str) -> Option<&Locked> {
        let key = name_key(name);
        self.packages.iter().find(|p| name_key(&p.name) == key)
    }

    pub fn write(&self) -> String {
        let mut out =
            format!("# يكتبه «dad install». لا تعدّله بيدك، وأضفه إلى git.\nنسخة = {FORMAT}\n");
        let list = |all: &[String]| {
            let all: Vec<_> = all.iter().map(|s| quoted(s)).collect();
            format!("[{}]", all.join(", "))
        };
        for p in &self.packages {
            let _ = write!(
                out,
                "\n[[حزمة]]\nالاسم = {}\nالإصدار = {}\n",
                quoted(&p.name),
                quoted(&p.version.to_string())
            );
            let _ = match &p.from {
                Source::Path(path) => writeln!(out, "مسار = {}", quoted(path)),
                Source::Registry(url) => writeln!(out, "مستودع = {}", quoted(url)),
                Source::Git { url, at, commit } => {
                    let _ = writeln!(out, "git = {}", quoted(url));
                    if let Some((kind, value)) = at.as_ref().map(GitRef::parts) {
                        let _ = writeln!(out, "طلب = {}", quoted(&format!("{kind}:{value}")));
                    }
                    writeln!(out, "إيداع = {}", quoted(commit))
                }
            };
            let _ = writeln!(out, "بصمة = {}", quoted(&p.hash));
            if !p.deps.is_empty() {
                let _ = writeln!(out, "اعتماديات = {}", list(&p.deps));
            }
            if !p.python.is_empty() {
                let _ = writeln!(out, "بايثون = {}", list(&p.python));
            }
        }
        if !self.python.is_empty() {
            out += "\n[بايثون]\n";
            for (name, version) in &self.python {
                let _ = writeln!(out, "{name} = {}", quoted(version));
            }
        }
        out
    }

    pub fn read(src: &str, file: FileId) -> Res<Lock> {
        let all = parse(src, file)?;
        let broken = |n: &Node, m: &str| {
            Box::new(
                Diagnostic::error(ErrorCode::MANIFEST_SYNTAX, m)
                    .label(n.span, "هنا")
                    .help("هذا الملف تكتبه ضاد. احذفه ثم شغّل: dad install"),
            )
        };
        let text = |n: &Node| match &n.item {
            Item::Str(s) => Ok(s.clone()),
            _ => Err(broken(n, "ملف القفل فيه قيمة ليست نصاً")),
        };
        let texts = |n: &Node| match &n.item {
            Item::List(all) => all.iter().map(&text).collect::<Res<Vec<_>>>(),
            _ => Err(broken(n, "ملف القفل فيه قيمة ليست قائمة")),
        };
        if let Some(n) = find(&all[0].entries, "نسخة") {
            if !matches!(n.item, Item::Int(FORMAT)) {
                return Err(Box::new(
                    Diagnostic::error(
                        ErrorCode::MANIFEST_SYNTAX,
                        "ملف القفل كتبته نسخة أحدث من ضاد",
                    )
                    .label(n.span, "شكل لا تعرفه هذه النسخة")
                    .help("حدّث ضاد"),
                ));
            }
        }
        let mut lock = Lock::default();
        for s in &all[1..] {
            if s.name == "بايثون" && !s.many {
                for e in &s.entries {
                    lock.python.push((e.key.clone(), text(&e.value)?));
                }
                continue;
            }
            let need = |key: &str| {
                find(&s.entries, key).ok_or_else(|| {
                    Box::new(
                        Diagnostic::error(
                            ErrorCode::MANIFEST_SYNTAX,
                            format!("ملف القفل ينقصه «{key}»"),
                        )
                        .label(s.header, "في هذه الحزمة")
                        .help("احذف الملف ثم شغّل: dad install"),
                    )
                })
            };
            // الاسم والإصدار والبصمة تصير مساراً في الذاكرة المؤقتة، فلا نقبل منها إلا شكلها.
            let (n, v, h) = (need("الاسم")?, need("الإصدار")?, need("بصمة")?);
            let name = text(n)?;
            check_name(&name).map_err(|_| broken(n, "ملف القفل فيه اسم لا يُقبل"))?;
            let version =
                version(&text(v)?).map_err(|_| broken(v, "ملف القفل فيه إصدار غير مفهوم"))?;
            let hash = text(h)?;
            if !hash.strip_prefix("sha256:").is_some_and(|x| hex(x, 64)) {
                return Err(broken(h, "ملف القفل فيه بصمة غير صحيحة"));
            }
            let get = |key| find(&s.entries, key).map(&text).transpose();
            let from = match (get("مسار")?, get("git")?, get("مستودع")?) {
                (Some(p), None, None) => Source::Path(p),
                (None, None, Some(url)) => Source::Registry(url),
                (None, Some(url), None) => {
                    let c = need("إيداع")?;
                    let commit = text(c)?;
                    if !hex(&commit, 40) && !hex(&commit, 64) {
                        return Err(broken(c, "ملف القفل فيه إيداع غير صحيح"));
                    }
                    let at = get("طلب")?.and_then(|t| {
                        let (kind, value) = t.split_once(':')?;
                        GitRef::named(kind, value.to_owned())
                    });
                    Source::Git { url, at, commit }
                }
                _ => return Err(broken(n, "ملف القفل لا يحدد مصدراً واحداً لهذه الحزمة")),
            };
            let list = |key| find(&s.entries, key).map_or(Ok(vec![]), &texts);
            if lock.get(&name).is_some() {
                return Err(broken(n, "حزمة مكتوبة مرتين في ملف القفل"));
            }
            lock.packages.push(Locked {
                name,
                version,
                from,
                hash,
                deps: list("اعتماديات")?,
                python: list("بايثون")?,
            });
        }
        Ok(lock)
    }
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn find<'a>(all: &'a [Entry], key: &str) -> Option<&'a Node> {
    all.iter().find(|e| e.key == key).map(|e| &e.value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Lock {
        let one = |name: &str, from| Locked {
            name: name.into(),
            version: Version::new(1, 2, 3),
            from,
            hash: format!("sha256:{}", "ab".repeat(32)),
            deps: vec!["أدوات".into()],
            python: vec!["numpy>=1.24".into()],
        };
        Lock {
            packages: vec![
                one("أدوات", Source::Path("../أدوات \"٢\"".into())),
                one("ب", Source::Registry("http://127.0.0.1:1/".into())),
                one(
                    "ج",
                    Source::Git {
                        url: "https://example.com/ج".into(),
                        at: Some(GitRef::Branch("تطوير:٢".into())),
                        commit: "0f".repeat(20),
                    },
                ),
            ],
            python: vec![("numpy".into(), "2.1.0".into())],
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let text = sample().write();
        assert_eq!(Lock::read(&text, FileId(0)).unwrap(), sample());
    }

    #[test]
    fn a_forged_lock_cannot_leave_the_cache() {
        let text = sample().write();
        for (from, to) in [
            ("\"ب\"", "\"../../ب\""),
            ("\"1.2.3\"", "\"../1\""),
            ("sha256:ab", "sha256:/."),
            ("0f0f0f", "--x=0f"),
            ("نسخة = 1", "نسخة = 2"),
            ("الاسم = \"ج\"", "الاسم = \"أدوات\""),
        ] {
            let forged = text.replacen(from, to, 1);
            assert_ne!(forged, text, "{from}");
            assert!(Lock::read(&forged, FileId(0)).is_err(), "{to}");
        }
    }
}
