//! `dad find`: أي دالة في المكتبة القياسية تفعل ما أريد؟

use dad_doc::{Item, Module};
use dad_lexer::normalize_ident;
use std::io::{self, Write};
use std::process::ExitCode;

/// ما يُعرض قبل أن نطلب كلمة أدق.
const SHOWN: usize = 12;

/// الكلمة كما نقارنها: بلا همزات ولا تشكيل ولا «ال».
fn plain(word: &str) -> String {
    let word = normalize_ident(word);
    match word.strip_prefix("ال") {
        Some(rest) if rest.chars().count() > 2 => rest.to_owned(),
        _ => word,
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && !is_mark(c))
        .filter(|w| !w.is_empty())
        .map(plain)
        .collect()
}

/// علامات التشكيل داخل الكلمة لا تقسمها.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{0652}' | '\u{0670}')
}

/// كم تطابق الكلمة هذا الشيء. صفر: لا علاقة له بها.
fn score(word: &str, name: &str, name_words: &[String], about: &[String]) -> u32 {
    let starts = |all: &[String]| {
        all.iter()
            .any(|w| word.chars().count() > 2 && w.starts_with(word))
    };
    if name == word {
        100
    } else if name_words.iter().any(|w| w == word) {
        60
    } else if starts(name_words) {
        30
    } else if about.iter().any(|w| w == word) {
        10
    } else if starts(about) {
        4
    } else {
        0
    }
}

struct Hit<'a> {
    score: u32,
    path: String,
    item: &'a Item,
}

/// ما يطابق كل الكلمات، الأقرب أولاً.
fn search<'a>(library: &'a [Module], query: &[String]) -> Vec<Hit<'a>> {
    let mut hits = vec![];
    for m in library {
        let module = words(&m.name);
        let mut look = |item: &'a Item, path: String, holder: &[String]| {
            let name = plain(&item.name);
            let mut about = words(&item.doc.about);
            about.extend(holder.iter().chain(&module).cloned());
            let name_words = words(&item.name.replace('_', " "));
            let each: Vec<u32> = query
                .iter()
                .map(|w| score(w, &name, &name_words, &about))
                .collect();
            if each.iter().all(|s| *s > 0) {
                let score = each.iter().sum();
                hits.push(Hit { score, path, item });
            }
        };
        for i in &m.items {
            look(i, format!("{}.{}", m.name, i.head), &[]);
            let holder = words(&i.name.replace('_', " "));
            for member in &i.members {
                look(
                    member,
                    format!("{}.{}: {}", m.name, i.name, member.head),
                    &holder,
                );
            }
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.score));
    hits
}

pub fn find_command(query: &[String], all: bool) -> ExitCode {
    let shown = query.join(" ");
    let wanted = words(&shown.replace('_', " "));
    let library = dad_doc::library();
    let hits = search(&library, &wanted);
    if hits.is_empty() || wanted.is_empty() {
        eprintln!("لا شيء في المكتبة القياسية يطابق «{shown}». جرّب كلمة واحدة، أو مرادفاً لها");
        return ExitCode::from(1);
    }
    let count = if all {
        hits.len()
    } else {
        SHOWN.min(hits.len())
    };
    let mut out = String::new();
    for h in &hits[..count] {
        out += &h.path;
        out.push('\n');
        if let Some(line) = h.item.doc.about.lines().find(|l| !l.is_empty()) {
            out += &format!("    {line}\n");
        }
        if let Some((code, result)) = h.item.doc.examples.first() {
            let result = result.as_ref().map(|r| format!(" ← {r}"));
            out += &format!("    مثال: {code}{}\n", result.unwrap_or_default());
        }
        out.push('\n');
    }
    if count < hits.len() {
        out += &format!(
            "وغيرها {}. زد كلمة لتضيّق البحث، أو اعرضها كلها بـ --all\n",
            dad_span::eastern(hits.len() - count)
        );
    }
    let _ = io::stdout().write_all(out.as_bytes());
    ExitCode::SUCCESS
}
