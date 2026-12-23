//! `ضاد.toml`: ما هي الحزمة، وماذا تحتاج. المفاتيح عربية، ونقبل مقابلها الإنجليزي.

use crate::name::{check_name, name_key};
use crate::toml::{parse, Entry, Item, Node, Res, Section};
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_span::{FileId, Span};
use semver::{Version, VersionReq};

const PACKAGE: [&str; 3] = ["حزمة", "مشروع", "package"];
const DEPS: [&str; 2] = ["اعتماديات", "dependencies"];
const DEV: [&str; 2] = ["اعتماديات_التطوير", "dev-dependencies"];
const PYTHON: [&str; 2] = ["بايثون", "python"];

#[derive(Debug, Default)]
pub struct Manifest {
    pub name: Option<String>,
    pub version: Option<Version>,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub repository: String,
    /// إصدارات ضاد التي تعمل معها.
    pub dad: Option<VersionReq>,
    pub deps: Vec<Dep>,
    /// للاختبار والتطوير: لا يحتاجها من يستعمل الحزمة.
    pub dev: Vec<Dep>,
    pub python: Vec<PyDep>,
    /// مكان قسم الاعتماديات، لإضافة سطر إليه.
    pub deps_at: Option<Span>,
    pub dev_at: Option<Span>,
}

#[derive(Debug, Clone)]
pub struct Dep {
    pub name: String,
    pub from: From,
    /// ما كُتب، من الاسم إلى آخر القيمة.
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum From {
    /// من المستودع، بأي إصدار يناسب الشرط.
    Registry(VersionReq),
    Path(String),
    Git {
        url: String,
        at: Option<GitRef>,
    },
}

/// أي نقطة من تاريخ git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRef {
    Branch(String),
    Tag(String),
    Commit(String),
}

impl GitRef {
    pub fn parts(&self) -> (&'static str, &str) {
        match self {
            GitRef::Branch(s) => ("فرع", s),
            GitRef::Tag(s) => ("وسم", s),
            GitRef::Commit(s) => ("إيداع", s),
        }
    }

    pub fn named(kind: &str, value: String) -> Option<GitRef> {
        Some(match kind {
            "فرع" | "branch" => GitRef::Branch(value),
            "وسم" | "tag" => GitRef::Tag(value),
            "إيداع" | "commit" | "rev" => GitRef::Commit(value),
            _ => return None,
        })
    }
}

/// مكتبة بايثون من PyPI. الشرط كما تفهمه pip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PyDep {
    pub name: String,
    pub wants: String,
}

fn bad(at: Span, message: impl Into<String>, label: impl Into<String>) -> Diagnostic {
    Diagnostic::error(ErrorCode::MANIFEST_VALUE, message).label(at, label)
}

fn is(name: &str, all: &[&str]) -> bool {
    all.iter().any(|a| name_key(a) == name_key(name))
}

/// «2.1.0». الأرقام لاتينية دائماً، لأنها تُقارن بأدوات عالمية.
pub fn version(text: &str) -> Result<Version, String> {
    if text.chars().any(|c| matches!(c, '٠'..='٩' | '۰'..='۹')) {
        return Err("اكتب رقم الإصدار بأرقام إنجليزية، مثل: 1.2.0".into());
    }
    Version::parse(text).map_err(|_| "الإصدار ثلاثة أعداد بينها نقطتان، مثل: 1.2.0".into())
}

/// «^2.1» أو «>=1.0, <3» أو «2.1».
pub fn requirement(text: &str) -> Result<VersionReq, String> {
    if text.chars().any(|c| matches!(c, '٠'..='٩' | '۰'..='۹')) {
        return Err("اكتب رقم الإصدار بأرقام إنجليزية، مثل: ^1.2".into());
    }
    VersionReq::parse(&text.replace('،', ","))
        .map_err(|_| "أمثلة لشروط صحيحة: \"^1.2\" و\"~1.2.3\" و\">=1.0, <3.0\" و\"*\"".into())
}

fn text(n: &Node) -> Res<&str> {
    match &n.item {
        Item::Str(s) => Ok(s),
        _ => Err(Box::new(
            bad(n.span, "القيمة هنا يجب أن تكون نصاً", "ليست نصاً").help("ضعها بين علامتي \" \""),
        )),
    }
}

fn unknown(key: &str, at: Span, known: &[&str]) -> Box<Diagnostic> {
    let d = bad(at, format!("«{key}» غير معروف هنا"), "لا نعرف ما هذا");
    Box::new(match closest(key, known.iter().copied()) {
        Some(best) => d.help(format!("هل تقصد «{best}»؟")),
        None => d.help(format!("المعروف هنا: {}", known.join("، "))),
    })
}

/// عنوان في سطر الأوامر قد يصير خياراً لبرنامج git، أو يحمل كلمة سر إلى ملف يراه الجميع.
fn check_url(url: &str) -> Result<(), &'static str> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("في العنوان فراغ");
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        if !["https", "ssh", "file"].contains(&scheme) {
            return Err("نقبل عناوين https:// وssh:// فقط");
        }
        let host = rest.split('/').next().unwrap_or("");
        if host.starts_with('-') {
            return Err("ليس عنواناً صحيحاً");
        }
        if host
            .rsplit_once('@')
            .is_some_and(|(user, _)| user.contains(':') || scheme == "https")
        {
            return Err("في العنوان اسم مستخدم أو كلمة سر، وهذا الملف يراه غيرك");
        }
        return Ok(());
    }
    // git@github.com:فلان/مشروع
    match url.split_once(':') {
        Some((host, path))
            if host.contains('@') && !host.starts_with('-') && !path.starts_with(':') =>
        {
            Ok(())
        }
        _ => Err("نقبل عناوين https:// وssh:// فقط"),
    }
}

impl GitRef {
    /// اسم فرع يبدأ بشرطة يفهمه git خياراً.
    fn check(&self) -> Result<(), &'static str> {
        let (_, v) = self.parts();
        let odd = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c);
        if v.is_empty() || v.starts_with('-') || v.contains("..") || v.chars().any(odd) {
            return Err("ليس اسماً يقبله git");
        }
        let hex = v.len() >= 7 && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_hexdigit());
        if matches!(self, GitRef::Commit(_)) && !hex {
            return Err("الإيداع رقم مثل: 3f2a9c1");
        }
        Ok(())
    }
}

fn dep(e: &Entry) -> Res<Dep> {
    if let Err(why) = check_name(&e.key) {
        let m = format!("«{}» لا يصلح اسماً لحزمة", e.key);
        return Err(Box::new(bad(e.key_span, m, why)));
    }
    let made = |from| Dep {
        name: e.key.clone(),
        from,
        span: e.span,
    };
    let Item::Table(all) = &e.value.item else {
        let wants = requirement(text(&e.value)?).map_err(|help| {
            Box::new(bad(e.value.span, "شرط الإصدار غير مفهوم", "هنا").help(help))
        })?;
        return Ok(made(From::Registry(wants)));
    };
    let (mut path, mut git, mut at, mut wants) = (None, None, None, None);
    for x in all {
        let v = text(&x.value)?.to_owned();
        let refuse = |why: &str| Box::new(bad(x.value.span, "قيمة لا تُقبل هنا", why));
        match x.key.as_str() {
            "مسار" | "path" => path = Some(v),
            "git" => {
                check_url(&v).map_err(refuse)?;
                git = Some(v);
            }
            "إصدار" | "الإصدار" | "version" => {
                wants = Some(requirement(&v).map_err(|w| refuse(&w))?);
            }
            kind => match GitRef::named(kind, v) {
                Some(r) => {
                    r.check().map_err(refuse)?;
                    if at.replace(r).is_some() {
                        return Err(Box::new(
                            bad(
                                x.key_span,
                                "حدد فرعاً أو وسماً أو إيداعاً، لا أكثر من واحد",
                                "هذا الثاني",
                            )
                            .help("احذف أحدهما"),
                        ));
                    }
                }
                None => {
                    let known = ["مسار", "git", "فرع", "وسم", "إيداع", "إصدار"];
                    return Err(unknown(kind, x.key_span, &known));
                }
            },
        }
    }
    let from = match (path, git, at, wants) {
        (Some(p), None, None, None) => From::Path(p),
        (None, Some(url), at, None) => From::Git { url, at },
        (None, None, None, Some(w)) => From::Registry(w),
        _ => {
            return Err(Box::new(
                bad(
                    e.value.span,
                    format!("من أين نأخذ «{}»؟", e.key),
                    "مصدر واحد فقط",
                )
                .help("مجلد: { مسار = \"../أدوات\" }")
                .help("أو git: { git = \"https://…\", فرع = \"main\" }")
                .help("أو من المستودع بشرط إصدار: \"^1.2\""),
            ))
        }
    };
    Ok(made(from))
}

/// اسم مكتبة وشرطها يصلان إلى سطر أوامر pip، فلا يمر منهما خيار ولا عنوان.
fn python(e: &Entry) -> Res<PyDep> {
    let wants = text(&e.value)?.trim().to_owned();
    let name_ok = e
        .key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && e.key
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric);
    if !name_ok {
        let m = format!("«{}» لا يصلح اسماً لمكتبة بايثون", e.key);
        return Err(Box::new(bad(e.key_span, m, "كما في pip، مثل: numpy")));
    }
    let one = |c: &str| {
        let c = c.trim();
        let ops = ["==", ">=", "<=", "!=", "~=", ">", "<"];
        ops.iter().find_map(|o| c.strip_prefix(o)).is_some_and(|v| {
            let v = v.trim();
            !v.is_empty()
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".*+!".contains(&b))
        })
    };
    if wants != "*" && !wants.split(',').all(one) {
        return Err(Box::new(
            bad(e.value.span, "شرط الإصدار غير مفهوم", "هنا")
                .help("كما في pip، مثل: \">=1.24\" أو \">=2.0,<3\" أو \"*\" لأي إصدار"),
        ));
    }
    Ok(PyDep {
        name: e.key.clone(),
        wants: if wants == "*" { String::new() } else { wants },
    })
}

impl Manifest {
    pub fn read(src: &str, file: FileId) -> Res<Manifest> {
        let mut m = Manifest::default();
        for s in &parse(src, file)? {
            let (name, deps) = (s.name.as_str(), &s.entries);
            if s.many {
                return Err(Box::new(
                    bad(
                        s.header,
                        format!("[[{name}]] لا مكان لها هنا"),
                        "قوس واحد يكفي",
                    )
                    .help(format!("اكتب [{name}]")),
                ));
            }
            if name.is_empty() {
                if let Some(e) = s.entries.first() {
                    return Err(Box::new(
                        bad(e.key_span, format!("«{}» قبل أي قسم", e.key), "تحت أي قسم؟")
                            .help("اكتب فوقه [حزمة]"),
                    ));
                }
            } else if is(name, &PACKAGE) {
                m.package(s)?;
            } else if is(name, &DEPS) {
                m.deps_at = Some(s.header);
                m.deps = deps.iter().map(dep).collect::<Res<_>>()?;
            } else if is(name, &DEV) {
                m.dev_at = Some(s.header);
                m.dev = deps.iter().map(dep).collect::<Res<_>>()?;
            } else if is(name, &PYTHON) {
                m.python = deps.iter().map(python).collect::<Res<_>>()?;
            } else {
                let known = [PACKAGE[0], DEPS[0], DEV[0], PYTHON[0]];
                return Err(unknown(name, s.header, &known));
            }
        }
        let all: Vec<&Dep> = m.deps.iter().chain(&m.dev).collect();
        for (i, d) in all.iter().enumerate() {
            if let Some(first) = all[..i]
                .iter()
                .find(|x| name_key(&x.name) == name_key(&d.name))
            {
                return Err(Box::new(
                    bad(
                        d.span,
                        format!("الحزمة «{}» مذكورة مرتين", d.name),
                        "هنا مرة ثانية",
                    )
                    .secondary(first.span, "أول مرة")
                    .help("احذف إحداهما. الهمزات والتاء المربوطة لا تفرّق بين اسمين"),
                ));
            }
        }
        Ok(m)
    }

    fn package(&mut self, s: &Section) -> Res<()> {
        for e in &s.entries {
            let v = &e.value;
            match e.key.as_str() {
                "الاسم" | "name" => {
                    let name = text(v)?;
                    check_name(name).map_err(|why| {
                        let m = format!("«{name}» لا يصلح اسماً لحزمة");
                        Box::new(bad(v.span, m, why))
                    })?;
                    self.name = Some(name.to_owned());
                }
                "الإصدار" | "version" => {
                    let made = version(text(v)?).map_err(|help| {
                        Box::new(bad(v.span, "رقم الإصدار غير مفهوم", "هنا").help(help))
                    })?;
                    self.version = Some(made);
                }
                "الوصف" | "description" => self.description = text(v)?.to_owned(),
                "الترخيص" | "license" => self.license = text(v)?.to_owned(),
                "المستودع" | "repository" => self.repository = text(v)?.to_owned(),
                "ضاد" | "dad" => {
                    let made = requirement(text(v)?).map_err(|help| {
                        Box::new(bad(v.span, "شرط الإصدار غير مفهوم", "هنا").help(help))
                    })?;
                    self.dad = Some(made);
                }
                "المؤلفون" | "authors" => {
                    let Item::List(all) = &v.item else {
                        return Err(Box::new(
                            bad(v.span, "المؤلفون قائمة", "ليست قائمة")
                                .help("مثال: المؤلفون = [\"سارة أحمد\"]"),
                        ));
                    };
                    self.authors = all
                        .iter()
                        .map(|n| text(n).map(str::to_owned))
                        .collect::<Res<_>>()?;
                }
                key => {
                    let known = [
                        "الاسم",
                        "الإصدار",
                        "الوصف",
                        "المؤلفون",
                        "الترخيص",
                        "المستودع",
                        "ضاد",
                    ];
                    return Err(unknown(key, e.key_span, &known));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> Result<Manifest, String> {
        Manifest::read(src, FileId(0)).map_err(|d| {
            let label = d.labels.first().map_or("", |l| &l.text);
            format!("{} | {label} | {}", d.message, d.help.join(" "))
        })
    }

    #[test]
    fn both_languages() {
        let ar = read("[حزمة]\nالاسم = \"عروض\"\nالإصدار = \"0.3.1\"\nالمؤلفون = [\"سارة\"]\nضاد = \">=0.1\"\n[اعتماديات]\nنصوص_عربية = \"^2.1\"\nأ = { مسار = \"../أ\" }\nب = { git = \"https://example.com/ب\"، فرع = \"main\" }\n[اعتماديات_التطوير]\nج = \"*\"\n[بايثون]\nnumpy = \">=1.24, <3\"\n").unwrap();
        let en = read("[package]\nname = \"عروض\"\nversion = \"0.3.1\"\nauthors = [\"سارة\"]\ndad = \">=0.1\"\n[dependencies]\nنصوص_عربية = { version = \"^2.1\" }\nأ = { path = \"../أ\" }\nب = { git = \"https://example.com/ب\", branch = \"main\" }\n[dev-dependencies]\nج = \"*\"\n[python]\nnumpy = \">=1.24, <3\"\n").unwrap();
        assert_eq!(ar.version, en.version);
        assert_eq!(ar.deps.len(), 3);
        for (a, b) in ar.deps.iter().zip(&en.deps) {
            assert_eq!((&a.name, &a.from), (&b.name, &b.from));
        }
        assert_eq!(ar.python, en.python);
        assert!(read("").unwrap().name.is_none());
    }

    #[test]
    fn mistakes_have_messages() {
        for (src, part) in [
            ("[حزمة]\nالاسم = \"أ ب\"", "شرطة سفلية"),
            ("[حزمة]\nالإصدار = \"٠.١.٠\"", "بأرقام إنجليزية"),
            ("[حزمة]\nالإصدار = \"1.2\"", "ثلاثة أعداد"),
            ("[حزمة]\nالاصدار = \"1.2.0\"", "هل تقصد «الإصدار»"),
            ("[حزمه]\nالإصدارر = \"1.2.0\"", "هل تقصد"),
            ("[اعتمادات]", "هل تقصد «اعتماديات»"),
            ("[اعتماديات]\nأ = \"قريب\"", "شرط الإصدار غير مفهوم"),
            ("[اعتماديات]\nأ = {}", "من أين نأخذ"),
            (
                "[اعتماديات]\nأ = { مسار = \"x\", git = \"https://a/b\" }",
                "من أين نأخذ",
            ),
            ("[اعتماديات]\nأ = { git = \"http://a/b\" }", "https"),
            ("[اعتماديات]\nأ = { git = \"ext::sh -c x\" }", "فراغ"),
            ("[اعتماديات]\nأ = { git = \"ext::sh\" }", "https"),
            ("[اعتماديات]\nأ = { git = \"--upload-pack=x\" }", "https"),
            (
                "[اعتماديات]\nأ = { git = \"ssh://-oProxyCommand=x/y\" }",
                "ليس عنواناً",
            ),
            (
                "[اعتماديات]\nأ = { git = \"https://me:secret@a/b\" }",
                "كلمة سر",
            ),
            (
                "[اعتماديات]\nأ = { git = \"https://a/b\", فرع = \"--x\" }",
                "git",
            ),
            (
                "[اعتماديات]\nأ = { git = \"https://a/b\", إيداع = \"آخر\" }",
                "الإيداع",
            ),
            (
                "[اعتماديات]\nأ = { git = \"https://a/b\", فرع = \"x\", وسم = \"y\" }",
                "أكثر من واحد",
            ),
            ("[اعتماديات]\nأدوات = \"1\"\nادوات = \"2\"", "مرتين"),
            (
                "[اعتماديات]\nأ = \"1\"\n[اعتماديات_التطوير]\nأ = \"1\"",
                "مرتين",
            ),
            ("[بايثون]\n\"--index-url\" = \"*\"", "لا يصلح"),
            ("[بايثون]\nnumpy = \"@ https://x\"", "غير مفهوم"),
            ("الاسم = \"س\"", "قبل أي قسم"),
            ("[[حزمة]]", "لا مكان لها"),
        ] {
            let got = read(src).unwrap_err();
            assert!(got.contains(part), "{src}: {got}");
        }
        assert!(read("[اعتماديات]\nأ = { git = \"git@example.com:a/b\" }").is_ok());
    }
}
