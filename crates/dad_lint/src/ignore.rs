//! التعليق الذي يُسكت نصيحة: `# ضاد: تجاهل ق٠٠٣`.

use dad_diagnostics::{find_code, Diagnostic, ErrorCode};
use dad_lexer::Token;
use std::ops::Range;

struct Rule {
    /// المدى الذي يُسكت فيه.
    lines: Range<usize>,
    /// فارغة تعني كل النصائح.
    codes: Vec<ErrorCode>,
}

pub(crate) struct Ignored(Vec<Rule>);

impl Ignored {
    pub fn read(src: &str, tokens: &[Token]) -> Self {
        let line = |from: usize| -> Range<usize> {
            let start = src[..from].rfind('\n').map_or(0, |i| i + 1);
            let end = src[from..].find('\n').map_or(src.len(), |i| from + i + 1);
            start..end
        };
        let mut code_seen = false;
        let mut rules = vec![];
        for t in tokens {
            if !t.kind.is_comment() {
                code_seen = true;
                continue;
            }
            let text = &src[t.span.start as usize..t.span.end as usize];
            let Some(codes) = parse(text) else { continue };
            let own = line(t.span.start as usize);
            let alone = src[own.start..t.span.start as usize].trim().is_empty();
            let lines = match (alone, code_seen) {
                // قبل أول جملة: للملف كله.
                (true, false) => 0..src.len() + 1,
                // وحده على سطر: للسطر الذي بعده.
                (true, true) => own.start..line(own.end.min(src.len())).end,
                (false, _) => own,
            };
            rules.push(Rule { lines, codes });
        }
        Ignored(rules)
    }

    pub fn covers(&self, d: &Diagnostic) -> bool {
        let Some(at) = d.labels.first().map(|l| l.span.start as usize) else {
            return false;
        };
        self.0
            .iter()
            .any(|r| r.lines.contains(&at) && (r.codes.is_empty() || r.codes.contains(&d.code)))
    }
}

fn parse(comment: &str) -> Option<Vec<ErrorCode>> {
    let rest = comment.trim_start_matches('#').trim_start();
    let rest = rest.strip_prefix("ضاد:")?.trim_start();
    let rest = rest.strip_prefix("تجاهل")?;
    Some(rest.split([' ', '،', ',']).filter_map(find_code).collect())
}
