//! قوالب الصفحات: HTML فيه `{{ قيمة }}` و`{% إذا ... %}`.
//!
//! القالب يُحلَّل مرة ويُحفظ، ويُعاد تحليله إن تغير ملفه. التعابير تعابير ضاد نفسها: يحللها محللها،
//! وملف القالب مسجل عنده، فالخطأ يظهر بسطره وعموده كأي خطأ. وقبل الحفظ نمر على الصفحة كلها ونحدد
//! لكل قيمة كيف تُكتب في مكانها ([`crate::html`]).

use crate::html::{self, Escape, Html};
use dad_ast::{ArgKind, Expr, ExprKind, IntLit, LogicOp, StmtKind, StrPart, UnOp};
use dad_diagnostics::{closest, Diagnostic, ErrorCode};
use dad_host::fs;
use dad_lexer::{normalize_ident, tokenize, TokenKind};
use dad_macros::dad_module;
use dad_runtime::bridge::Cx;
use dad_runtime::{bind, error, from_big, Args, Bounds, Eval, Named, Raise, Runtime, Spans, Value};
use dad_span::{FileId, Span, Symbol};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

enum Node {
    Text(String),
    Put(Expr, Escape),
    /// `{% خام س %}`
    Raw(Expr),
    If(Vec<(Option<Expr>, Vec<Node>)>, Span),
    For {
        names: Vec<Symbol>,
        at: Span,
        over: Expr,
        body: Vec<Node>,
    },
    Block {
        name: String,
        body: Vec<Node>,
        at: Span,
    },
    /// `{% الأصل %}`: ما في الكتلة نفسها من القالب الذي نمتد منه.
    Super(Span),
    Include(String, Span),
}

type Bad<T> = Result<T, Box<Raise>>;

fn wrong(at: Span, message: impl Into<String>, label: &str) -> Diagnostic {
    error(ErrorCode::TEMPLATE, message).label(at, label)
}

// ───── التحليل ─────

/// ملف واحد قبل وصله بغيره.
struct File {
    /// القالب الذي يمتد منه.
    base: Option<(String, Span)>,
    nodes: Vec<Node>,
}

struct Reader<'a> {
    rt: &'a mut Runtime,
    file: FileId,
    src: String,
    pos: usize,
    base: Option<(String, Span)>,
    /// كم كتلة مفتوحة حولنا.
    depth: usize,
}

/// بماذا انتهى جزء.
enum End {
    File,
    Close,
    Else(Option<Expr>, Span),
}

/// أعمق من هذا خطأ في القالب، لا حاجة.
const DEEPEST: usize = 64;

impl Reader<'_> {
    fn span(&self, from: usize, to: usize) -> Span {
        Span::new(self.file, from, to)
    }

    /// نهاية ما بين القوسين، مع تجاوز ما في النصوص.
    fn closing(&self, from: usize, end: &str) -> Option<usize> {
        let (mut quoted, mut skip, mut inner) = (false, false, 0);
        for (i, c) in self.src[from..].char_indices() {
            if skip {
                skip = false;
            } else if quoted && c == '\\' {
                skip = true;
            } else if c == '"' {
                quoted = !quoted;
            } else if quoted {
            } else if inner == 0 && self.src[from + i..].starts_with(end) {
                return Some(from + i);
            } else if c == '{' {
                // قاموس داخل التعبير.
                inner += 1;
            } else if c == '}' && inner > 0 {
                inner -= 1;
            }
        }
        None
    }

    /// نص بطول الملف، ليس فيه إلا هذا الجزء. فتبقى أماكن الأخطاء أماكنها في القالب.
    fn alone(&self, from: usize, to: usize, brackets: bool) -> String {
        let mut only = vec![b' '; self.src.len()];
        only[from..to].copy_from_slice(&self.src.as_bytes()[from..to]);
        if brackets {
            // قوسان، فلا يضر سطر جديد داخل التعبير.
            only[from - 1] = b'(';
            only[to] = b')';
        }
        String::from_utf8(only).unwrap_or_default()
    }

    fn expr(&mut self, from: usize, to: usize) -> Bad<Expr> {
        let at = self.span(from, to);
        if self.src[from..to].trim().is_empty() {
            return Err(wrong(at, "لا قيمة هنا", "اكتب اسماً أو تعبيراً")
                .help("مثل: {{ الاسم }}")
                .into());
        }
        let only = self.alone(from, to, true);
        let (tokens, mut diags) = tokenize(&only, self.file, &mut self.rt.names);
        let (program, more) = dad_parser::parse(tokens, &only, &mut self.rt.names);
        diags.extend(more);
        if let Some(d) = diags.into_iter().find(Diagnostic::is_error) {
            return Err(Box::<Raise>::from(d.at_runtime()).class("خطأ_قيمة"));
        }
        let mut stmts = program.stmts.into_iter();
        match (stmts.next().map(|s| s.kind), stmts.next()) {
            (Some(StmtKind::Expr(mut e)), None) => {
                // القوسان لنا لا للقالب، ومكانهما قد يكون في وسط حرف.
                let text = &self.src[from..to];
                let start = from + (text.len() - text.trim_start().len());
                e.span = self.span(start, start + text.trim().len());
                allowed(&e)?;
                Ok(e)
            }
            _ => Err(wrong(at, "المطلوب هنا قيمة واحدة", "ليست تعبيراً")
                .help("مثل: {{ الطالب.الاسم }}")
                .into()),
        }
    }

    /// نص ثابت بين علامتي اقتباس: اسم قالب.
    fn literal(&mut self, from: usize, to: usize, example: &str) -> Bad<(String, Span)> {
        let at = self.span(from, to);
        if !self.src[from..to].trim().is_empty() {
            if let ExprKind::Str(parts) = self.expr(from, to)?.kind {
                if let [StrPart::Text(t)] = &parts[..] {
                    return Ok((t.clone(), at));
                }
            }
        }
        Err(
            wrong(at, "المطلوب هنا اسم ملف بين علامتي اقتباس", "ليس اسماً ثابتاً")
                .help(format!("مثل: {example}"))
                .into(),
        )
    }

    /// العقد حتى نهاية هذا الجزء.
    fn body(&mut self, opened: Option<(Span, &str)>) -> Bad<(Vec<Node>, End)> {
        let mut out = vec![];
        if self.depth > DEEPEST {
            let at = opened.map_or(self.span(0, 0), |o| o.0);
            return Err(wrong(at, "أجزاء القالب متداخلة أكثر من اللازم", "هنا").into());
        }
        loop {
            let from = self.pos;
            let next = self.src[from..]
                .match_indices('{')
                .map(|(i, _)| from + i)
                .find(|i| matches!(self.src.as_bytes().get(i + 1), Some(b'{' | b'%' | b'#')));
            let Some(open) = next else {
                if let Some((at, what)) = opened {
                    return Err(wrong(at, format!("«{what}» ليس لها «انتهى»"), "بدأت هنا")
                        .help("اكتب بعد آخر ما فيها: {% انتهى %}")
                        .into());
                }
                out.push(Node::Text(self.src[from..].to_owned()));
                self.pos = self.src.len();
                return Ok((out, End::File));
            };
            let kind = self.src.as_bytes()[open + 1];
            let end = match kind {
                b'{' => "}}",
                b'%' => "%}",
                _ => "#}",
            };
            let close = match kind {
                b'#' => self.src[open + 2..].find(end).map(|i| open + 2 + i),
                _ => self.closing(open + 2, end),
            };
            let Some(close) = close else {
                let at = self.span(open, open + 2);
                return Err(wrong(at, format!("ينقص «{end}»"), "فُتح هنا ولم يُغلق").into());
            };
            let after = close + 2;
            if kind == b'{' {
                out.push(Node::Text(self.src[from..open].to_owned()));
                out.push(Node::Put(self.expr(open + 2, close)?, Escape::None));
                self.pos = after;
                continue;
            }
            // وسم وحده في سطره لا يترك سطراً فارغاً في الصفحة.
            let line = self.src[..open].rfind('\n').map_or(0, |i| i + 1);
            let rest = &self.src[after..];
            let left = rest.find('\n').map_or(rest.len(), |i| i + 1);
            let only = line >= from
                && self.src[line..open].trim().is_empty()
                && rest[..left].trim().is_empty();
            let (text_end, start) = if only {
                (line, after + left)
            } else {
                (open, after)
            };
            out.push(Node::Text(self.src[from..text_end].to_owned()));
            self.pos = start;
            if kind == b'#' {
                continue;
            }
            if let Some(end) = self.tag(open, close, &mut out, opened.is_some())? {
                return Ok((out, end));
            }
        }
    }

    /// أول كلمة بعد `from`، بشكلها المطبَّع، ومكان نهايتها.
    fn word(&self, from: usize, to: usize) -> (String, usize) {
        let text = &self.src[from..to];
        let start = from + (text.len() - text.trim_start().len());
        let ends = |c: char| c.is_whitespace() || c == '"' || c == '(';
        let len = self.src[start..to].find(ends).unwrap_or(to - start);
        (normalize_ident(&self.src[start..start + len]), start + len)
    }

    fn tag(
        &mut self,
        open: usize,
        close: usize,
        out: &mut Vec<Node>,
        inside: bool,
    ) -> Bad<Option<End>> {
        let whole = self.span(open, close + 2);
        let (word, rest) = self.word(open + 2, close);
        let nothing_after = |me: &Self, from: usize| -> Bad<()> {
            if me.src[from..close].trim().is_empty() {
                return Ok(());
            }
            Err(wrong(me.span(from, close), "لا شيء بعد هذه الكلمة", "احذف هذا").into())
        };
        match word.as_str() {
            "اذا" => {
                let mut branches = vec![];
                let mut cond = Some(self.expr(rest, close)?);
                loop {
                    let last = cond.is_none();
                    let (body, end) = self.nested(whole, "إذا")?;
                    branches.push((cond, body));
                    match end {
                        End::Else(_, at) if last => {
                            return Err(wrong(at, "بعد «وإلا» لا يأتي فرع آخر", "هنا").into());
                        }
                        End::Else(next, _) => cond = next,
                        _ => break,
                    }
                }
                out.push(Node::If(branches, whole));
            }
            "والا" => {
                if !inside {
                    return Err(wrong(whole, "«وإلا» بلا «إذا» قبلها", "هنا").into());
                }
                let (next, after) = self.word(rest, close);
                if next == "اذا" {
                    let cond = self.expr(after, close)?;
                    return Ok(Some(End::Else(Some(cond), whole)));
                }
                nothing_after(self, rest)?;
                return Ok(Some(End::Else(None, whole)));
            }
            "انتهي" => {
                nothing_after(self, rest)?;
                if !inside {
                    return Err(wrong(whole, "«انتهى» زائدة", "لا شيء مفتوح قبلها").into());
                }
                return Ok(Some(End::Close));
            }
            "لكل" => {
                let (names, at, from) = self.targets(rest, close, whole)?;
                let over = self.expr(from, close)?;
                let body = self.closed(whole, "لكل")?;
                out.push(Node::For {
                    names,
                    at,
                    over,
                    body,
                });
            }
            "كتله" | "كتلة" => {
                let (name, after) = self.word(rest, close);
                nothing_after(self, after)?;
                if name.is_empty() {
                    return Err(wrong(whole, "الكتلة بلا اسم", "هنا")
                        .help("مثل: {% كتلة المحتوى %}")
                        .into());
                }
                let body = self.closed(whole, "كتلة")?;
                out.push(Node::Block {
                    name,
                    body,
                    at: whole,
                });
            }
            "الاصل" => {
                nothing_after(self, rest)?;
                out.push(Node::Super(whole));
            }
            "ضمن" => {
                let (name, at) = self.literal(rest, close, "{% ضمّن \"بطاقة.html\" %}")?;
                out.push(Node::Include(name, at));
            }
            "يمتد" => {
                let first = |n: &Node| matches!(n, Node::Text(t) if t.trim().is_empty());
                if inside || self.base.is_some() || !out.iter().all(first) {
                    return Err(wrong(whole, "«يمتد» مكانها أول الملف، ومرة واحدة", "هنا").into());
                }
                self.base = Some(self.literal(rest, close, "{% يمتد \"أساس.html\" %}")?);
            }
            "خام" => out.push(Node::Raw(self.expr(rest, close)?)),
            _ => {
                const TAGS: &[&str] = &[
                    "إذا",
                    "وإلا",
                    "لكل",
                    "انتهى",
                    "كتلة",
                    "يمتد",
                    "ضمّن",
                    "خام",
                    "الأصل",
                ];
                let d = wrong(whole, format!("لا يعرف القالب «{word}»"), "هنا");
                return Err(match closest(&word, TAGS.iter().copied()) {
                    Some(t) => d.help(format!("هل تقصد «{t}»؟")),
                    None => d.help(format!(
                        "ما يعرفه: {}. ولكتابة قيمة: {{{{ الاسم }}}}",
                        TAGS.join("، ")
                    )),
                }
                .into());
            }
        }
        Ok(None)
    }

    fn nested(&mut self, at: Span, what: &str) -> Bad<(Vec<Node>, End)> {
        self.depth += 1;
        let made = self.body(Some((at, what)))?;
        self.depth -= 1;
        Ok(made)
    }

    fn closed(&mut self, at: Span, what: &str) -> Bad<Vec<Node>> {
        match self.nested(at, what)? {
            (_, End::Else(_, at)) => {
                Err(wrong(at, format!("«وإلا» لا تأتي مع «{what}»"), "هنا").into())
            }
            (body, _) => Ok(body),
        }
    }

    /// أسماء حلقة «لكل»، ومكان ما بعد «في».
    fn targets(&mut self, from: usize, to: usize, whole: Span) -> Bad<(Vec<Symbol>, Span, usize)> {
        let only = self.alone(from, to, false);
        let (tokens, _) = tokenize(&only, self.file, &mut self.rt.names);
        let mut names = vec![];
        let mut name_next = true;
        let mut at = None;
        for t in tokens {
            match t.kind {
                TokenKind::Ident(s) if name_next => {
                    names.push(s);
                    at = Some(at.map_or(t.span, |a: Span| a.to(t.span)));
                    name_next = false;
                }
                TokenKind::Comma if !name_next => name_next = true,
                TokenKind::KwIn if !name_next => {
                    return Ok((names, at.unwrap_or(whole), t.span.end as usize));
                }
                _ => break,
            }
        }
        Err(wrong(whole, "«لكل» غير مكتملة", "ينقصها اسم، أو «في»")
            .help("مثل: {% لكل طالب في الطلاب %}، أو: {% لكل الاسم، العلامة في العلامات.عناصر() %}")
            .into())
    }
}

/// ما لا معنى له في صفحة، أو يحتاج نطاقاً ليس عندنا.
fn allowed(e: &Expr) -> Bad<()> {
    let all = |items: &mut dyn Iterator<Item = &Expr>| -> Bad<()> {
        for e in items {
            allowed(e)?;
        }
        Ok(())
    };
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_) => Ok(()),
        ExprKind::Str(parts) => all(&mut parts.iter().filter_map(|p| match p {
            StrPart::Expr(e) => Some(e),
            StrPart::Text(_) => None,
        })),
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Logical { lhs, rhs, .. } => {
            all(&mut [&**lhs, rhs].into_iter())
        }
        ExprKind::Unary { expr, .. } => allowed(expr),
        ExprKind::Compare { first, rest } => {
            allowed(first)?;
            all(&mut rest.iter().map(|(_, e)| e))
        }
        ExprKind::Call { callee, args } => {
            allowed(callee)?;
            all(&mut args.iter().map(|a| &a.value))
        }
        ExprKind::Attr { obj, .. } => allowed(obj),
        ExprKind::Index { obj, index } => all(&mut [&**obj, index].into_iter()),
        ExprKind::Slice {
            obj,
            start,
            end,
            step,
        } => {
            allowed(obj)?;
            all(&mut [start, end, step].into_iter().flatten().map(|b| &**b))
        }
        ExprKind::List(items) | ExprKind::Tuple(items) => all(&mut items.iter()),
        ExprKind::Dict(pairs) => all(&mut pairs.iter().flat_map(|(k, v)| [k, v])),
        ExprKind::IfExpr { cond, then, else_ } => all(&mut [&**cond, then, else_].into_iter()),
        _ => Err(wrong(e.span, "هذا لا يُكتب داخل قالب", "هنا")
            .help("احسبه في برنامجك، ثم أعطِ القالب الناتج باسم")
            .into()),
    }
}

// ───── الوصل ─────

/// هل تغير الملف منذ قرأناه؟
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// قالب كامل: لا يمتد من شيء ولا يضمّن شيئاً.
struct Page {
    nodes: Vec<Node>,
    files: Vec<(PathBuf, Stamp)>,
}

impl Page {
    fn fresh(&self) -> bool {
        self.files.iter().all(|(p, s)| stamp(p) == *s)
    }
}

struct Maker<'c, 'a, 'b> {
    cx: &'c mut Cx<'a, 'b>,
    root: PathBuf,
    files: Vec<(PathBuf, Stamp)>,
    /// ما نحن داخله الآن، فلا يضمّن قالب نفسه.
    chain: Vec<String>,
}

/// الكتل التي أعاد القالب كتابتها، الأقرب إليه أولاً.
type Blocks = HashMap<String, Vec<Vec<Node>>>;

impl Maker<'_, '_, '_> {
    /// `at` مكان ذكره، أو None إن طلبه البرنامج.
    fn read(&mut self, name: &str, at: Option<Span>) -> Bad<File> {
        let blame = |cx: &Cx, m: String, l: &str| match at {
            Some(at) => wrong(at, m, l),
            None => cx.error(ErrorCode::TEMPLATE, m, l),
        };
        let part = |p: &str| p.is_empty() || p.starts_with('.');
        if name.contains(['\\', ':', '\0']) || name.split('/').any(part) {
            let m = format!("«{name}» لا يصلح اسماً لقالب");
            return Err(blame(self.cx, m, "هنا")
                .help("الاسم يبدأ من مجلد القوالب، مثل: \"طلاب/قائمة.html\"")
                .into());
        }
        if self.chain.iter().any(|n| n == name) {
            let m = format!("القالب «{name}» يصل إلى نفسه");
            return Err(blame(self.cx, m, "هنا")
                .note(format!("الطريق: {} ← {name}", self.chain.join(" ← ")))
                .into());
        }
        let path = self.root.join(name);
        let known = stamp(&path);
        let bytes = fs::read(&path).map_err(|e| {
            let mut r = crate::os::failed(self.cx, "قراءة", &path, &e);
            if let (Some(at), dad_runtime::What::Native { diag, .. }) = (at, &mut r.what) {
                **diag = diag.as_ref().clone().secondary(at, "ذُكر هنا");
            }
            r
        })?;
        let Ok(src) = String::from_utf8(bytes) else {
            let m = format!("القالب «{name}» ليس بترميز UTF-8");
            return Err(blame(self.cx, m, "هنا").into());
        };
        self.files.push((path.clone(), known));
        let src = src.strip_prefix('\u{feff}').unwrap_or(&src).to_owned();
        // الشرطة نفسها على كل الأنظمة.
        let root = self.root.to_string_lossy();
        parse(
            self.cx.rt,
            &format!("{}/{name}", root.trim_end_matches('/')),
            src,
        )
    }

    fn page(&mut self, name: &str, at: Option<Span>, mut blocks: Blocks) -> Bad<Vec<Node>> {
        let file = self.read(name, at)?;
        self.chain.push(name.to_owned());
        let made = match file.base {
            None => self.join(file.nodes, &mut blocks),
            Some((base, at)) => {
                for n in file.nodes {
                    match n {
                        Node::Block { name, body, .. } => {
                            blocks.entry(name).or_default().push(body);
                        }
                        Node::Text(t) if t.trim().is_empty() => {}
                        n => {
                            let at = place(&n).unwrap_or(at);
                            return Err(wrong(
                                at,
                                "ما خارج الكتل لا يظهر في قالب يمتد من غيره",
                                "ضعه في كتلة",
                            )
                            .help("مثل: {% كتلة المحتوى %} ... {% انتهى %}")
                            .into());
                        }
                    }
                }
                self.page(&base, Some(at), blocks)
            }
        };
        self.chain.pop();
        made
    }

    fn join(&mut self, nodes: Vec<Node>, blocks: &mut Blocks) -> Bad<Vec<Node>> {
        let mut out = vec![];
        for n in nodes {
            match n {
                Node::Include(name, at) => {
                    out.extend(self.page(&name, Some(at), Blocks::new())?);
                }
                Node::Block { name, body, at } => {
                    // الأقرب إلى القالب المطلوب يغلب، وما بعده لـ «الأصل».
                    let mut all = blocks.remove(&name).unwrap_or_default();
                    all.push(body);
                    all.reverse();
                    let mut made: Option<Vec<Node>> = None;
                    for body in all {
                        let mut parent = made.take();
                        let body = supers(body, &mut parent, at)?;
                        made = Some(self.join(body, blocks)?);
                    }
                    out.extend(made.unwrap_or_default());
                }
                Node::If(branches, at) => {
                    let mut made = vec![];
                    for (cond, body) in branches {
                        made.push((cond, self.join(body, blocks)?));
                    }
                    out.push(Node::If(made, at));
                }
                Node::For {
                    names,
                    at,
                    over,
                    body,
                } => out.push(Node::For {
                    names,
                    at,
                    over,
                    body: self.join(body, blocks)?,
                }),
                Node::Super(at) => {
                    return Err(wrong(at, "«الأصل» مكانها داخل كتلة أعدت كتابتها", "هنا").into());
                }
                n => out.push(n),
            }
        }
        Ok(out)
    }
}

fn place(n: &Node) -> Option<Span> {
    match n {
        Node::Text(_) => None,
        Node::Put(e, _) | Node::Raw(e) => Some(e.span),
        Node::If(_, at) | Node::Super(at) | Node::Include(_, at) => Some(*at),
        Node::For { at, .. } | Node::Block { at, .. } => Some(*at),
    }
}

/// يضع ما في كتلة الأب مكان «الأصل»، مرة واحدة.
fn supers(nodes: Vec<Node>, parent: &mut Option<Vec<Node>>, block: Span) -> Bad<Vec<Node>> {
    let mut out = vec![];
    for n in nodes {
        match n {
            Node::Super(at) => match parent.take() {
                Some(p) => out.extend(p),
                None => {
                    return Err(wrong(at, "لا أصل لهذه الكتلة، أو ذُكر من قبل", "هنا")
                        .secondary(block, "الكتلة")
                        .into())
                }
            },
            Node::If(branches, at) => {
                let mut made = vec![];
                for (c, body) in branches {
                    made.push((c, supers(body, parent, block)?));
                }
                out.push(Node::If(made, at));
            }
            Node::For {
                names,
                at,
                over,
                body,
            } => out.push(Node::For {
                names,
                at,
                over,
                body: supers(body, parent, block)?,
            }),
            n => out.push(n),
        }
    }
    Ok(out)
}

fn parse(rt: &mut Runtime, name: &str, src: String) -> Bad<File> {
    let file = rt.sm.add(name, src.as_str());
    let mut r = Reader {
        rt,
        file,
        src,
        pos: 0,
        base: None,
        depth: 0,
    };
    let (nodes, _) = r.body(None)?;
    Ok(File {
        base: r.base,
        nodes,
    })
}

/// يحدد لكل قيمة كيف تُكتب في مكانها.
fn place_values(nodes: &mut [Node], mut html: Html) -> Bad<Html> {
    for n in nodes {
        match n {
            Node::Text(t) => html.feed(t),
            Node::Put(e, how) => {
                *how = html
                    .put()
                    .map_err(|(why, help)| wrong(e.span, why, "هذه القيمة").help(help))?;
            }
            Node::Raw(e) => {
                html.pause();
                if !html.between() {
                    return Err(wrong(e.span, "«خام» مكانها بين الوسوم وحده", "هنا")
                        .help("داخل الوسم وفي الخصائص استعمل {{ }}")
                        .into());
                }
            }
            Node::If(branches, at) => {
                html.pause();
                let mut met = branches
                    .iter()
                    .all(|(c, _)| c.is_some())
                    .then(|| html.clone());
                for (_, body) in branches {
                    let end = place_values(body, html.clone())?;
                    met = Some(match met {
                        None => end,
                        Some(m) => m.meet(end).ok_or_else(|| {
                            wrong(*at, "فروع «إذا» تنتهي في أماكن مختلفة من HTML", "هنا")
                                .help("ما يُفتح في فرع من وسم أو علامة اقتباس يُغلق فيه")
                        })?,
                    });
                }
                html = met.unwrap_or(html);
            }
            Node::For { body, at, .. } => {
                html.pause();
                // المكان عند بداية الدورة الثانية هو نهاية الأولى.
                for _ in 0..2 {
                    let end = place_values(body, html.clone())?;
                    html = html.meet(end).ok_or_else(|| {
                        wrong(*at, "الحلقة تنتهي في مكان من HTML غير الذي بدأت فيه", "هنا")
                            .help("ما يُفتح داخل الحلقة من وسم أو علامة اقتباس يُغلق فيها")
                    })?;
                }
            }
            Node::Block { .. } | Node::Super(_) | Node::Include(..) => {}
        }
    }
    html.pause();
    Ok(html)
}

// ───── العرض ─────

struct Render<'c, 'a, 'b> {
    cx: &'c mut Cx<'a, 'b>,
    values: HashMap<Symbol, Value>,
    /// أسماء الحلقات، الأعمق آخراً.
    inner: Vec<(Symbol, Value)>,
    out: String,
}

impl Render<'_, '_, '_> {
    fn all(&mut self, nodes: &[Node]) -> Eval<()> {
        for n in nodes {
            match n {
                Node::Text(t) => self.out.push_str(t),
                Node::Raw(e) => {
                    let v = self.eval(e)?;
                    if !matches!(v, Value::Null) {
                        self.out.push_str(&self.cx.rt.show(&v, e.span)?);
                    }
                }
                Node::Put(e, how) => {
                    let v = self.eval(e)?;
                    self.put(&v, *how, e.span)?;
                }
                Node::If(branches, _) => {
                    for (cond, body) in branches {
                        let yes = match cond {
                            Some(c) => self.condition(c)?,
                            None => true,
                        };
                        if yes {
                            self.all(body)?;
                            break;
                        }
                    }
                }
                Node::For {
                    names,
                    at,
                    over,
                    body,
                } => {
                    let v = self.eval(over)?;
                    let mut it = self.cx.rt.iterate(&v, over.span, true)?;
                    let outer = self.inner.len();
                    let mut turns = || -> Eval<()> {
                        while let Some(v) = self.cx.rt.advance(&mut it, over.span)? {
                            self.cx.rt.step(over.span)?;
                            match &names[..] {
                                [one] => self.inner.push((*one, v)),
                                _ => {
                                    let n = names.len();
                                    let parts = self.cx.rt.spread(&v, n, *at, over.span)?;
                                    self.inner.extend(names.iter().copied().zip(parts));
                                }
                            }
                            self.all(body)?;
                            self.inner.truncate(outer);
                        }
                        Ok(())
                    };
                    let done = turns();
                    it.release();
                    done?;
                }
                Node::Block { .. } | Node::Super(_) | Node::Include(..) => {}
            }
        }
        Ok(())
    }

    fn put(&mut self, v: &Value, how: Escape, at: Span) -> Eval<()> {
        let shown = match how {
            Escape::Json => crate::json::encoded(self.cx, v)?,
            _ if matches!(v, Value::Null) => return Ok(()),
            Escape::Text | Escape::None => self.cx.rt.show(v, at)?,
            // المتصفح لا يفهم في الخصائص والروابط إلا الأرقام 123.
            _ => {
                let before = self.cx.rt.western();
                self.cx.rt.set_western(true);
                let shown = self.cx.rt.show(v, at);
                self.cx.rt.set_western(before);
                shown?
            }
        };
        html::write(&mut self.out, &shown, how);
        Ok(())
    }

    fn condition(&mut self, e: &Expr) -> Eval<bool> {
        let v = self.eval(e)?;
        self.cx.rt.boolean(&v, e.span)
    }

    fn name(&mut self, sym: Symbol, at: Span) -> Eval<Value> {
        let inner = self.inner.iter().rev().find(|(n, _)| *n == sym);
        if let Some(v) = inner.map(|(_, v)| v).or_else(|| self.values.get(&sym)) {
            return Ok(*v);
        }
        if let Some(v) = self.cx.rt.builtin(sym) {
            return Ok(v);
        }
        let names = &self.cx.rt.names;
        let shown = names.shown(sym);
        let given: Vec<_> = self.values.keys().map(|s| names.shown(*s)).collect();
        let d = wrong(at, format!("«{shown}» لم يُعطَ للقالب"), "اسم غير معروف");
        Err(match closest(shown, given) {
            Some(near) => d.help(format!("هل تقصد «{near}»؟")),
            None => d.help(format!("أعطه عند العرض: ....اعرض(\"...\"، {shown} = ...)")),
        }
        .into())
    }

    fn eval(&mut self, e: &Expr) -> Eval<Value> {
        self.cx.rt.enter(e.span)?;
        let v = self.compute(e);
        self.cx.rt.depth -= 1;
        v
    }

    fn many(&mut self, items: &[Expr]) -> Eval<Vec<Value>> {
        items.iter().map(|e| self.eval(e)).collect()
    }

    fn compute(&mut self, e: &Expr) -> Eval<Value> {
        Ok(match &e.kind {
            ExprKind::Int(IntLit::Small(n)) => Value::Int(*n),
            ExprKind::Int(IntLit::Big(s)) => from_big(s.parse().unwrap_or_default()),
            ExprKind::Float(v) => Value::Float(*v),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Name(n) => self.name(n.sym, n.span)?,
            ExprKind::Str(parts) => {
                let mut out = String::new();
                for p in parts {
                    match p {
                        StrPart::Text(t) => out.push_str(t),
                        StrPart::Expr(e) => {
                            let v = self.eval(e)?;
                            out.push_str(&self.cx.rt.show(&v, e.span)?);
                        }
                    }
                }
                Value::text(out)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (a, b) = (self.eval(lhs)?, self.eval(rhs)?);
                self.cx.rt.binary(*op, &a, &b, lhs.span, rhs.span)?
            }
            ExprKind::Unary {
                op: UnOp::Not,
                expr,
            } => Value::Bool(!self.condition(expr)?),
            ExprKind::Unary { op, expr } => {
                let v = self.eval(expr)?;
                let negative = *op == UnOp::Neg;
                self.cx.rt.negate(&v, negative, expr.span, e.span)?
            }
            ExprKind::Logical { op, lhs, rhs } => {
                let a = self.condition(lhs)?;
                let done = a == (*op == LogicOp::Or);
                Value::Bool(if done { a } else { self.condition(rhs)? })
            }
            ExprKind::Compare { first, rest } => {
                let (mut left, mut at) = (self.eval(first)?, first.span);
                for (i, (op, right)) in rest.iter().enumerate() {
                    let v = self.eval(right)?;
                    let r = self.cx.rt.compared(*op, &left, &v, at, right.span)?;
                    if i + 1 == rest.len() {
                        return Ok(r);
                    }
                    if !self.cx.rt.boolean(&r, at)? {
                        return Ok(Value::Bool(false));
                    }
                    (left, at) = (v, right.span);
                }
                left
            }
            ExprKind::IfExpr { cond, then, else_ } => {
                let yes = self.condition(cond)?;
                self.eval(if yes { then } else { else_ })?
            }
            ExprKind::Call { callee, args } => self.call(callee, args, e.span)?,
            ExprKind::Attr { obj, name } => {
                let o = self.eval(obj)?;
                bind(self.cx.rt.method(&o, (name.sym, name.span), obj.span)?)
            }
            ExprKind::Index { obj, index } => {
                let (o, i) = (self.eval(obj)?, self.eval(index)?);
                self.cx.rt.index(&o, &i, obj.span, index.span)?
            }
            ExprKind::Slice {
                obj,
                start,
                end,
                step,
            } => {
                let o = self.eval(obj)?;
                let mut b: Bounds = [None; 3];
                for (slot, e) in b.iter_mut().zip([start, end, step]) {
                    if let Some(e) = e {
                        let v = self.eval(e)?;
                        *slot = self.cx.rt.bound(&v, e.span)?;
                    }
                }
                self.cx.rt.check_step(&b, e.span)?;
                self.cx.rt.slice(&o, b, obj.span)?
            }
            ExprKind::List(items) => Value::list(self.many(items)?),
            ExprKind::Tuple(items) => Value::tuple(self.many(items)?),
            ExprKind::Dict(pairs) => {
                let mut all = dad_runtime::Map::default();
                for (k, v) in pairs {
                    let key = self.eval(k)?;
                    let key = self.cx.rt.key(&key, k.span)?;
                    let v = self.eval(v)?;
                    all.insert(key, v);
                }
                Value::Dict(dad_runtime::Shared::new(all))
            }
            // ما عداها رُفض عند التحليل.
            _ => Value::Null,
        })
    }

    fn call(&mut self, callee: &Expr, args: &[dad_ast::Arg], span: Span) -> Eval<Value> {
        let (func, this) = match &callee.kind {
            ExprKind::Attr { obj, name } => {
                let o = self.eval(obj)?;
                self.cx.rt.method(&o, (name.sym, name.span), obj.span)?
            }
            _ => (self.eval(callee)?, None),
        };
        let mut positional = vec![];
        let mut spans = vec![];
        let mut named: Vec<Named> = vec![];
        for a in args {
            let v = self.eval(&a.value)?;
            let at = a.value.span;
            match a.kind {
                ArgKind::Positional => {
                    positional.push(v);
                    spans.push(at);
                }
                ArgKind::Named(n) => named.push((n.sym, v, n.span)),
                ArgKind::Star => {
                    positional.extend(self.cx.rt.collect(&v, at)?);
                    spans.resize(positional.len(), at);
                }
                ArgKind::DoubleStar => self.cx.rt.spread_named(&v, at, &mut named)?,
            }
        }
        let given = Args {
            span,
            name: callee.span,
            this: Value::Unset,
            positional: &positional,
            spans: Spans::Each(&spans),
            named: &named,
        };
        self.cx.rt.call_with(&func, this, given)
    }
}

fn render(cx: &mut Cx, page: &Page, given: &[Value]) -> Eval<String> {
    let mut values = HashMap::new();
    for given in given {
        let Value::Dict(d) = given else { continue };
        for (k, v) in d.data.borrow().iter() {
            if let Some(name) = k.value.as_str() {
                values.insert(cx.rt.sym(&normalize_ident(&name)), *v);
            }
        }
    }
    let mut r = Render {
        cx,
        values,
        inner: vec![],
        out: String::new(),
    };
    r.all(&page.nodes)?;
    Ok(r.out)
}

/// مجلد قوالب، وما حُلّل منه.
struct Folder {
    root: PathBuf,
    pages: HashMap<String, Rc<Page>>,
}

/// HTML ما لم يكن الاسم لنوع آخر معروف من النصوص.
fn is_html(name: &str) -> bool {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    !matches!(end.as_deref(), Some("txt" | "md" | "csv"))
}

/// أكثر ما نحفظ من قوالب مكتوبة في البرنامج نفسه.
const KEPT: usize = 256;

thread_local! {
    static WRITTEN: RefCell<HashMap<String, Rc<Page>>> = RefCell::default();
}

fn from_folder(cx: &mut Cx, root: PathBuf, name: &str) -> Bad<Page> {
    let mut m = Maker {
        cx,
        root,
        files: vec![],
        chain: vec![],
    };
    let mut nodes = m.page(name, None, Blocks::new())?;
    if is_html(name) {
        place_values(&mut nodes, Html::new())?;
    }
    Ok(Page {
        nodes,
        files: m.files,
    })
}

fn from_text(cx: &mut Cx, text: &str) -> Bad<Page> {
    let file = parse(cx.rt, "<قالب>", text.to_owned())?;
    let far = file.base.map(|b| b.1);
    let far = far.or_else(|| {
        let mut all = file.nodes.iter();
        all.find_map(|n| match n {
            Node::Include(_, at) => Some(*at),
            _ => None,
        })
    });
    if let Some(at) = far {
        return Err(wrong(at, "قالب مكتوب في البرنامج لا يصل إلى ملف آخر", "هنا")
            .help("ضعه في مجلد القوالب، واعرضه من هناك")
            .into());
    }
    let mut m = Maker {
        cx,
        root: PathBuf::new(),
        files: vec![],
        chain: vec![],
    };
    let mut nodes = m.join(file.nodes, &mut Blocks::new())?;
    place_values(&mut nodes, Html::new())?;
    Ok(Page {
        nodes,
        files: vec![],
    })
}

#[dad_module("_قوالب")]
mod module {
    use super::*;
    use dad_runtime::bridge::PathArg;
    use dad_runtime::{Gc, Handle};

    /// مجلد قوالب.
    #[dad_function("_افتح")]
    fn open(_cx: &mut Cx, #[ar("المجلد")] root: PathArg) -> Eval<Value> {
        let folder = Folder {
            root: root.0,
            pages: HashMap::new(),
        };
        Ok(Handle::holding("قوالب", folder))
    }

    /// يعرض قالباً من المجلد. القيم قائمة قواميس، والأخير يغلب.
    #[dad_function("_اعرض")]
    fn show(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("القالب")] name: Value,
        #[ar("القيم")] values: Vec<Value>,
    ) -> Eval<String> {
        let Some(name) = name.as_str().map(|s| s.to_owned()) else {
            let d = cx.error(ErrorCode::TEMPLATE, "اسم القالب نص", "هنا");
            return Err(Box::<Raise>::from(d).class("خطأ_نوع"));
        };
        let (root, known) = cx.handle(h, "المجلد مغلق", |f: &mut Folder| {
            (f.root.clone(), f.pages.get(&name).cloned())
        })?;
        let page = match known.filter(|p| p.fresh()) {
            Some(p) => p,
            None => {
                let made = Rc::new(from_folder(cx, root, &name)?);
                let keep = made.clone();
                h.with(|f: &mut Folder| f.pages.insert(name, keep));
                made
            }
        };
        render(cx, &page, &values)
    }

    /// يعرض قالباً مكتوباً في البرنامج.
    #[dad_function("_اعرض_نص")]
    fn show_text(
        cx: &mut Cx,
        #[ar("القالب")] text: Value,
        #[ar("القيم")] values: Value,
    ) -> Eval<String> {
        let Some(text) = text.as_str().map(|s| s.to_owned()) else {
            let d = cx.error(ErrorCode::TEMPLATE, "القالب نص", "هنا");
            return Err(Box::<Raise>::from(d).class("خطأ_نوع"));
        };
        let known = WRITTEN.with_borrow(|w| w.get(&text).cloned());
        let page = match known {
            Some(p) => p,
            None => {
                let made = Rc::new(from_text(cx, &text)?);
                WRITTEN.with_borrow_mut(|w| {
                    if w.len() >= KEPT {
                        w.clear();
                    }
                    w.insert(text, made.clone());
                });
                made
            }
        };
        render(cx, &page, &[values])
    }
}

pub use module::MODULE;
