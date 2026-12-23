//! `dad publish` و`dad search`.

use crate::project::Project;
use crate::registry::Registry;
use crate::tree::Tree;
use crate::{error, Res};
use dad_diagnostics::ErrorCode;
use dad_project::{name_key, From, Version, MANIFEST};

pub struct Published {
    pub name: String,
    pub version: Version,
    pub hash: String,
    pub files: Vec<(String, usize)>,
    pub size: usize,
}

/// يفحص ويضغط، ثم يرسل ما لم يكن تجربة.
pub fn publish(project: &Project, dry: bool) -> Res<Published> {
    let refuse =
        |m: String, help: &str| Err(Box::new(error(ErrorCode::MANIFEST_VALUE, m).help(help)));
    let m = &project.manifest;
    let tree = Tree::from_dir(&project.root)?;
    let (_, name, version) = tree.manifest(MANIFEST)?;
    for (empty, key) in [
        (m.description.is_empty(), "الوصف"),
        (m.license.is_empty(), "الترخيص"),
    ] {
        if empty {
            return refuse(
                format!("لا تُنشر حزمة بلا «{key}»"),
                &format!("اكتبه في قسم [حزمة] في {MANIFEST}"),
            );
        }
    }
    if let Some(d) = m.deps.iter().find(|d| !matches!(d.from, From::Registry(_))) {
        return Err(Box::new(
            error(
                ErrorCode::MANIFEST_VALUE,
                "ما يُنشر لا يعتمد إلا على حزم منشورة",
            )
            .label(d.span, "من مجلد أو git")
            .help(format!("انشر «{}» أولاً، ثم اطلبها بشرط إصدار", d.name)),
        ));
    }
    let zip = tree.to_zip()?;
    if !dry {
        Registry::chosen()?.publish(&name, &version, &zip)?;
    }
    Ok(Published {
        name,
        version,
        hash: tree.hash(),
        files: tree.files().map(|(p, n)| (p.to_owned(), n)).collect(),
        size: zip.len(),
    })
}

/// بلا فرق بين «الاحصاء» و«الإحصاء». ما كلمة البحث في اسمه قبل ما هي في وصفه.
pub fn search(word: &str) -> Res<Vec<(String, String, String)>> {
    let wanted = name_key(word.trim());
    let mut all = Registry::chosen()?.names()?;
    let rank = |n: &str, d: &str| match (name_key(n), name_key(d)) {
        (n, _) if n == wanted => Some(0),
        (n, _) if n.contains(&wanted) => Some(1),
        (_, d) if d.contains(&wanted) => Some(2),
        _ => None,
    };
    all.retain(|(n, _, d)| rank(n, d).is_some());
    all.sort_by_key(|(n, _, d)| (rank(n, d), name_key(n)));
    Ok(all)
}
