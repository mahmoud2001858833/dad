//! صفحات HTML من اليمين إلى اليسار، بلا أي ملف خارجي حتى تعمل دون إنترنت.

use crate::{Item, Kind, Module};
use std::fmt::Write;

const STYLE: &str = "\
:root{--bg:#fbfaf7;--fg:#1f2421;--dim:#5d665f;--line:#dcd9cf;--code:#f1eee5;--link:#0b6b57}
@media(prefers-color-scheme:dark){:root{--bg:#161a18;--fg:#e8e6df;--dim:#a2aaa4;--line:#333a36;--code:#1f2522;--link:#6fd0b8}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:17px/1.8 'Noto Naskh Arabic','Geeza Pro','Segoe UI',Tahoma,sans-serif}
a{color:var(--link)}
.all{max-width:1080px;margin:auto;padding:24px 16px;display:grid;grid-template-columns:200px minmax(0,1fr);gap:40px}
nav{position:sticky;top:24px;align-self:start;max-height:calc(100vh - 48px);overflow:auto;border-inline-end:1px solid var(--line)}
nav a{display:block;text-decoration:none;padding:2px 0}
nav a[aria-current]{font-weight:700;color:var(--fg)}
h1{margin:0 0 8px;font-size:2rem}
h2{margin:48px 0 8px;font-size:1.3rem}
section,.member{border-top:1px solid var(--line);padding:20px 0}
.member{margin-inline-start:20px;padding:12px 0}
h3,h4{margin:0 0 6px;font-size:1.1rem}
code,pre{background:var(--code);font-family:'Kawkab Mono','DejaVu Sans Mono',Menlo,monospace;font-size:.92em;unicode-bidi:plaintext}
code{padding:1px 6px;border-radius:4px}
h3 code,h4 code{font-weight:600;overflow-wrap:anywhere}
pre{padding:12px 16px;border-radius:6px;overflow:auto;margin:8px 0;text-align:start}
dl{margin:8px 0;display:grid;grid-template-columns:auto 1fr;gap:4px 16px}
dt{color:var(--dim)}dd{margin:0}
.index td,.index th{padding:6px 12px;text-align:start;border-bottom:1px solid var(--line);vertical-align:top}
.index{border-collapse:collapse;width:100%}
@media(max-width:720px){.all{grid-template-columns:1fr;gap:16px}nav{position:static;border:0;border-bottom:1px solid var(--line);padding-bottom:12px}nav a{display:inline-block;margin-inline-end:12px}}
";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// نص الشرح: كل سطر فارغ يبدأ فقرة.
fn prose(s: &str) -> String {
    let mut out = String::new();
    for p in s.split("\n\n").filter(|p| !p.trim().is_empty()) {
        let _ = write!(out, "<p>{}</p>", esc(p).replace('\n', "<br>"));
    }
    out
}

fn shell(title: &str, modules: &[Module], here: Option<&str>, body: &str) -> String {
    let mut nav = String::from("<a href=\"index.html\">كل الوحدات</a>");
    for m in modules {
        let now = if here == Some(&m.name) {
            " aria-current=\"page\""
        } else {
            ""
        };
        let _ = write!(nav, "<a href=\"{0}.html\"{now}>{0}</a>", esc(&m.name));
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"ar\" dir=\"rtl\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n<div class=\"all\">\n\
         <nav aria-label=\"الوحدات\">{nav}</nav>\n<main>\n{body}</main>\n</div>\n</body>\n</html>\n",
        esc(title)
    )
}

fn item(i: &Item, prefix: &str, level: u8) -> String {
    let id = format!("{prefix}{}", i.name);
    let word = match i.kind {
        Kind::Class => "صنف ",
        Kind::Property => "خاصية ",
        Kind::Function | Kind::Constant => "",
    };
    let mut out = format!(
        "<h{level} id=\"{}\">{word}<code>{}</code></h{level}>\n{}",
        esc(&id),
        esc(&i.head),
        prose(&i.doc.about)
    );
    let mut rows = String::new();
    for (n, about) in &i.doc.params {
        let _ = write!(
            rows,
            "<dt><code>{}</code></dt><dd>{}</dd>",
            esc(n),
            esc(about)
        );
    }
    for (title, text) in [("ترجع", &i.doc.returns), ("الأخطاء", &i.doc.errors)] {
        if let Some(t) = text {
            let _ = write!(rows, "<dt>{title}</dt><dd>{}</dd>", esc(t));
        }
    }
    if !rows.is_empty() {
        let _ = writeln!(out, "<dl>{rows}</dl>");
    }
    for (code, result) in &i.doc.examples {
        let result = result
            .as_ref()
            .map_or(String::new(), |r| format!("\n# {r}"));
        let _ = writeln!(out, "<pre><code>{}{}</code></pre>", esc(code), esc(&result));
    }
    for m in &i.members {
        let inner = item(m, &format!("{id}."), level + 1);
        let _ = writeln!(out, "<div class=\"member\">{inner}</div>");
    }
    out
}

/// صفحة وحدة واحدة. `all` ما يظهر في القائمة الجانبية.
pub fn page(m: &Module, all: &[Module]) -> String {
    let mut body = format!("<h1>{}</h1>\n{}", esc(&m.name), prose(&m.doc));
    let _ = writeln!(body, "<pre><code>استورد {}</code></pre>", esc(&m.name));
    for (title, wanted) in [
        ("الثوابت", Kind::Constant),
        ("الدوال", Kind::Function),
        ("الأصناف", Kind::Class),
    ] {
        let found: Vec<_> = m.items.iter().filter(|i| i.kind == wanted).collect();
        if found.is_empty() {
            continue;
        }
        let _ = writeln!(body, "<h2>{title}</h2>");
        for i in found {
            let _ = writeln!(body, "<section>{}</section>", item(i, "", 3));
        }
    }
    shell(&format!("{}: توثيق ضاد", m.name), all, Some(&m.name), &body)
}

/// كل صفحات الموقع: اسم الملف، ومحتواه.
pub fn site(modules: &[Module]) -> Vec<(String, String)> {
    let mut rows = String::new();
    for m in modules {
        let first = m.doc.lines().next().unwrap_or("");
        let _ = write!(
            rows,
            "<tr><th scope=\"row\"><a href=\"{0}.html\">{0}</a></th><td>{1}</td></tr>",
            esc(&m.name),
            esc(first)
        );
    }
    let body = format!("<h1>وحدات ضاد</h1>\n<table class=\"index\">{rows}</table>\n");
    let mut all = vec![(
        "index.html".to_owned(),
        shell("توثيق ضاد", modules, None, &body),
    )];
    for m in modules {
        all.push((format!("{}.html", m.name), page(m, modules)));
    }
    all
}
