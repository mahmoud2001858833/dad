//! `dad install`: من `ضاد.toml` و`ضاد.lock` إلى حزم على القرص.
//!
//! القفل يُحترم ما دام يناسب `ضاد.toml`. وإن لم يناسبه نحل من جديد ونُبقي منه ما أمكن.

use crate::git::Repo;
use crate::project::{write, Project};
use crate::registry::{Offer, Registry};
use crate::solve::{range, solve, Conflict, Failure, Known, Question};
use crate::tree::Tree;
use crate::{error, pip, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_host::fs;
use dad_project::{
    cache, name_key, package_dir, Dep, From, GitRef, Lock, Locked, Manifest, Source, Version,
    VersionReq, LOCK, MANIFEST,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Mode {
    /// لا يتغير القفل: إن لم يناسب `ضاد.toml` فهذا خطأ. لأجهزة الفحص الآلي.
    pub locked: bool,
    /// ما نبحث عن أحدث منه: `None` لا شيء، وقائمة فارغة كل شيء.
    pub update: Option<Vec<String>>,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Added(String, Version),
    Removed(String, Version),
    Moved(String, Version, Version),
    /// الإصدار نفسه بمحتوى آخر: مجلد عُدّل، أو إيداع أحدث.
    Edited(String, Version),
}

pub struct Report {
    pub changes: Vec<Change>,
    pub packages: usize,
    pub python: usize,
}

/// حزمة من مجلد أو git: نقرؤها قبل الحل لأن رقمها فيها.
struct Fixed {
    name: String,
    version: Version,
    from: Source,
    tree: Tree,
    manifest: Manifest,
}

struct Work<'a> {
    root: &'a Path,
    cache: PathBuf,
    old: Lock,
    mode: &'a Mode,
    /// بترتيب مفاتيحها.
    fixed: BTreeMap<String, Fixed>,
    /// المستودع الذي حدده المستخدم. لا نسأل عنه حتى نحتاجه.
    registry: RefCell<Option<std::rc::Rc<Registry>>>,
}

fn unwritable(e: &std::io::Error, to: &Path) -> Box<Diagnostic> {
    Box::new(
        error(
            ErrorCode::PROJECT_STATE,
            format!("تعذرت الكتابة في الذاكرة المؤقتة «{}»", to.display()),
        )
        .note(format!("السبب من نظام التشغيل: {e}"))
        .help("لمكان آخر ضع مساره في متغير البيئة DAD_HOME"),
    )
}

fn mismatch(p: &Locked) -> Diagnostic {
    error(
        ErrorCode::HASH_MISMATCH,
        format!("محتوى «{} {}» ليس ما في ملف القفل", p.name, p.version),
    )
    .note("تغيّر ما في المصدر بعد كتابة القفل، ولم يُثبَّت منه شيء")
    .help(format!(
        "إن كنت تتوقع هذا التغيير: dad update {}. وإلا فاسأل صاحب الحزمة قبل أن تستعملها",
        p.name
    ))
}

impl Work<'_> {
    fn updating(&self, name: &str) -> bool {
        match &self.mode.update {
            None => false,
            Some(all) => all.is_empty() || all.iter().any(|n| name_key(n) == name_key(name)),
        }
    }

    fn registry(&self) -> Res<std::rc::Rc<Registry>> {
        if let Some(r) = &*self.registry.borrow() {
            return Ok(r.clone());
        }
        let made = std::rc::Rc::new(Registry::chosen()?);
        *self.registry.borrow_mut() = Some(made.clone());
        Ok(made)
    }

    /// يقرأ كل حزمة من مجلد أو git، وما تطلبه هي من مثلها.
    fn gather(&mut self, own: &Manifest) -> Res<()> {
        let own_key = own.name.as_deref().map(name_key);
        let first = own.deps.iter().chain(&own.dev);
        // الاعتمادية، ومن طلبها، ومجلده نسبة إلى المشروع. من git لا مجلد له.
        let mut open: Vec<(Dep, Option<String>, Option<PathBuf>)> = first
            .map(|d| (d.clone(), None, Some(PathBuf::new())))
            .collect();
        while let Some((dep, asker, base)) = open.pop() {
            let key = name_key(&dep.name);
            if own_key.as_ref() == Some(&key) {
                let d = error(
                    ErrorCode::MANIFEST_VALUE,
                    format!("«{}» اسم المشروع نفسه، فلا يكون من اعتمادياته", dep.name),
                );
                return Err(Box::new(
                    match &asker {
                        None => d.label(dep.span, "هنا"),
                        Some(a) => d.note(format!("طلبتها الحزمة «{a}»")),
                    }
                    .help("غيّر اسم المشروع في ضاد.toml"),
                ));
            }
            let from = match &dep.from {
                From::Registry(_) => continue,
                From::Path(p) => match &base {
                    Some(base) => Source::Path(slashes(&tidy(&base.join(p)))),
                    None => {
                        let who = asker.as_deref().unwrap_or("");
                        return Err(Box::new(
                            error(
                                ErrorCode::PACKAGE_REFUSED,
                                format!("«{who}» تطلب «{}» من مجلد على جهاز صاحبها", dep.name),
                            )
                            .help("ما يُنشر أو يؤخذ من git لا يطلب مجلداً محلياً. أبلغ صاحبها"),
                        ));
                    }
                },
                From::Git { url, at } => Source::Git {
                    url: url.clone(),
                    at: at.clone(),
                    commit: String::new(),
                },
            };
            if let Some(had) = self.fixed.get(&key) {
                if !same_place(&had.from, &from) {
                    return Err(Box::new(two_places(&dep.name, &had.from, &from)));
                }
                continue;
            }
            let made = self.fetch_fixed(&dep, from).map_err(|d| match &asker {
                None => Box::new(d.label(dep.span, "هذه الاعتمادية")),
                Some(a) => Box::new(d.note(format!("طلبتها الحزمة «{a}»"))),
            })?;
            let base = match &made.from {
                Source::Path(p) => Some(PathBuf::from(p)),
                _ => None,
            };
            for d in &made.manifest.deps {
                open.push((d.clone(), Some(made.name.clone()), base.clone()));
            }
            self.fixed.insert(key, made);
        }
        Ok(())
    }

    fn fetch_fixed(&self, dep: &Dep, from: Source) -> Res<Fixed> {
        let (from, tree, whose) = match from {
            Source::Path(p) => {
                let dir = self.root.join(&p);
                if !fs::is_dir(&dir) {
                    return Err(Box::new(
                        error(
                            ErrorCode::PACKAGE_NOT_FOUND,
                            format!("لا يوجد مجلد «{p}» للحزمة «{}»", dep.name),
                        )
                        .help("المسار نسبة إلى المجلد الذي فيه ضاد.toml"),
                    ));
                }
                let whose = p.clone();
                (Source::Path(p), Tree::from_dir(&dir)?, whose)
            }
            Source::Git { url, at, .. } => {
                let repo = Repo::open(&self.cache, &url)?;
                let kept = self.old.get(&dep.name).and_then(|p| match &p.from {
                    Source::Git {
                        url: u,
                        at: a,
                        commit,
                    } if *u == url && *a == at => Some(commit.clone()),
                    _ => None,
                });
                let commit = match kept.filter(|_| !self.updating(&dep.name)) {
                    Some(c) => c,
                    None => repo.latest(at.as_ref())?,
                };
                let tree = repo.tree(&commit)?;
                let whose = url.clone();
                (Source::Git { url, at, commit }, tree, whose)
            }
            // لا يصل إلى هنا.
            Source::Registry(url) => (Source::Registry(url.clone()), Tree::default(), url),
        };
        let (manifest, name, version) = tree.manifest(&whose)?;
        Tree::is_named(&name, &dep.name, &whose)?;
        Ok(Fixed {
            name,
            version,
            from,
            tree,
            manifest,
        })
    }

    fn known(&self, key: &str) -> Res<Known> {
        if let Some(f) = self.fixed.get(key) {
            return Ok(Known {
                name: f.name.clone(),
                fixed: true,
                offers: vec![Offer {
                    version: f.version.clone(),
                    hash: String::new(),
                    deps: wanted(&f.manifest.deps),
                    yanked: false,
                    dad: f.manifest.dad.clone(),
                }],
            });
        }
        let l = self.registry()?.listing(key)?;
        Ok(Known {
            name: l.name.clone(),
            offers: l.offers.clone(),
            fixed: false,
        })
    }

    fn solve(&mut self, project: &Project) -> Res<Lock> {
        let m = &project.manifest;
        self.gather(m)?;
        let all: Vec<Dep> = m.deps.iter().chain(&m.dev).cloned().collect();
        let wants = wanted(&all);
        let wants = wants.into_iter().map(|(n, r)| (name_key(&n), r)).collect();
        let kept = self.old.packages.iter().filter(|p| !self.updating(&p.name));
        let look = |key: &str| self.known(key);
        let made = solve(&Question {
            look: &look,
            wants,
            keep: kept
                .map(|p| (name_key(&p.name), p.version.clone()))
                .collect(),
            key: name_key,
            dad: Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0)),
        });
        let chosen = made.map_err(|f| match f {
            Failure::Other(d) => d,
            Failure::Conflict(c) => Box::new(conflict(&c, &all)),
        })?;
        let mut lock = Lock {
            packages: vec![],
            python: self.old.python.clone(),
        };
        for (key, version) in chosen {
            let locked = match self.fixed.get(&key) {
                Some(f) => Locked {
                    name: f.name.clone(),
                    version,
                    from: f.from.clone(),
                    hash: f.tree.hash(),
                    deps: names(&f.manifest.deps),
                    python: python(&f.manifest),
                },
                None => {
                    let r = self.registry()?;
                    let l = r.listing(&key)?;
                    let offer = l.offers.iter().find(|o| o.version == version);
                    let offer = offer.cloned().ok_or_else(|| {
                        Box::new(error(ErrorCode::PACKAGE_NOT_FOUND, format!("لا يوجد {key}")))
                    })?;
                    let mut p = Locked {
                        name: l.name.clone(),
                        version,
                        from: Source::Registry(r.base.clone()),
                        hash: offer.hash.clone(),
                        deps: offer.deps.iter().map(|(n, _)| n.clone()).collect(),
                        python: vec![],
                    };
                    // محتوى تغيّر تحت الرقم نفسه يظهر هنا، لا بعد شهر.
                    let before = self.old.get(&p.name);
                    if let Some(b) = before.filter(|b| b.version == p.version && b.from == p.from) {
                        if b.hash != p.hash {
                            return Err(Box::new(mismatch(b)));
                        }
                    }
                    let m = self.place(&p)?.ok_or_else(|| Box::new(mismatch(&p)))?;
                    let mut told: Vec<_> = wanted(&m.deps);
                    let mut listed = offer.deps.clone();
                    told.sort_by(|a, b| a.0.cmp(&b.0));
                    listed.sort_by(|a, b| a.0.cmp(&b.0));
                    if told != listed {
                        return Err(Box::new(
                            error(
                                ErrorCode::PACKAGE_REFUSED,
                                format!("فهرس المستودع لا يطابق ما في «{} {}»", p.name, p.version),
                            )
                            .help("أبلغ صاحب المستودع"),
                        ));
                    }
                    p.python = python(&m);
                    p
                }
            };
            lock.packages.push(locked);
        }
        lock.packages.sort_by_key(|p| name_key(&p.name));
        Ok(lock)
    }

    /// هل يناسب القفل ما في `ضاد.toml` والمجلدات المحلية الآن؟
    fn fits(&self, m: &Manifest) -> bool {
        let mut reached: Vec<&str> = vec![];
        let own = m.deps.iter().chain(&m.dev);
        for d in own {
            let Some(p) = self.old.get(&d.name) else {
                return false;
            };
            let ok = match (&d.from, &p.from) {
                (From::Registry(r), _) => range(r).contains(&p.version),
                (From::Path(a), Source::Path(b)) => slashes(&tidy(Path::new(a))) == *b,
                (From::Git { url, at }, Source::Git { url: u, at: a, .. }) => url == u && at == a,
                _ => false,
            };
            if !ok {
                return false;
            }
            reached.push(&p.name);
        }
        let mut i = 0;
        while i < reached.len() {
            let Some(p) = self.old.get(reached[i]) else {
                return false;
            };
            if let Source::Path(path) = &p.from {
                // المجلد المحلي يتغير متى شاء صاحبه.
                let now = Tree::from_dir(&self.root.join(path)).map(|t| t.hash());
                if now.ok().as_ref() != Some(&p.hash) {
                    return false;
                }
            }
            for d in &p.deps {
                if !reached.iter().any(|r| name_key(r) == name_key(d)) {
                    reached.push(d);
                }
            }
            i += 1;
        }
        reached.len() == self.old.packages.len()
    }

    /// يضع حزمة في الذاكرة المؤقتة إن لم تكن فيها سليمة. `None` إن خالف المحتوى بصمته.
    fn place(&self, p: &Locked) -> Res<Option<Manifest>> {
        let Some(dir) = package_dir(self.root, p) else {
            // بصمة من فهرس خارجي، وشكلها غير صحيح.
            return Ok(None);
        };
        let read = |t: &Tree| t.manifest(&p.name);
        if let (Source::Path(_), _) | (_, true) = (&p.from, fs::is_dir(&dir)) {
            // ما في الذاكرة المؤقتة قد يكون عُدّل أو نقص منه شيء.
            if let Ok(t) = Tree::from_dir(&dir) {
                if t.hash() == p.hash {
                    return read(&t).map(|m| Some(m.0));
                }
            }
        }
        let tree = match &p.from {
            Source::Path(_) => return Ok(None),
            Source::Git { url, commit, .. } => Repo::open(&self.cache, url)?.tree(commit)?,
            Source::Registry(url) => {
                let r = match &*self.registry.borrow() {
                    Some(r) if r.base == *url => Some(r.clone()),
                    _ => None,
                };
                let r = match r {
                    Some(r) => r,
                    None => std::rc::Rc::new(Registry::at(url)?),
                };
                Tree::from_zip(&r.download(&p.name, &p.version)?)?
            }
        };
        if tree.hash() != p.hash {
            return Ok(None);
        }
        let (m, name, version) = read(&tree)?;
        Tree::is_named(&name, &p.name, &p.name)?;
        if version != p.version {
            return Ok(None);
        }
        tree.write(&dir).map_err(|e| unwritable(&e, &dir))?;
        Ok(Some(m))
    }
}

fn tidy(p: &Path) -> PathBuf {
    dad_project::tidy(p)
}

/// مسار يُكتب في القفل: بـ `/` على كل الأنظمة.
fn slashes(p: &Path) -> String {
    let text = p.to_string_lossy();
    match cfg!(windows) {
        true => text.replace('\\', "/"),
        false => text.into_owned(),
    }
}

fn same_place(a: &Source, b: &Source) -> bool {
    match (a, b) {
        (Source::Path(a), Source::Path(b)) => a == b,
        (Source::Git { url: a, at: x, .. }, Source::Git { url: b, at: y, .. }) => a == b && x == y,
        _ => false,
    }
}

fn two_places(name: &str, a: &Source, b: &Source) -> Diagnostic {
    let show = |s: &Source| match s {
        Source::Path(p) => format!("المجلد {p}"),
        Source::Registry(u) => format!("المستودع {u}"),
        Source::Git { url, at, .. } => match at.as_ref().map(GitRef::parts) {
            Some((kind, v)) => format!("{url} ({kind} {v})"),
            None => url.clone(),
        },
    };
    error(
        ErrorCode::VERSION_CONFLICT,
        format!("الحزمة «{name}» مطلوبة من مكانين مختلفين"),
    )
    .note(format!("الأول: {}", show(a)))
    .note(format!("الثاني: {}", show(b)))
    .help("في المشروع كله نسخة واحدة من كل حزمة، فاجعل من يطلبها يتفقون على مكان واحد")
}

fn wanted(deps: &[Dep]) -> Vec<(String, VersionReq)> {
    let one = |d: &Dep| match &d.from {
        From::Registry(r) => (d.name.clone(), r.clone()),
        _ => (d.name.clone(), VersionReq::STAR),
    };
    deps.iter().map(one).collect()
}

fn names(deps: &[Dep]) -> Vec<String> {
    deps.iter().map(|d| d.name.clone()).collect()
}

fn python(m: &Manifest) -> Vec<String> {
    let all = m.python.iter();
    all.map(|p| format!("{}{}", p.name, p.wants)).collect()
}

fn conflict(c: &Conflict, all: &[Dep]) -> Diagnostic {
    let mut d = error(
        ErrorCode::VERSION_CONFLICT,
        "لا توجد إصدارات تناسب كل ما يطلبه المشروع",
    );
    let culprit = c.culprit.as_deref();
    if let Some(dep) = all.iter().find(|d| Some(&*name_key(&d.name)) == culprit) {
        d = d.label(dep.span, "بدأ التعارض من هنا");
    }
    for r in &c.reasons {
        d = d.note(r.clone());
    }
    match &c.help {
        Some(h) => d.help(h.clone()),
        None => d.help("خفف أحد الشروط، أو اطلب من صاحب إحدى الحزم أن يدعم الإصدار الآخر"),
    }
}

fn changes(old: &Lock, new: &Lock) -> Vec<Change> {
    let mut out = vec![];
    for p in &new.packages {
        let (name, v) = (p.name.clone(), p.version.clone());
        match old.get(&p.name) {
            None => out.push(Change::Added(name, v)),
            Some(o) if o.version != p.version => {
                out.push(Change::Moved(name, o.version.clone(), v));
            }
            Some(o) if o.hash != p.hash => out.push(Change::Edited(name, v)),
            Some(_) => {}
        }
    }
    let gone = old.packages.iter().filter(|p| new.get(&p.name).is_none());
    out.extend(gone.map(|p| Change::Removed(p.name.clone(), p.version.clone())));
    out
}

pub fn install(project: &mut Project, mode: &Mode) -> Res<Report> {
    let Some(cache) = cache() else {
        return Err(Box::new(
            error(
                ErrorCode::PROJECT_STATE,
                "لا أعرف أين أضع الحزم: لا يوجد مجلد للمستخدم",
            )
            .help("ضع مساراً في متغير البيئة DAD_HOME"),
        ));
    };
    let old = project.lock.clone().unwrap_or_default();
    for name in mode.update.iter().flatten() {
        if old.get(name).is_none() {
            return Err(Box::new(
                error(
                    ErrorCode::PACKAGE_NOT_FOUND,
                    format!("«{name}» ليست من حزم هذا المشروع"),
                )
                .help("لترى حزمه: dad tree"),
            ));
        }
    }
    let mut work = Work {
        root: &project.root,
        cache,
        old: old.clone(),
        mode,
        fixed: BTreeMap::new(),
        registry: RefCell::new(None),
    };
    let fits = mode.update.is_none() && work.fits(&project.manifest);
    let lock = if fits {
        old.clone()
    } else if mode.locked {
        return Err(Box::new(
            error(
                ErrorCode::PROJECT_STATE,
                format!("{LOCK} لا يناسب {MANIFEST}، ومع --locked لا نغيّره"),
            )
            .help("شغّل على جهازك: dad install، ثم أضف ضاد.lock إلى git"),
        ));
    } else {
        work.solve(project)?
    };
    for p in &lock.packages {
        if let (None, Source::Git { .. } | Source::Registry(_)) = (work.place(p)?, &p.from) {
            return Err(Box::new(mismatch(p)));
        }
    }
    let mut lock = lock;
    let wants = python_wants(&project.manifest, &lock);
    lock.python = pip::install(&project.root, &wants, &lock.python, mode)?;
    let report = Report {
        changes: changes(&old, &lock),
        packages: lock.packages.len(),
        python: lock.python.len(),
    };
    if project.lock.as_ref() != Some(&lock) && !(project.lock.is_none() && lock == Lock::default())
    {
        write(&project.root.join(LOCK), &lock.write())?;
    }
    project.lock = Some(lock);
    Ok(report)
}

/// ما يطلبه المشروع وكل حزمه من بايثون.
fn python_wants(m: &Manifest, lock: &Lock) -> Vec<String> {
    let mut all = python(m);
    all.extend(lock.packages.iter().flat_map(|p| p.python.clone()));
    all.sort();
    all.dedup();
    all
}

/// شجرة الاعتماديات. ما ظهر من قبل لا تُعاد فروعه.
pub fn print_tree(project: &Project) -> Res<String> {
    let m = &project.manifest;
    let mut out = match (&m.name, &m.version) {
        (Some(n), Some(v)) => format!("{n} {v}\n"),
        (Some(n), None) => format!("{n}\n"),
        _ => "المشروع\n".to_owned(),
    };
    let lock = project.lock.clone().unwrap_or_default();
    fn walk(
        lock: &Lock,
        name: &str,
        depth: usize,
        seen: &mut HashMap<String, ()>,
        out: &mut String,
    ) {
        let pad = "  ".repeat(depth);
        let Some(p) = lock.get(name) else {
            *out += &format!("{pad}- {name} (لم تُثبَّت)\n");
            return;
        };
        let from = match &p.from {
            Source::Path(p) => format!(" (من المجلد {p})"),
            Source::Git { url, commit, .. } => format!(" (من {url}، الإيداع {})", &commit[..8]),
            Source::Registry(_) => String::new(),
        };
        let again = seen.insert(name_key(name), ()).is_some() && !p.deps.is_empty();
        let mark = if again {
            " (سبق ذكر ما تحتاجه)"
        } else {
            ""
        };
        *out += &format!("{pad}- {} {}{from}{mark}\n", p.name, p.version);
        if !again {
            for d in &p.deps {
                walk(lock, d, depth + 1, seen, out);
            }
        }
    }
    let mut seen = HashMap::new();
    for d in &m.deps {
        walk(&lock, &d.name, 1, &mut seen, &mut out);
    }
    if !m.dev.is_empty() {
        out += "  للتطوير:\n";
        for d in &m.dev {
            walk(&lock, &d.name, 2, &mut seen, &mut out);
        }
    }
    if m.deps.is_empty() && m.dev.is_empty() {
        out += "  بلا اعتماديات\n";
    }
    if !lock.python.is_empty() {
        out += "  من بايثون:\n";
        for (n, v) in &lock.python {
            out += &format!("    - {n} {v}\n");
        }
    }
    Ok(out)
}
