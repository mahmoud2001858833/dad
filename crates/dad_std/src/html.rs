//! أين تقع القيمة في صفحة HTML، وكيف تُكتب هناك فلا تصبح شيفرة.
//!
//! القيمة الواحدة خطرها يختلف بمكانها: `"` لا تضر بين وسمين وتخرج من خاصية، و`javascript:` لا تضر
//! في نص وتعمل في رابط. لذلك نتابع نص القالب محرفاً محرفاً كما يقرؤه المتصفح، ونسأل عند كل قيمة.

/// كيف تُكتب القيمة.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    /// ملف ليس HTML.
    None,
    Text,
    Attr,
    /// رابط كامل، أو بدايته.
    Url,
    /// بعد شرطة هي أول الرابط. شرطة ثانية تجعل ما بعدها اسم موقع آخر.
    Root,
    Path,
    Query,
    Css,
    Json,
}

/// وسم مفتوح: اسمه، وهل كُتب نوعه، وهل نوعه JSON.
#[derive(Clone, Debug, PartialEq, Default)]
struct Tag {
    name: String,
    closing: bool,
    typed: bool,
    json: bool,
}

/// قيمة وضعها القالب داخل خاصية، في `seen`.
const PUT: char = '\u{1}';
/// بداية قيمة الخاصية تكفي لنعرف مكاننا فيها.
const KEPT: usize = 64;

#[derive(Clone, Debug, PartialEq)]
enum At {
    Text,
    /// بعد `<`، ولا نعرف ما هو.
    Open(String),
    /// كم `-` متتالية وصلنا.
    Comment(usize),
    /// `<!doctype ...>`
    Markup,
    Name(Tag),
    Inside(Tag),
    Attr(Tag, String),
    After(Tag, String),
    Equals(Tag, String),
    Bare(Tag),
    Value {
        tag: Tag,
        name: String,
        quote: char,
        seen: String,
    },
    /// ما لا يُقرأ وسوماً حتى يُغلق: script وstyle وtextarea وtitle.
    Until {
        tag: Tag,
        tail: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Html(At);

/// لماذا لا تصلح القيمة هنا، وما البديل.
pub type Refused = (&'static str, &'static str);

const LINKS: &[&str] = &[
    "href",
    "src",
    "action",
    "formaction",
    "poster",
    "cite",
    "data",
    "xlink:href",
    "background",
    "ping",
    "srcset",
    "manifest",
    "longdesc",
];
/// وسوم يعمل ما في رابطها داخل صفحتنا، فلا يختاره زائر.
const LOADS: &[&str] = &["script", "base", "object", "embed", "link"];
const CODE: &[&str] = &["javascript:", "vbscript:", "data:"];

impl Html {
    pub fn new() -> Self {
        Html(At::Text)
    }

    pub fn feed(&mut self, text: &str) {
        for c in text.chars() {
            self.0 = std::mem::replace(&mut self.0, At::Text).next(c);
        }
    }

    /// قبل كل وسم للقالب: اسم الخاصية انتهى، فما بعده غيره.
    pub fn pause(&mut self) {
        self.0 = match std::mem::replace(&mut self.0, At::Text) {
            At::Attr(tag, _) | At::After(tag, _) => At::Inside(tag),
            At::Until { tag, .. } => At::Until {
                tag,
                tail: String::new(),
            },
            at => at,
        };
    }

    /// هل نحن بين الوسوم، حيث يصلح HTML كما هو؟
    pub fn between(&self) -> bool {
        self.0 == At::Text
    }

    /// كيف تُكتب قيمة هنا.
    pub fn put(&mut self) -> Result<Escape, Refused> {
        self.pause();
        const QUOTES: &str = "ضع القيمة بين علامتي اقتباس: <a href=\"{{ الرابط }}\">";
        const DATA: &str = "ضعها في خاصية، مثل data-name=\"{{ الاسم }}\"، أو في وسم JSON، مثل: <script type=\"application/json\" id=\"data\">{{ البيانات }}</script>، ثم اقرأها من شيفرتك";
        match &mut self.0 {
            At::Text | At::Comment(_) => {
                // «--» قبل القيمة وبعدها لا تجتمعان.
                if let At::Comment(dashes) = &mut self.0 {
                    *dashes = 0;
                }
                Ok(Escape::Text)
            }
            At::Open(_) | At::Name(_) => Err((
                "لا تصلح القيمة اسماً لوسم HTML",
                "اكتب اسم الوسم بنفسك، واختر بينه وبين غيره بـ {% إذا %}",
            )),
            At::Markup => Err(("لا تصلح القيمة هنا", "ضعها بين الوسوم أو في خاصية")),
            At::Inside(_) | At::Attr(..) | At::After(..) => {
                Err(("القيمة داخل الوسم وليست في خاصية", QUOTES))
            }
            At::Equals(..) | At::Bare(_) => Err(("قيمة الخاصية بلا علامتي اقتباس", QUOTES)),
            At::Until { tag, .. } => match tag.name.as_str() {
                "script" if tag.json => Ok(Escape::Json),
                "script" => Err(("لا تصلح القيمة داخل شيفرة JavaScript", DATA)),
                "style" => Err((
                    "لا تصلح القيمة داخل <style>",
                    "اكتب أصنافاً في CSS واختر بينها، أو ضع القيمة في الخاصية style للوسم",
                )),
                _ => Ok(Escape::Text),
            },
            At::Value {
                tag, name, seen, ..
            } => {
                let how = in_attribute(tag, name, seen)?;
                if seen.len() < KEPT {
                    seen.push(PUT);
                }
                Ok(how)
            }
        }
    }

    /// المكان بعد طريقين، مثل فرعي «إذا». None إن انتهيا في مكانين مختلفين.
    pub fn meet(self, other: Html) -> Option<Html> {
        if self == other {
            return Some(self);
        }
        let (mine, theirs) = (self.0, other.0);
        let (
            At::Value {
                tag,
                name,
                quote,
                seen,
            },
            At::Value {
                tag: t,
                name: n,
                quote: q,
                seen: s,
            },
        ) = (mine, theirs)
        else {
            return None;
        };
        if (&tag, &name, quote) != (&t, &n, q) {
            return None;
        }
        // ما يناسب أخطر الطريقين.
        let either = |f: fn(&str) -> bool| f(&seen) || f(&s);
        let seen = if let Some(code) = [&seen, &s].into_iter().find(|x| is_code(x)) {
            code.clone()
        } else if either(|x| x.trim().is_empty()) {
            String::new()
        } else if either(|x| x == "/") {
            "/".into()
        } else if either(|x| x.contains(['?', '#'])) {
            format!("{PUT}?")
        } else {
            PUT.to_string()
        };
        Some(Html(At::Value {
            tag,
            name,
            quote,
            seen,
        }))
    }
}

/// ما يتجاهله المتصفح في الروابط.
fn plain(url: &str) -> String {
    let ignored = |c: char| c <= ' ' && c != PUT;
    let kept = url.chars().filter(|c| !ignored(*c));
    kept.collect::<String>().to_lowercase()
}

fn is_code(url: &str) -> bool {
    let url = plain(url);
    CODE.iter().any(|c| url.starts_with(c)) || (url.contains("&#") && !url.contains(['/', '?']))
}

fn in_attribute(tag: &Tag, name: &str, seen: &str) -> Result<Escape, Refused> {
    if name.starts_with("on") {
        return Err((
            "لا تصلح القيمة داخل شيفرة JavaScript",
            "ضعها في خاصية، مثل data-name=\"{{ الاسم }}\"، واقرأها من شيفرتك",
        ));
    }
    match name {
        "" | "?" => Err((
            "اسم الخاصية غير معروف هنا",
            "اكتب اسم الخاصية وقيمتها معاً في الفرع نفسه",
        )),
        "srcdoc" => Err((
            "لا تصلح القيمة في srcdoc",
            "ضع الصفحة في مسار، ورابطه في src",
        )),
        "style" => Ok(Escape::Css),
        _ if LINKS.contains(&name) => {
            if is_code(seen) {
                return Err((
                    "لا تصلح القيمة داخل شيفرة في رابط",
                    "ضعها في خاصية، مثل data-name=\"{{ الاسم }}\"، واقرأها من شيفرتك",
                ));
            }
            let how = match seen.trim() {
                "" => Escape::Url,
                "/" => Escape::Root,
                s if s.contains(['?', '#']) => Escape::Query,
                _ => Escape::Path,
            };
            if how == Escape::Url && LOADS.contains(&tag.name.as_str()) {
                return Err((
                    "ما في هذا الرابط يعمل داخل صفحتك، فلا يأتي كله من قيمة",
                    "ابدأه بنفسك، مثل: src=\"/ملفات/{{ الاسم }}.js\"",
                ));
            }
            Ok(how)
        }
        _ => Ok(Escape::Attr),
    }
}

impl At {
    fn next(self, c: char) -> At {
        let space = c.is_ascii_whitespace();
        match self {
            At::Text if c == '<' => At::Open(String::new()),
            At::Text => At::Text,
            At::Open(mut so) => match (so.as_str(), c) {
                ("" | "/", c) if c.is_ascii_alphabetic() => At::Name(Tag {
                    name: c.to_ascii_lowercase().into(),
                    closing: so == "/",
                    ..Tag::default()
                }),
                ("", '/' | '!') | ("!", '-') => {
                    so.push(c);
                    At::Open(so)
                }
                ("!-", '-') => At::Comment(2),
                ("", '<') => At::Open(so),
                ("", '?') => At::Markup,
                ("!" | "/" | "!-", '>') => At::Text,
                ("!" | "/" | "!-", _) => At::Markup,
                _ => At::Text,
            },
            At::Comment(n) => match c {
                '-' => At::Comment(n + 1),
                '>' if n >= 2 => At::Text,
                '!' if n >= 2 => At::Comment(n),
                _ => At::Comment(0),
            },
            At::Markup if c == '>' => At::Text,
            At::Markup => At::Markup,
            At::Name(mut tag) => match c {
                '>' => tag.close(),
                '/' => At::Inside(tag),
                _ if space => At::Inside(tag),
                _ => {
                    tag.name.push(c.to_ascii_lowercase());
                    At::Name(tag)
                }
            },
            At::Inside(tag) => match c {
                '>' => tag.close(),
                '/' => At::Inside(tag),
                '=' => At::Equals(tag, "?".into()),
                _ if space => At::Inside(tag),
                _ => At::Attr(tag, c.to_ascii_lowercase().into()),
            },
            At::Attr(tag, mut name) => match c {
                '>' => tag.close(),
                '/' => At::Inside(tag),
                '=' => At::Equals(tag, name),
                _ if space => At::After(tag, name),
                _ => {
                    name.push(c.to_ascii_lowercase());
                    At::Attr(tag, name)
                }
            },
            At::After(tag, name) => match c {
                '=' => At::Equals(tag, name),
                _ if space => At::After(tag, name),
                _ => At::Inside(tag).next(c),
            },
            At::Equals(tag, name) => match c {
                '"' | '\'' => At::Value {
                    tag,
                    name,
                    quote: c,
                    seen: String::new(),
                },
                '>' => tag.close(),
                _ if space => At::Equals(tag, name),
                _ => At::Bare(tag),
            },
            At::Bare(tag) => match c {
                '>' => tag.close(),
                _ if space => At::Inside(tag),
                _ => At::Bare(tag),
            },
            At::Value {
                mut tag,
                name,
                quote,
                mut seen,
            } => {
                if c == quote {
                    // المتصفح يأخذ أول «type» ويهمل ما بعدها.
                    if name == "type" && !tag.typed {
                        tag.typed = true;
                        let kind = seen.trim().to_ascii_lowercase();
                        tag.json =
                            matches!(kind.as_str(), "application/json" | "application/ld+json");
                    }
                    return At::Inside(tag);
                }
                if seen.len() < KEPT || matches!(c, '?' | '#') && !seen.contains(['?', '#']) {
                    seen.push(c);
                }
                At::Value {
                    tag,
                    name,
                    quote,
                    seen,
                }
            }
            At::Until { tag, mut tail } => {
                let end = format!("</{}", tag.name);
                if tail == end {
                    if space || matches!(c, '/' | '>') {
                        let tag = Tag {
                            name: tag.name,
                            closing: true,
                            ..Tag::default()
                        };
                        return At::Inside(tag).next(c);
                    }
                    tail.clear();
                }
                tail.push(c.to_ascii_lowercase());
                if !end.starts_with(&tail) {
                    tail.clear();
                    if c == '<' {
                        tail.push(c);
                    }
                }
                At::Until { tag, tail }
            }
        }
    }
}

impl Tag {
    fn close(self) -> At {
        let special = ["script", "style", "textarea", "title"];
        if self.closing || !special.contains(&self.name.as_str()) {
            return At::Text;
        }
        At::Until {
            tag: self,
            tail: String::new(),
        }
    }
}

// ───── الكتابة ─────

/// يكتب النص في الصفحة. ما لا يصلح في مكانه يُستبدل بما لا يضر.
pub fn write(out: &mut String, s: &str, how: Escape) {
    match how {
        Escape::None => out.push_str(s),
        Escape::Text | Escape::Attr => escape(out, s),
        Escape::Url if safe_url(s) => escape(out, s),
        Escape::Url => out.push('#'),
        Escape::Root => {
            let first = s.len() - s.trim_start_matches(['/', '\\']).len();
            percent(out, &s[..first], false);
            percent(out, &s[first..], true);
        }
        Escape::Path => percent(out, s, true),
        Escape::Query => percent(out, s, false),
        Escape::Css => {
            let fine = |c: char| c.is_ascii_alphanumeric() || " #.%,-".contains(c);
            if s.chars().all(fine) {
                out.push_str(s);
            }
        }
        Escape::Json => {
            for c in s.chars() {
                match c {
                    '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                        out.push_str(&format!("\\u{:04x}", c as u32));
                    }
                    c => out.push(c),
                }
            }
        }
    }
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// رابط داخل الموقع، أو بصيغة لا تشغّل شيئاً.
fn safe_url(s: &str) -> bool {
    let s = plain(s);
    match s.find([':', '/', '?', '#']) {
        Some(at) if s[at..].starts_with(':') => {
            ["http", "https", "mailto", "tel", "sms"].contains(&&s[..at])
        }
        _ => true,
    }
}

fn percent(out: &mut String, s: &str, slashes: bool) {
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            b'/' if slashes => out.push('/'),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `$` مكان القيمة.
    fn at(page: &str) -> Result<Escape, &'static str> {
        let mut h = Html::new();
        let (before, _) = page.split_once('$').expect("قيمة");
        h.feed(before);
        h.put().map_err(|(why, _)| why)
    }

    #[test]
    fn places() {
        use Escape::*;
        for (page, how) in [
            ("<p>$", Text),
            ("a < b $", Text),
            ("<!-- $", Text),
            ("<!--> $", Text),
            ("<title>$", Text),
            ("<textarea><b $", Text),
            ("<!doctype html><p class='a'>$", Text),
            ("<script>if (a < b) {}</script>$", Text),
            ("<script>'</scripty>'</SCRIPT >$", Text),
            ("<style>a{}</style><p>$", Text),
            ("<input disabled value=\"$", Attr),
            ("<input value = '$", Attr),
            ("<br/><i title=\"a > b $", Attr),
            ("<a href=\"$", Url),
            ("<a href=\" $", Url),
            ("<a href=\"/$", Root),
            ("<a href=\"/a/$", Path),
            ("<a href=\"/a?b=$", Query),
            ("<img src='https://x.example/$", Path),
            ("<script src=\"/js/$", Path),
            ("<p style=\"width: $", Css),
            ("<script type=\"application/json\">$", Json),
        ] {
            assert_eq!(at(page), Ok(how), "{page}");
        }
    }

    #[test]
    fn dangerous_places_are_refused() {
        for page in [
            "<$",
            "</$",
            "<h$",
            "<p $",
            "<p a$",
            "<p class=$",
            "<p class=a$",
            "<p =\"$",
            "<!doctype $",
            "<script>$",
            "<script>var a = \"$",
            "<script type='module'>$",
            "<script type='text/javascript' type='application/json'>$",
            "<style>$",
            "<b onclick=\"$",
            "<b OnClick=\"f('$",
            "<iframe srcdoc=\"$",
            "<script src=\"$",
            "<base href=\"$",
            "<a href=\"javascript:f('$",
            "<a href=\" java\nscript:f('$",
            "<a href=\"&#106;avascript:$",
        ] {
            assert!(at(page).is_err(), "{page}");
        }
    }

    #[test]
    fn values_stay_values() {
        for (s, how, wanted) in [
            ("<b>&\"'", Escape::Text, "&lt;b&gt;&amp;&quot;&#39;"),
            (
                "https://a.example/?a=1&b",
                Escape::Url,
                "https://a.example/?a=1&amp;b",
            ),
            ("/صفحة:١", Escape::Url, "/صفحة:١"),
            ("javascript:alert(1)", Escape::Url, "#"),
            (" JaVa\tScript:alert(1)", Escape::Url, "#"),
            ("\u{0}javascript:alert(1)", Escape::Url, "#"),
            (":x", Escape::Url, "#"),
            ("data:text/html,x", Escape::Url, "#"),
            ("/evil.example", Escape::Root, "%2Fevil.example"),
            ("\\evil.example", Escape::Root, "%5Cevil.example"),
            ("a/b", Escape::Root, "a/b"),
            ("a/ب?c", Escape::Path, "a/%D8%A8%3Fc"),
            ("a/b&c=d", Escape::Query, "a%2Fb%26c%3Dd"),
            ("12.5%", Escape::Css, "12.5%"),
            ("url(x)", Escape::Css, ""),
            ("a;b", Escape::Css, ""),
            ("\"</script>\"", Escape::Json, "\"\\u003c/script\\u003e\""),
        ] {
            let mut out = String::new();
            write(&mut out, s, how);
            assert_eq!(out, wanted, "{s} {how:?}");
        }
    }

    #[test]
    fn branches_meet() {
        let after = |s: &str| {
            let mut h = Html::new();
            h.feed(s);
            h.pause();
            h
        };
        let meet = |a, b| after(a).meet(after(b)).map(|mut h| h.put().ok());
        assert_eq!(meet("<p>", "a"), Some(Some(Escape::Text)));
        assert_eq!(meet("<p ", "<p>"), None);
        assert_eq!(meet("<option selected", "<option "), Some(None));
        assert_eq!(meet("<a href=\"", "<a href=\"/a?"), Some(Some(Escape::Url)));
        assert_eq!(
            meet("<a href=\"/a", "<a href=\"/a?"),
            Some(Some(Escape::Query))
        );
        assert_eq!(
            meet("<a href=\"/", "<a href=\"/a"),
            Some(Some(Escape::Root))
        );
        assert_eq!(meet("<a href=\"javascript:", "<a href=\""), Some(None));
    }
}
