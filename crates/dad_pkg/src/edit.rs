//! `dad new` و`dad add` و`dad remove`. التعديل على نص الملف نفسه، فتبقى تعليقات المستخدم وترتيبه.

use crate::git::Repo;
use crate::install::{install, Mode, Report};
use crate::project::{write, Project};
use crate::registry::Registry;
use crate::tree::Tree;
use crate::{error, Res};
use dad_diagnostics::ErrorCode;
use dad_host::fs;
use dad_project::toml::quoted;
use dad_project::{cache, check_name, name_key, requirement, Dep, GitRef, MANIFEST};
use std::path::{Path, PathBuf};

/// اسم من مكتبة ضاد نفسها: ملف المشروع يُستعمل بدلها، فيختلط الأمر على من يستورد.
fn taken(name: &str) -> bool {
    let mut std = dad_loader::STD.iter().map(|(n, _)| dad_loader::std_name(n));
    let mut native = dad_std::MODULES.iter().map(|m| m.name);
    std.any(|n| name_key(&n) == name_key(name)) || native.any(|n| name_key(n) == name_key(name))
}

fn check(name: &str) -> Res<()> {
    let bad = |why: String| {
        let m = format!("«{name}» لا يصلح اسماً لحزمة");
        Box::new(error(ErrorCode::MANIFEST_VALUE, m).note(why))
    };
    check_name(name).map_err(|why| Box::new(bad(why).help("مثال: تحليل_الشعر")))?;
    if taken(name) {
        return Err(bad("في ضاد نفسها وحدة بهذا الاسم".into()));
    }
    Ok(())
}

pub fn create(at: &Path, name: &str) -> Res<PathBuf> {
    check(name)?;
    let dir = at.join(name);
    let failed = |e: std::io::Error| {
        Box::new(
            error(
                ErrorCode::PROJECT_STATE,
                format!("تعذر إنشاء المشروع في «{}»", dir.display()),
            )
            .note(format!("السبب من نظام التشغيل: {e}")),
        )
    };
    if fs::present(&dir) {
        return Err(Box::new(
            error(
                ErrorCode::PROJECT_STATE,
                format!("«{}» موجود من قبل", dir.display()),
            )
            .help("اختر اسماً آخر، أو انتقل إلى مجلد آخر"),
        ));
    }
    let version = env!("CARGO_PKG_VERSION");
    let test = format!("اختبارات/اختبار_{name}.dad");
    let files = [
        (
            MANIFEST,
            format!("[حزمة]\nالاسم = {}\nالإصدار = \"0.1.0\"\nالوصف = \"\"\nالمؤلفون = []\nضاد = \">={version}\"\n\n[اعتماديات]\n", quoted(name)),
        ),
        (
            "الرئيسي.dad",
            format!("استورد {name}\n\nاطبع({name}.تحية(\"العالم\"))\n"),
        ),
        (
            &*format!("{name}.dad"),
            "## جملة ترحيب.\nدالة تحية(الاسم)\n    أرجع \"مرحباً يا {الاسم}\"\nانتهى\n".to_owned(),
        ),
        (
            &*test,
            format!("استورد {name}\n\nدالة اختبار_تحية()\n    أكد {name}.تحية(\"سارة\") == \"مرحباً يا سارة\"\nانتهى\n"),
        ),
        (
            "README.md",
            format!("# {name}\n\nللتشغيل: `dad run`\n\nللاختبار: `dad test`\n"),
        ),
        (".gitignore", ".dad/\n".to_owned()),
    ];
    for (path, text) in &files {
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap_or(&dir)).map_err(failed)?;
        fs::write(&p, text).map_err(failed)?;
    }
    Ok(dir)
}

#[derive(Default)]
pub struct Add {
    /// «اسم» أو «اسم@شرط».
    pub name: Option<String>,
    /// نسبة إلى المجلد الحالي.
    pub path: Option<PathBuf>,
    pub git: Option<String>,
    pub at: Option<GitRef>,
    pub dev: bool,
}

/// يرجع اسم ما أضيف.
pub fn add(project: &mut Project, what: Add) -> Res<(String, Report)> {
    let (mut name, wants) = match what
        .name
        .as_deref()
        .map(|n| n.split_once('@').unwrap_or((n, "")))
    {
        Some((n, r)) => (
            Some(n.to_owned()),
            Some(r.to_owned()).filter(|r| !r.is_empty()),
        ),
        None => (None, None),
    };
    let from_place = what.path.is_some() || what.git.is_some();
    if wants.is_some() && from_place {
        return Err(Box::new(
            error(ErrorCode::MANIFEST_VALUE, "الإصدار بعد @ للمستودع فقط")
                .help("من المجلد أو git نأخذ ما فيهما. ولإيداع محدد: --tag أو --commit"),
        ));
    }
    let value = if let Some(path) = &what.path {
        if name.is_none() {
            let tree = Tree::from_dir(path)?;
            name = Some(tree.manifest(&path.display().to_string())?.1);
        }
        format!("{{ مسار = {} }}", quoted(&relative(&project.root, path)))
    } else if let Some(url) = &what.git {
        let url = local_url(url);
        if name.is_none() {
            // العنوان لم يمر من قارئ ضاد.toml بعد، وهو الذي يفحصه.
            let probe = format!("[اعتماديات]\nس = {{ git = {} }}\n", quoted(&url));
            dad_project::Manifest::read(&probe, dad_span::FileId(0)).map_err(|mut d| {
                d.labels.clear();
                d.message = format!("عنوان git لا يُقبل: «{}»", crate::clean(&url));
                d.help("نقبل https://… وssh://… بلا كلمة سر")
            })?;
            let root = cache().unwrap_or_else(|| project.root.join(".dad"));
            let repo = Repo::open(&root, &url)?;
            let tree = repo.tree(&repo.latest(what.at.as_ref())?)?;
            name = Some(tree.manifest(&url)?.1);
        }
        match what.at.as_ref().map(GitRef::parts) {
            Some((kind, v)) => {
                format!("{{ git = {}, {kind} = {} }}", quoted(&url), quoted(v))
            }
            None => format!("{{ git = {} }}", quoted(&url)),
        }
    } else {
        let Some(name) = &name else {
            return Err(Box::new(
                error(ErrorCode::MANIFEST_VALUE, "أي حزمة نضيف؟")
                    .help("مثال: dad add عروض، أو dad add --path ../أدوات"),
            ));
        };
        check(name)?;
        match wants {
            Some(r) => {
                requirement(&r).map_err(|help| {
                    let m = format!("شرط الإصدار «{r}» غير مفهوم");
                    Box::new(error(ErrorCode::MANIFEST_VALUE, m).help(help))
                })?;
                quoted(&r)
            }
            None => {
                let l = Registry::chosen()?.listing(name)?;
                let open = || l.offers.iter().rev().filter(|o| !o.yanked);
                let best = open().find(|o| o.version.pre.is_empty()).or(open().next());
                let Some(best) = best else {
                    let m = format!("«{name}» ليس لها إصدار منشور");
                    return Err(Box::new(error(ErrorCode::PACKAGE_NOT_FOUND, m)));
                };
                quoted(&format!("^{}", best.version))
            }
        }
    };
    let name = name.unwrap_or_default();
    check(&name)?;
    let src = with_line(project, &name, &format!("{name} = {value}"), what.dev);
    change(project, src).map(|r| (name, r))
}

pub fn remove(project: &mut Project, names: &[String]) -> Res<Report> {
    let mut src = project.source().to_owned();
    let mut spans = vec![];
    for name in names {
        let Some(d) = find(project, name) else {
            return Err(Box::new(
                error(
                    ErrorCode::PACKAGE_NOT_FOUND,
                    format!("«{name}» ليست في {MANIFEST}"),
                )
                .help("لترى حزم المشروع: dad tree"),
            ));
        };
        spans.push(line_of(&src, d.span.start as usize, d.span.end as usize));
    }
    spans.sort_by_key(|r| std::cmp::Reverse(r.start));
    spans.dedup();
    for r in spans {
        src.replace_range(r, "");
    }
    change(project, src)
}

/// يثبّت بالنص الجديد أولاً، ولا يكتبه إلا إن نجح.
fn change(project: &mut Project, src: String) -> Res<Report> {
    project.try_source(src)?;
    let report = install(project, &Mode::default())?;
    write(&project.root.join(MANIFEST), project.source())?;
    Ok(report)
}

fn find<'a>(project: &'a Project, name: &str) -> Option<&'a Dep> {
    let m = &project.manifest;
    let mut all = m.deps.iter().chain(&m.dev);
    all.find(|d| name_key(&d.name) == name_key(name))
}

/// من أول سطر القيمة إلى آخر سطرها، مع نهاية السطر.
fn line_of(src: &str, start: usize, end: usize) -> std::ops::Range<usize> {
    let from = src[..start].rfind('\n').map_or(0, |i| i + 1);
    let to = src[end..].find('\n').map_or(src.len(), |i| end + i + 1);
    from..to
}

fn with_line(project: &Project, name: &str, line: &str, dev: bool) -> String {
    let m = &project.manifest;
    let mut src = project.source().to_owned();
    if let Some(old) = find(project, name) {
        src.replace_range(old.span.start as usize..old.span.end as usize, line);
        return src;
    }
    let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let (all, header, title) = match dev {
        true => (&m.dev, m.dev_at, "اعتماديات_التطوير"),
        false => (&m.deps, m.deps_at, "اعتماديات"),
    };
    let after = all.last().map(|d| d.span).or(header);
    match after {
        Some(s) => {
            let at = line_of(&src, s.start as usize, s.end as usize).end;
            let lead = if src[..at].ends_with('\n') {
                ""
            } else {
                newline
            };
            src.insert_str(at, &format!("{lead}{line}{newline}"));
        }
        None => {
            if !src.is_empty() && !src.ends_with('\n') {
                src += newline;
            }
            if !src.is_empty() {
                src += newline;
            }
            src += &format!("[{title}]{newline}{line}{newline}");
        }
    }
    src
}

/// مسار مجلد نسبة إلى المشروع. على قرص آخر في ويندوز يبقى كاملاً.
fn relative(root: &Path, to: &Path) -> String {
    let (root, to) = (dad_loader::real(root), dad_loader::real(to));
    let (a, b): (Vec<_>, Vec<_>) = (root.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same == 0 {
        return to.to_string_lossy().into_owned();
    }
    let up = std::iter::repeat_n("..".to_owned(), a.len() - same);
    let down = b[same..]
        .iter()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    let all: Vec<String> = up.chain(down).collect();
    all.join("/")
}

/// مجلد مستودع على الجهاز يصير عنواناً.
fn local_url(url: &str) -> String {
    let path = Path::new(url);
    if url.contains("://") || !fs::is_dir(path) {
        return url.to_owned();
    }
    let full = dad_loader::real(path).to_string_lossy().replace('\\', "/");
    format!(
        "file://{}{full}",
        if full.starts_with('/') { "" } else { "/" }
    )
}

impl Add {
    pub fn reference(
        branch: Option<String>,
        tag: Option<String>,
        commit: Option<String>,
    ) -> Option<GitRef> {
        branch
            .map(GitRef::Branch)
            .or(tag.map(GitRef::Tag))
            .or(commit.map(GitRef::Commit))
    }
}
