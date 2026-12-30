//! توثيق الوحدات: يجمع تعليقات `##` من ملفات ضاد و`///` من وحدات Rust، ويكتبها صفحات HTML.

mod html;

pub use html::{page, site};

use dad_ast::{ClassDecl, ExprKind, FuncDecl, ImportStmt, ParamKind, Program, StmtKind};
use dad_diagnostics::Diagnostic;
use dad_lexer::{normalize_ident, tokenize};
use dad_runtime::{Native, NativeFn};
use dad_span::{FileId, Interner, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Class,
    Property,
    Constant,
}

/// شيء واحد موثق: دالة أو صنف أو ثابت.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    /// كما تُستدعى: الاسم والمعاملات وقيمها الافتراضية.
    pub head: String,
    pub doc: Doc,
    /// ما في الصنف.
    pub members: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct Module {
    pub name: String,
    pub doc: String,
    pub items: Vec<Item>,
}

/// الشرح مقسوماً إلى أجزائه. الشكل مكتوب في docs/STDLIB_GUIDE.md.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub about: String,
    pub params: Vec<(String, String)>,
    pub returns: Option<String>,
    pub errors: Option<String>,
    /// الشيفرة، وناتجها إن ذُكر.
    pub examples: Vec<(String, Option<String>)>,
}

impl Doc {
    pub fn parse(text: &str) -> Doc {
        let mut d = Doc::default();
        let mut in_params = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed == "المعاملات:" {
                in_params = true;
            } else if let Some(x) = trimmed.strip_prefix("ترجع:") {
                d.returns = Some(x.trim().to_owned());
                in_params = false;
            } else if let Some(x) = trimmed.strip_prefix("الأخطاء:") {
                d.errors = Some(x.trim().to_owned());
                in_params = false;
            } else if let Some(x) = trimmed.strip_prefix("مثال:") {
                let mut parts = x.splitn(2, " ← ");
                let code = parts.next().unwrap_or("").trim().to_owned();
                d.examples
                    .push((code, parts.next().map(|r| r.trim().to_owned())));
                in_params = false;
            } else if in_params && line.starts_with(' ') {
                match trimmed.split_once(':') {
                    Some((n, about)) => {
                        d.params
                            .push((n.trim().to_owned(), about.trim().to_owned()));
                    }
                    None => {
                        if let Some(last) = d.params.last_mut() {
                            last.1 = format!("{} {trimmed}", last.1);
                        }
                    }
                }
            } else {
                in_params = false;
                if !d.about.is_empty() {
                    d.about.push('\n');
                }
                d.about.push_str(trimmed);
            }
        }
        d
    }
}

fn native_item(f: &NativeFn) -> Item {
    Item {
        kind: Kind::Function,
        name: f.name.to_owned(),
        head: f.head.to_owned(),
        doc: Doc::parse(f.doc),
        members: vec![],
    }
}

/// كل ما في وحدة مكتوبة بـ Rust وله شرح.
pub fn native(m: &Native) -> Module {
    let values = m.values.iter().map(|(name, doc, _)| Item {
        kind: Kind::Constant,
        name: (*name).to_owned(),
        head: (*name).to_owned(),
        doc: Doc::parse(doc),
        members: vec![],
    });
    Module {
        name: m.name.to_owned(),
        doc: m.doc.to_owned(),
        items: values.chain(m.functions.iter().map(native_item)).collect(),
    }
}

struct Reader<'a> {
    src: &'a str,
    names: Interner,
}

impl Reader<'_> {
    fn text(&self, s: Span) -> &str {
        self.src.get(s.start as usize..s.end as usize).unwrap_or("")
    }

    fn public(&self, s: Span) -> bool {
        !self.text(s).starts_with('_')
    }

    fn function(&self, f: &FuncDecl, method: bool) -> Option<Item> {
        let name = f.name.filter(|n| self.public(n.span))?;
        let decorator = |wanted: &str| {
            let mut all = f.decorators.iter();
            all.any(|d| {
                matches!(&d.kind, ExprKind::Name(n) if self.names.resolve(n.sym) == normalize_ident(wanted))
            })
        };
        let params = f
            .params
            .iter()
            .skip(usize::from(method && !decorator("ثابتة")));
        let params: Vec<String> = params
            .map(|p| {
                let name = self.text(p.name.span);
                match (&p.default, p.kind) {
                    (_, ParamKind::Star) => format!("*{name}"),
                    (_, ParamKind::DoubleStar) => format!("**{name}"),
                    (Some(d), _) => format!("{name} = {}", self.text(d.span)),
                    _ => name.to_owned(),
                }
            })
            .collect();
        let shown = self.text(name.span);
        let property = decorator("خاصية");
        Some(Item {
            kind: if property {
                Kind::Property
            } else {
                Kind::Function
            },
            name: shown.to_owned(),
            head: match property {
                true => shown.to_owned(),
                false => format!("{shown}({})", params.join("، ")),
            },
            doc: Doc::parse(f.doc.as_deref().unwrap_or("")),
            members: vec![],
        })
    }

    fn class(&self, c: &ClassDecl) -> Option<Item> {
        if !self.public(c.name.span) {
            return None;
        }
        let name = self.text(c.name.span).to_owned();
        let mut head = format!("{name}()");
        let mut members = vec![];
        for s in &c.body.stmts {
            let StmtKind::FuncDecl(f) = &s.kind else {
                continue;
            };
            let Some(item) = self.function(f, true) else {
                continue;
            };
            if item.name == "بناء" {
                head = item.head.replacen("بناء", &name, 1);
            } else if f.doc.is_some() {
                // دوال البروتوكول مثل «دخول» و«نص» بلا شرح، وتعمل وحدها.
                members.push(item);
            }
        }
        if let Some(p) = &c.parent {
            head = format!("{head} يرث {}", self.text(p.span));
        }
        Some(Item {
            kind: Kind::Class,
            name,
            head,
            doc: Doc::parse(c.doc.as_deref().unwrap_or("")),
            members,
        })
    }

    /// تعليقات ## فوق ثابت: لا يحفظها المحلل النحوي، فنقرؤها من النص.
    fn doc_above(&self, s: Span) -> String {
        let before = &self.src[..s.start as usize];
        let mut lines: Vec<&str> = vec![];
        for l in before.lines().rev() {
            match l.trim().strip_prefix("##") {
                Some(text) => lines.push(text.strip_prefix(' ').unwrap_or(text)),
                None => break,
            }
        }
        lines.reverse();
        lines.join("\n")
    }

    /// تعليق ## في أول الملف، وبعده سطر فارغ أو تعليق عادي. الملتصق بتعريف شرحُ التعريف.
    fn module_doc(&self) -> String {
        let is_doc = |l: &&str| l.starts_with("##");
        let count = self.src.lines().take_while(is_doc).count();
        let next = self.src.lines().nth(count).unwrap_or("");
        if !next.trim().is_empty() && !next.starts_with('#') {
            return String::new();
        }
        let text = |l: &str| l[2..].strip_prefix(' ').unwrap_or(&l[2..]).to_owned();
        let doc: Vec<String> = self.src.lines().take(count).map(text).collect();
        doc.join("\n")
    }
}

/// يقرأ ملف ضاد. ما يعيد تصديره من وحدة Rust يأخذ شرحه من هناك.
pub fn read(name: &str, src: &str, natives: &[&Native]) -> Result<Module, Vec<Diagnostic>> {
    let mut names = Interner::new();
    let (tokens, mut diags) = tokenize(src, FileId(0), &mut names);
    let (program, more) = dad_parser::parse(tokens, src, &mut names);
    diags.extend(more);
    if diags.iter().any(Diagnostic::is_error) {
        return Err(diags);
    }
    let r = Reader { src, names };
    let doc = r.module_doc();
    let items = items(&r, &program, natives);
    Ok(Module {
        name: name.to_owned(),
        doc,
        items,
    })
}

fn items(r: &Reader, program: &Program, natives: &[&Native]) -> Vec<Item> {
    let mut out = vec![];
    for s in &program.stmts {
        match &s.kind {
            StmtKind::FuncDecl(f) => out.extend(r.function(f, false)),
            StmtKind::ClassDecl(c) => out.extend(r.class(c)),
            StmtKind::VarDecl { name, .. } if r.public(name.span) => out.push(Item {
                kind: Kind::Constant,
                name: r.text(name.span).to_owned(),
                head: r.text(s.span).lines().next().unwrap_or("").to_owned(),
                doc: Doc::parse(&r.doc_above(s.span)),
                members: vec![],
            }),
            StmtKind::Import(ImportStmt::Names { path, names, .. }) => {
                let from = path.last().map_or("", |p| r.names.resolve(p.sym));
                let from = natives.iter().find(|n| normalize_ident(n.name) == from);
                let Some(from) = from.map(|n| native(n)) else {
                    continue;
                };
                for n in names {
                    let shown = r.text(n.alias.unwrap_or(n.name).span);
                    let wanted = r.names.resolve(n.name.sym);
                    let item = from
                        .items
                        .iter()
                        .find(|i| normalize_ident(&i.name) == wanted);
                    if let (false, Some(item)) = (shown.starts_with('_'), item) {
                        out.push(item.clone());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// كل وحدات المكتبة القياسية التي يستوردها المستخدم، مرتبة بالاسم.
pub fn library() -> Vec<Module> {
    let mut all: Vec<Module> = dad_loader::STD
        .iter()
        .filter(|(name, _)| !name.starts_with('_'))
        // ملفات المكتبة تُفحص في الاختبارات، فلا أخطاء فيها.
        .filter_map(|(file, src)| read(&dad_loader::std_name(file), src, dad_std::MODULES).ok())
        .collect();
    let open = dad_std::MODULES.iter().filter(|m| !m.name.starts_with('_'));
    all.extend(open.map(|m| native(m)));
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_doc() {
        let d = Doc::parse("أول.\nثانٍ.\nالمعاملات:\n  س: عدد\n  ص: آخر\n    تابع\nترجع: نص\nالأخطاء: خطأ\nمثال: ج(١) ← \"١\"\nمثال: ج(٢)");
        assert_eq!(d.about, "أول.\nثانٍ.");
        assert_eq!(d.params[1], ("ص".into(), "آخر تابع".into()));
        assert_eq!(d.returns.as_deref(), Some("نص"));
        assert_eq!(d.examples[0], ("ج(١)".into(), Some("\"١\"".into())));
        assert_eq!(d.examples[1].1, None);
    }

    #[test]
    fn everything_public_in_the_library_is_documented() {
        let mut bad = String::new();
        for m in library() {
            if m.doc.is_empty() {
                bad += &format!("الوحدة «{}» بلا شرح في أولها\n", m.name);
            }
            for i in &m.items {
                if i.doc.about.is_empty() {
                    bad += &format!("{}.{}: بلا شرح\n", m.name, i.name);
                }
                if i.kind == Kind::Function && m.name != "اختبار" && i.doc.examples.is_empty()
                {
                    bad += &format!("{}.{}: بلا مثال\n", m.name, i.name);
                }
            }
        }
        assert!(bad.is_empty(), "\n{bad}");
    }

    #[test]
    fn hides_private_and_reads_heads() {
        let src = "## وحدة\n\n## تجمع.\nدالة اجمع(س، ص = ١، *باقي)\nأرجع س\nانتهى\nدالة _سر()\nتجاوز\nانتهى\n";
        let m = read("و", src, &[]).unwrap();
        assert_eq!(m.doc, "وحدة");
        assert_eq!(m.items.len(), 1);
        assert_eq!(m.items[0].head, "اجمع(س، ص = ١، *باقي)");
    }
}
