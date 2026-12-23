//! حزم من git، ببرنامج git الذي على الجهاز.
//!
//! لا نستخرج نسخة عمل أبداً: نسخة المستودع في الذاكرة المؤقتة بلا ملفات، ونقرأ محتوى الإيداع كما هو
//! مخزّن (`ls-tree` ثم `cat-file`). فلا خطاف يعمل، ولا مرشّح، ولا وحدة فرعية، ولا رابط رمزي يُكتب.

use crate::tree::{link, too_big, Tree, MOST_BYTES};
use crate::{clean, error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_host::fs;
use dad_project::GitRef;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn failed(url: &str, why: &str) -> Diagnostic {
    let d = error(
        ErrorCode::FETCH_FAILED,
        format!("تعذر الحصول على الحزمة من «{}»", clean(url)),
    );
    match why.trim().is_empty() {
        true => d,
        false => d.note(format!("قال git: {}", clean(why.trim()))),
    }
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(dir);
    // متغيرات تغيّر المستودع الذي نعمل عليه، كما يحدث داخل خطاف.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
    ] {
        c.env_remove(name);
    }
    // لا سؤال عن كلمة سر في منتصف التثبيت.
    c.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    c.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "protocol.allow=never",
    ]);
    for ok in ["https", "ssh", "file"] {
        c.args(["-c", &format!("protocol.{ok}.allow=always")]);
    }
    c.args(["-c", "core.fsmonitor=false", "-c", "gc.auto=0"]);
    c.stdin(Stdio::null());
    c
}

fn run(url: &str, mut c: Command) -> Res<Vec<u8>> {
    let out = c.output().map_err(|e| {
        Box::new(match e.kind() {
            std::io::ErrorKind::NotFound => {
                error(ErrorCode::FETCH_FAILED, "لم أجد برنامج git على هذا الجهاز")
                    .help("ثبّته من git-scm.com، أو استعمل الحزمة من مجلد: { مسار = \"…\" }")
            }
            _ => failed(url, &e.to_string()),
        })
    })?;
    match out.status.success() {
        true => Ok(out.stdout),
        false => Err(Box::new(
            failed(url, &String::from_utf8_lossy(&out.stderr))
                .help("تأكد من العنوان، ومن الاسم بعده، ومن أن لك حق القراءة"),
        )),
    }
}

/// نسخة المستودع على الجهاز.
pub struct Repo {
    dir: PathBuf,
    url: String,
}

impl Repo {
    pub fn open(cache: &Path, url: &str) -> Res<Repo> {
        let hex: String = Sha256::digest(url.as_bytes())
            .iter()
            .take(12)
            .map(|b| format!("{b:02x}"))
            .collect();
        let dir = cache.join("git").join(hex);
        let repo = Repo {
            dir,
            url: url.to_owned(),
        };
        if !fs::is_dir(&repo.dir) {
            fs::create_dir_all(&repo.dir).map_err(|e| Box::new(failed(url, &e.to_string())))?;
            let mut c = git(&repo.dir);
            c.args(["init", "--quiet", "--bare", "--template="]);
            if let Err(e) = run(url, c) {
                let _ = fs::remove_dir_all(&repo.dir);
                return Err(e);
            }
        }
        Ok(repo)
    }

    fn has(&self, commit: &str) -> bool {
        let mut c = git(&self.dir);
        c.args(["cat-file", "-e", &format!("{commit}^{{commit}}")]);
        run(&self.url, c).is_ok()
    }

    fn fetch(&self, what: &[&str]) -> Res<()> {
        let mut c = git(&self.dir);
        c.args([
            "fetch",
            "--quiet",
            "--force",
            "--no-tags",
            "--no-recurse-submodules",
        ]);
        c.args(["--no-write-fetch-head", "--", &self.url])
            .args(what);
        run(&self.url, c).map(|_| ())
    }

    fn resolve(&self, name: &str) -> Res<String> {
        let mut c = git(&self.dir);
        c.args(["rev-parse", "--verify", "--quiet", "--end-of-options"]);
        c.arg(format!("{name}^{{commit}}"));
        let out = run(&self.url, c)?;
        Ok(String::from_utf8_lossy(&out).trim().to_owned())
    }

    /// الإيداع الذي يشير إليه الطلب الآن. يسأل المصدر دائماً.
    pub fn latest(&self, at: Option<&GitRef>) -> Res<String> {
        let to = "refs/dad/wanted";
        match at {
            None => self.fetch(&[&format!("+HEAD:{to}")])?,
            Some(GitRef::Branch(b)) => self.fetch(&[&format!("+refs/heads/{b}:{to}")])?,
            Some(GitRef::Tag(t)) => self.fetch(&[&format!("+refs/tags/{t}:{to}")])?,
            Some(GitRef::Commit(c)) => {
                if !self.has(c) {
                    self.everything()?;
                }
                return self.resolve(c);
            }
        }
        self.resolve(to)
    }

    fn everything(&self) -> Res<()> {
        self.fetch(&[
            "+refs/heads/*:refs/dad/heads/*",
            "+refs/tags/*:refs/dad/tags/*",
        ])
    }

    /// ملفات إيداع. ينزّله إن لم يكن هنا.
    pub fn tree(&self, commit: &str) -> Res<Tree> {
        if !self.has(commit) {
            self.everything()?;
        }
        let mut c = git(&self.dir);
        c.args(["ls-tree", "-r", "-z", "--full-tree", commit]);
        let listed = run(&self.url, c)?;
        let mut wanted = vec![];
        for line in listed.split(|b| *b == 0).filter(|l| !l.is_empty()) {
            let odd = || Box::new(failed(&self.url, "اسم ملف ليس نصاً صحيحاً"));
            let line = std::str::from_utf8(line).map_err(|_| odd())?;
            let (about, path) = line.split_once('\t').ok_or_else(odd)?;
            let mut about = about.split(' ');
            let (mode, _, id) = (about.next(), about.next(), about.next().ok_or_else(odd)?);
            if path.split('/').any(crate::tree::left_out) {
                continue;
            }
            match mode {
                Some("120000") => return Err(Box::new(link(path))),
                Some("160000") => {
                    return Err(Box::new(
                        error(
                            ErrorCode::PACKAGE_REFUSED,
                            format!("في الحزمة وحدة git فرعية: «{}»", clean(path)),
                        )
                        .help("اجعلها اعتمادية في ضاد.toml بدل ذلك"),
                    ))
                }
                _ => wanted.push((path.to_owned(), id.to_owned())),
            }
        }
        self.contents(wanted)
    }

    fn contents(&self, wanted: Vec<(String, String)>) -> Res<Tree> {
        let bad = |e: &str| Box::new(failed(&self.url, e));
        let mut c = git(&self.dir);
        c.args(["cat-file", "--batch"]);
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| bad(&e.to_string()))?;
        let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(bad(""));
        };
        let mut from = BufReader::new(from);
        let mut tree = Tree::default();
        let mut one = |path: &str, id: &str| -> Res<()> {
            let io = |e: std::io::Error| bad(&e.to_string());
            writeln!(to, "{id}").and_then(|()| to.flush()).map_err(io)?;
            let mut head = String::new();
            from.read_line(&mut head).map_err(io)?;
            let size: usize = head
                .rsplit(' ')
                .next()
                .and_then(|n| n.trim().parse().ok())
                .ok_or_else(|| bad("رد غير مفهوم"))?;
            if size > MOST_BYTES {
                return Err(Box::new(too_big()));
            }
            let mut bytes = vec![0; size + 1];
            from.read_exact(&mut bytes).map_err(io)?;
            bytes.pop();
            tree.add(path, bytes)
        };
        let done = wanted.iter().try_for_each(|(path, id)| one(path, id));
        drop(to);
        // خطأ في الوسط يترك git ينتظر.
        if done.is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
        done.map(|()| tree)
    }
}
