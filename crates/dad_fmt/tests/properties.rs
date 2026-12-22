//! الخاصيتان الأساسيتان على كل ملفات المشروع: المعنى لا يتغير، والتنسيق مستقر.

use dad_fmt::{format, tree, Options};
use dad_lexer::{tokenize, DigitSystem};
use dad_span::Interner;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn comments(src: &str) -> Vec<String> {
    let mut names = Interner::new();
    let (tokens, _) = tokenize(src, dad_span::FileId(0), &mut names);
    let all = tokens.iter().filter(|t| t.kind.is_comment());
    all.map(|t| {
        let raw = &src[t.span.start as usize..t.span.end as usize];
        raw.replace([' ', '\r'], "")
    })
    .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "dad") {
            out.push(p);
        }
    }
}

fn check(name: &str, src: &str) -> bool {
    let Some(before) = tree(src) else {
        return false;
    };
    let builtins = HashMap::from([("اطبع".to_owned(), "اطبع".to_owned())]);
    for digits in [DigitSystem::Eastern, DigitSystem::Western] {
        let opts = Options { digits };
        let once = format(src, opts, &builtins).unwrap();
        assert_eq!(
            Some(&before),
            tree(&once).as_ref(),
            "تغيّر المعنى: {name}\n{once}"
        );
        assert_eq!(comments(src), comments(&once), "تغيّرت التعليقات: {name}");
        let twice = format(&once, opts, &builtins).unwrap();
        assert_eq!(once, twice, "غير مستقر: {name}");
    }
    true
}

#[test]
fn meaning_and_stability_on_every_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = vec![];
    for dir in ["tests", "examples", "std"] {
        files(&root.join(dir), &mut all);
    }
    // بعض الملفات متداخلة عمداً، والأمر dad نفسه يعمل بمكدس كبير.
    let checked = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            all.iter()
                .filter_map(|p| Some((p, std::fs::read_to_string(p).ok()?)))
                .filter(|(p, src)| check(&p.display().to_string(), src))
                .count()
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(checked >= 80, "{checked}");
}

/// أسماء طويلة تجبر المنسّق على كسر كل شيء، فتظهر أخطاء التوزيع.
#[test]
fn long_lines_keep_meaning() {
    let long = "اسم_طويل_جداً_حتى_يتجاوز_السطر_الحد";
    for src in [
        format!("متغير س = [{long}، {long}، ({long}،)، {{\"أ\": {long}، \"ب\": -{long}}}]\n"),
        format!("إذا {long} == ١ و ({long} أو {long}) و ليس {long} أو {long}\nانتهى\n"),
        format!("متغير س = {long} + {long} * {long} - {long} ** ٢ // {long}\n"),
        format!("متغير س = [{long} + ١ لكل {long}، ب في {long} إذا {long} > ٢ لكل ج في {long}]\n"),
        format!("دالة ف({long}، {long}٢ = {long}، *{long}٣، **{long}٤)\nانتهى\n"),
        format!(
            "{long}.{long}({long}).{long}({long}، س = دالة({long}) => {long})[{long}:{long}]\n"
        ),
        format!(
            "اطبع({long} إذا {long} وإلا {long} و {long}، \"{{ {{\"أ\": {long}}}[\"أ\"] }}\")\n"
        ),
        format!("متغير س = \"\"\"{long}\n{long}{long}{long}{long}\n\"\"\" + {long} + {long}\n"),
        format!("أ، ب = {long}({long})، {long}[{long}]، {long}\n"),
    ] {
        assert!(check("سطر طويل", &src), "{src}");
    }
}

fn fmt(src: &str) -> String {
    let builtins = HashMap::from([("اطبع".to_owned(), "اطبع".to_owned())]);
    format(src, Options::default(), &builtins).unwrap()
}

#[test]
fn canonical_style() {
    for (src, want) in [
        ("أطبـــع( س,ص )\n", "اطبع(س، ص)\n"),
        ("متغير مُعَدَّل=12.5+-3\n", "متغير معدل = ١٢٫٥ + -٣\n"),
        (
            "اذا س>1\nاطبع(س)\nوالا\nاطبع(-س)\nانتهي\n",
            "إذا س > ١\n    اطبع(س)\nوإلا\n    اطبع(-س)\nانتهى\n",
        ),
        ("س=ق[1 : -2]+د [ \"أ\" ]", "س = ق[١:-٢] + د[\"أ\"]\n"),
        ("#تعليق\n\n\n\nس=1   #آخر\n", "# تعليق\n\nس = ١  # آخر\n"),
        ("ف(أ=1,*ب,**ج)\n", "ف(أ = ١، *ب، **ج)\n"),
        ("متغير ف=دالة(س)=>س**2\n", "متغير ف = دالة(س) => س ** ٢\n"),
        (
            "صنف م\nعامل+(ذات,آخر)\nأرجع ١\nانتهى\nعامل[](ذات,ك)\nانتهى\nعامل[]=(ذات,ك,ق)\nانتهى\n\nانتهى\n",
            "صنف م\n    عامل + (ذات، آخر)\n        أرجع ١\n    انتهى\n    عامل [] (ذات، ك)\n    انتهى\n    عامل []= (ذات، ك، ق)\n    انتهى\nانتهى\n",
        ),
        ("متغير ق=[\n١,\n٢,\n]\n", "متغير ق = [\n    ١،\n    ٢،\n]\n"),
        ("متغير ق=[\n١,\n٢\n]\n", "متغير ق = [١، ٢]\n"),
        (
            "متغير ق=[\n١, #واحد\n     ٢]\n",
            "متغير ق = [\n    ١،  # واحد\n    ٢]\n",
        ),
        ("اطبع(\"{س+1} 5\")\n", "اطبع(\"{س + ١} 5\")\n"),
        (
            "ق.احذف (3)\nاحذف ق [0]\nأرجع (١، ٢)\n",
            "ق.احذف(٣)\nاحذف ق[٠]\nأرجع (١، ٢)\n",
        ),
        ("", ""),
    ] {
        assert_eq!(fmt(src), want, "{src}");
    }
}
