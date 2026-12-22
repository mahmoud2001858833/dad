//! المعلومات عند التمرير، ومساعدة التوقيع.

use crate::db::Db;
use crate::index::{To, What};
use crate::words;
use dad_ast::walk::{walk_stmt, Visitor};
use dad_ast::{ClassDecl, FuncDecl, ModuleId, Program, Stmt, StmtKind};
use dad_doc::{Doc, Item};
use dad_lexer::{normalize_ident, Token, TokenKind};
use dad_span::Span;
use dad_types::Signature;
use std::rc::Rc;

/// رأس الشيء كما يُكتب، وشرحه.
#[derive(Clone, Debug, Default)]
pub struct About {
    pub head: String,
    pub text: String,
}

impl About {
    pub fn markdown(&self) -> String {
        let head = format!("```dad\n{}\n```", self.head);
        match self.text.is_empty() {
            true => head,
            false => format!("{head}\n\n{}", self.text),
        }
    }
}

fn doc_text(d: &Doc) -> String {
    let mut out = vec![];
    if !d.about.is_empty() {
        out.push(d.about.clone());
    }
    if !d.params.is_empty() {
        let all = d.params.iter().map(|(n, t)| format!("- `{n}`: {t}"));
        out.push(format!(
            "**المعاملات**\n{}",
            all.collect::<Vec<_>>().join("\n")
        ));
    }
    out.extend(d.returns.iter().map(|r| format!("**ترجع:** {r}")));
    out.extend(d.errors.iter().map(|e| format!("**الأخطاء:** {e}")));
    if !d.examples.is_empty() {
        let all = d.examples.iter().map(|(code, shown)| match shown {
            Some(s) => format!("{code}  # {s}"),
            None => code.clone(),
        });
        let all: Vec<_> = all.collect();
        out.push(format!("```dad\n{}\n```", all.join("\n")));
    }
    out.join("\n\n")
}

fn item(i: &Item) -> About {
    About {
        head: i.head.clone(),
        text: doc_text(&i.doc),
    }
}

/// تعريف دالة أو صنف بمكان اسمه.
enum Decl {
    Func(Rc<FuncDecl>),
    Class(Box<ClassDecl>),
}

struct Finder {
    at: Span,
    found: Option<Decl>,
}

impl Visitor for Finder {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::FuncDecl(f) if f.name.is_some_and(|n| n.span == self.at) => {
                self.found = Some(Decl::Func(f.clone()));
            }
            StmtKind::ClassDecl(c) if c.name.span == self.at => {
                self.found = Some(Decl::Class(Box::new(c.clone())));
            }
            _ if self.found.is_none() => walk_stmt(self, s),
            _ => {}
        }
    }
}

fn find_decl(p: &Program, at: Span) -> Option<Decl> {
    let mut f = Finder { at, found: None };
    p.stmts.iter().for_each(|s| f.stmt(s));
    f.found
}

/// كل ما نعرفه عن شيء: رأسه وشرحه.
pub fn about(db: &mut Db, to: To, what: What) -> Option<About> {
    match to {
        To::Builtin(sym) => {
            let name = db.names.shown(sym).to_owned();
            if let Some(f) = db.natives.get(&(None, sym)) {
                return Some(About {
                    head: f.example.to_owned(),
                    text: words::about(&name).unwrap_or("").to_owned(),
                });
            }
            let plain = db.names.resolve(sym);
            let mut all = dad_runtime::HIERARCHY.iter();
            let (name, parent) = all.find(|(n, _)| normalize_ident(n) == plain)?;
            Some(About {
                head: match parent.is_empty() {
                    true => format!("صنف {name}"),
                    false => format!("صنف {name} يرث {parent}"),
                },
                text: "صنف أخطاء مدمج".into(),
            })
        }
        To::Method(ty, sym) => {
            let f = db.natives.get(&(Some(ty), sym));
            let head = f.map_or_else(|| db.names.shown(sym).to_owned(), |f| f.example.to_owned());
            Some(About {
                head,
                text: format!("دالة النوع `{ty}`"),
            })
        }
        To::Module(id) => {
            let head = format!("استورد {}", db.module(id).name);
            let text = db.docs(id).map(|d| d.doc.clone()).unwrap_or_default();
            Some(About { head, text })
        }
        To::Native(id, sym) => {
            let docs = db.docs(id)?;
            let plain = db.names.resolve(sym);
            let found = docs
                .items
                .iter()
                .find(|i| normalize_ident(&i.name) == plain);
            found.map(item)
        }
        To::At(at) => {
            let id = db.of_file(at.file)?;
            let name = db.sm.text(at).to_owned();
            if dad_loader::is_std(&db.source(id)?.name) {
                let docs = db.docs(id)?;
                let same = |i: &&Item| i.name == name;
                let inside = docs.items.iter().flat_map(|i| &i.members);
                let found = match what {
                    What::Method | What::Field => inside.clone().find(same),
                    _ => docs.items.iter().find(same),
                };
                if let Some(i) = found.or_else(|| inside.clone().find(same)) {
                    return Some(item(i));
                }
            }
            Some(own(db, id, at, what, &name))
        }
    }
}

/// شيء عرّفه المستخدم.
fn own(db: &Db, id: ModuleId, at: Span, what: What, name: &str) -> About {
    let line = |s: Span| {
        let text = db.sm.text(s);
        let words: Vec<_> = text.split_whitespace().collect();
        words.join(" ")
    };
    match find_decl(&db.program(id), at) {
        Some(Decl::Func(f)) => About {
            head: line(f.head),
            text: doc_text(&Doc::parse(f.doc.as_deref().unwrap_or(""))),
        },
        Some(Decl::Class(c)) => {
            let sig = db.inspect(id, |i| i.signature_at(at));
            let head = sig.map_or(name.to_owned(), |s| s.label());
            let parent = c.parent.as_ref().map(|p| format!(" يرث {}", line(p.span)));
            About {
                head: format!("صنف {head}{}", parent.unwrap_or_default()),
                text: doc_text(&Doc::parse(c.doc.as_deref().unwrap_or(""))),
            }
        }
        None => {
            let ty = db.inspect(id, |i| i.var(at).or_else(|| i.field_type(at)));
            let word = match what {
                What::Const => "ثابت",
                What::Param => "معامل",
                What::Field | What::Method => "خاصية",
                What::Module => "وحدة",
                _ => "متغير",
            };
            let ty = ty.map(|t| format!(": {t}")).unwrap_or_default();
            About {
                head: format!("{word} {name}{ty}"),
                text: String::new(),
            }
        }
    }
}

/// ما نعرضه حين يقف المؤشر عند `offset`، ومكانه.
pub fn hover(db: &mut Db, id: ModuleId, offset: usize) -> Option<(Span, String)> {
    let index = db.index(id);
    if let Some(o) = index.at(offset) {
        let a = about(db, o.near, o.what)?;
        return Some((o.span, a.markdown()));
    }
    let tokens = db.tokens(id);
    let t = tokens
        .iter()
        .find(|t| t.span.start as usize <= offset && offset < t.span.end as usize)?;
    let word = dad_lexer::keyword_text(&t.kind)?;
    let text = words::keyword(word)?;
    Some((t.span, format!("**{word}**: {text}")))
}

// ───── مساعدة التوقيع ─────

/// استدعاء مفتوح حول المؤشر.
struct Open {
    /// نهاية ما يُستدعى، وبداية القوس.
    callee: usize,
    paren: usize,
    /// كم فاصلة بعد القوس، والاسم إن كان المعامل الحالي مسمى.
    index: usize,
    named: Option<Span>,
    /// ما يغلق كل ما فُتح حتى القوس، ومعه القوس نفسه.
    closers: String,
}

/// ما يغلق الأقواس والنصوص المفتوحة عند `offset`، من الداخل إلى الخارج.
pub fn closers(src: &str, tokens: &[Token], offset: usize) -> String {
    let open = opened(src, tokens, offset);
    open.iter().rev().map(|(c, _)| *c).collect()
}

/// كل ما فُتح ولم يُغلق في الجملة: ما يغلقه، ورقم رمزه.
fn opened(src: &str, tokens: &[Token], offset: usize) -> Vec<(char, usize)> {
    let mut open = vec![];
    for (i, t) in tokens.iter().enumerate() {
        // آخر الملف له نهاية سطر بلا طول، وهي بعد المؤشر.
        if t.span.end as usize > offset || t.span.start as usize >= offset {
            break;
        }
        match t.kind {
            TokenKind::LParen => open.push((')', i)),
            TokenKind::LBracket => open.push((']', i)),
            TokenKind::LBrace | TokenKind::InterpStart => open.push(('}', i)),
            TokenKind::StrStart => {
                let quote = src[..t.span.end as usize].chars().next_back();
                open.push((quote.unwrap_or('"'), i));
            }
            TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
            | TokenKind::InterpEnd
            | TokenKind::StrEnd => {
                open.pop();
            }
            TokenKind::Newline => open.clear(),
            _ => {}
        }
    }
    open
}

fn open_call(src: &str, tokens: &[Token], offset: usize) -> Option<Open> {
    let open = opened(src, tokens, offset);
    let (last, at) = *open.last()?;
    if last != ')' || at == 0 {
        return None;
    }
    let before = &tokens[at - 1];
    let called = matches!(
        before.kind,
        TokenKind::Ident(_) | TokenKind::RParen | TokenKind::RBracket | TokenKind::KwSuper
    );
    // «دالة اجمع(» تعريف لا استدعاء.
    let defines = at >= 2 && tokens[at - 2].kind == TokenKind::KwFunc;
    if !called || defines || before.span.end != tokens[at].span.start {
        return None;
    }
    let (mut depth, mut index, mut start) = (0, 0, at + 1);
    let inside = tokens.iter().enumerate().skip(at + 1);
    for (i, t) in inside.take_while(|(_, t)| t.span.end as usize <= offset) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Comma if depth == 0 => {
                index += 1;
                start = i + 1;
            }
            _ => {}
        }
    }
    let named = match (tokens.get(start), tokens.get(start + 1)) {
        (Some(n), Some(eq)) if eq.kind == TokenKind::Eq && eq.span.end as usize <= offset => {
            Some(n.span)
        }
        _ => None,
    };
    Some(Open {
        callee: before.span.end as usize,
        paren: tokens[at].span.end as usize,
        index,
        named,
        closers: open.iter().rev().map(|(c, _)| *c).collect(),
    })
}

/// رأس مكتوب مثل «جذر(س، ص = ١)» إلى توقيع.
fn from_head(head: &str) -> Option<Signature> {
    let open = head.find('(')?;
    let close = head.rfind(')')?;
    let mut parts = vec![String::new()];
    let mut depth = 0;
    for c in head.get(open + 1..close)?.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '،' | ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(p) = parts.last_mut() {
            p.push(c);
        }
    }
    let params = parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
    let params: Vec<_> = params
        .map(|p| {
            let name = p.trim_start_matches('*').split(['=', ':']).next();
            (p.to_owned(), name.unwrap_or("").trim().to_owned())
        })
        .collect();
    Some(Signature {
        name: head[..open].to_owned(),
        rest: params.iter().position(|p| p.0.starts_with('*')),
        params,
        ret: None,
    })
}

pub struct Help {
    pub sig: Signature,
    pub active: Option<usize>,
    pub text: String,
}

pub fn signature(db: &mut Db, id: ModuleId, offset: usize) -> Option<Help> {
    db.refresh();
    let src = db.text(id).to_owned();
    let open = open_call(&src, &db.tokens(id), offset)?;
    let named = open.named.map(|s| normalize_ident(db.sm.text(s)));
    // نضع استدعاء فارغاً مكان الناقص، فيفهمه المحلل.
    let rest = src[offset..].find('\n').map_or(src.len(), |i| offset + i);
    let text = format!("{}{}{}", &src[..open.paren], open.closers, &src[rest..]);
    let end = open.callee as u32;
    let (sig, about) = db.suppose(vec![(id, text)], |db| {
        let sig = db.inspect(id, |i| i.call(end));
        let index = db.index(id);
        let o = index.occs.iter().find(|o| o.span.end == end).copied();
        (sig, o.and_then(|o| about(db, o.near, o.what)))
    });
    let builtin = about.as_ref().and_then(|a| from_head(&a.head));
    let sig = sig.or(builtin)?;
    let active = match named {
        Some(n) => sig.params.iter().position(|p| normalize_ident(&p.1) == n),
        None => match sig.rest {
            Some(rest) if open.index >= rest => Some(rest),
            _ => Some(open.index).filter(|i| *i < sig.params.len()),
        },
    };
    Some(Help {
        sig,
        active,
        text: about.map(|a| a.text).unwrap_or_default(),
    })
}
