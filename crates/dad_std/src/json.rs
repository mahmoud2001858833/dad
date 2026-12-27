use dad_macros::dad_module;

#[dad_module("_json")]
mod module {
    use crate::os::bad_format;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{from_big, Eval, Map, Raise, Shared, Value};
    use dad_span::eastern;
    use num_bigint::BigInt;

    /// أقصى تداخل. الأعمق من هذا نص تالف، أو قائمة تحتوي نفسها.
    const DEEPEST: usize = 1000;

    /// يحوّل نصاً بصيغة JSON إلى قيمة ضاد.
    /// ترجع: قاموس أو قائمة أو نص أو عدد أو منطقي أو عدم
    /// الأخطاء: خطأ_قيمة إن لم يكن النص بصيغة JSON، ويذكر السطر والعمود
    /// مثال: json.حلّل("[1, true, null]") ← [١، صح، عدم]
    #[dad_function("حلّل")]
    fn parse(cx: &mut Cx, #[ar("النص")] text: String) -> Eval<Value> {
        let mut p = Parser {
            src: &text,
            at: 0,
            depth: 0,
        };
        let made = p.value(cx).and_then(|v| {
            p.space();
            match p.at == text.len() {
                true => Ok(v),
                false => Err(Bad::at(p.at, "بعد نهاية القيمة نص زائد")),
            }
        });
        made.map_err(|bad| match bad {
            Bad::Raised(r) => r,
            Bad::Syntax(at, why) => {
                let before = &text[..at];
                let line = before.matches('\n').count() + 1;
                let start = before.rfind('\n').map_or(0, |i| i + 1);
                let column = before[start..].chars().count() + 1;
                let place = format!("السطر {}، العمود {}", eastern(line), eastern(column));
                let line_text = text[start..].lines().next().unwrap_or("");
                let shown: String = line_text.chars().take(60).collect();
                bad_format(
                    cx,
                    format!("ليس JSON صحيحاً: {why} ({place})"),
                    "تعذر تحليل هذا النص",
                )
                .note(format!("السطر: {shown}"))
                .into()
            }
        })
    }

    enum Bad {
        Syntax(usize, String),
        Raised(Box<Raise>),
    }

    impl Bad {
        fn at(at: usize, why: impl Into<String>) -> Bad {
            Bad::Syntax(at, why.into())
        }
    }

    struct Parser<'a> {
        src: &'a str,
        at: usize,
        depth: usize,
    }

    impl Parser<'_> {
        fn peek(&self) -> Option<char> {
            self.src[self.at..].chars().next()
        }

        fn space(&mut self) {
            let rest = &self.src[self.at..];
            self.at += rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
        }

        fn eat(&mut self, c: char) -> bool {
            self.space();
            let yes = self.peek() == Some(c);
            if yes {
                self.at += c.len_utf8();
            }
            yes
        }

        fn value(&mut self, cx: &mut Cx) -> Result<Value, Bad> {
            self.space();
            let start = self.at;
            let Some(c) = self.peek() else {
                return Err(Bad::at(start, "انتهى النص قبل اكتمال القيمة"));
            };
            match c {
                '{' | '[' => {
                    self.at += 1;
                    self.depth += 1;
                    if self.depth > DEEPEST {
                        return Err(Bad::at(start, "تداخل عميق جداً"));
                    }
                    let v = if c == '{' {
                        self.object(cx)
                    } else {
                        self.array(cx)
                    };
                    self.depth -= 1;
                    v
                }
                '"' => self.string().map(Value::text),
                '-' | '0'..='9' => self.number(),
                _ => {
                    for (word, v) in [
                        ("true", Value::Bool(true)),
                        ("false", Value::Bool(false)),
                        ("null", Value::Null),
                    ] {
                        if self.src[start..].starts_with(word) {
                            self.at += word.len();
                            return Ok(v);
                        }
                    }
                    Err(Bad::at(
                        start,
                        match c {
                            '\'' => "النصوص في JSON بين \" لا بين '".to_owned(),
                            '٠'..='٩' => "الأعداد في JSON بالأرقام الغربية".to_owned(),
                            '،' => "الفاصلة في JSON هي , لا ،".to_owned(),
                            c => format!("«{c}» لا تبدأ بها أي قيمة"),
                        },
                    ))
                }
            }
        }

        fn array(&mut self, cx: &mut Cx) -> Result<Value, Bad> {
            let mut all = vec![];
            if self.eat(']') {
                return Ok(Value::list(all));
            }
            loop {
                all.push(self.value(cx)?);
                if self.eat(']') {
                    return Ok(Value::list(all));
                }
                self.comma("]")?;
            }
        }

        fn comma(&mut self, end: &str) -> Result<(), Bad> {
            if self.eat(',') {
                return Ok(());
            }
            Err(Bad::at(self.at, format!("ينقص , أو {end}")))
        }

        fn object(&mut self, cx: &mut Cx) -> Result<Value, Bad> {
            let mut all = Map::default();
            if self.eat('}') {
                return Ok(Value::Dict(Shared::new(all)));
            }
            loop {
                self.space();
                if self.peek() != Some('"') {
                    return Err(Bad::at(self.at, "المفتاح يجب أن يكون نصاً بين \""));
                }
                let k = Value::text(self.string()?);
                if !self.eat(':') {
                    return Err(Bad::at(self.at, "تنقص : بعد المفتاح"));
                }
                let v = self.value(cx)?;
                let at = cx.span();
                all.insert(cx.rt.key(&k, at).map_err(Bad::Raised)?, v);
                if self.eat('}') {
                    return Ok(Value::Dict(Shared::new(all)));
                }
                self.comma("}")?;
            }
        }

        fn number(&mut self) -> Result<Value, Bad> {
            let start = self.at;
            let bytes = self.src.as_bytes();
            let digits = |at: &mut usize| {
                let from = *at;
                while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                    *at += 1;
                }
                *at > from
            };
            let mut at = start + usize::from(bytes[start] == b'-');
            let whole = at;
            let mut good = digits(&mut at) && (bytes[whole] != b'0' || at == whole + 1);
            let mut float = false;
            if good && bytes.get(at) == Some(&b'.') {
                at += 1;
                float = true;
                good = digits(&mut at);
            }
            if good && matches!(bytes.get(at), Some(b'e' | b'E')) {
                at += 1;
                float = true;
                at += usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
                good = digits(&mut at);
            }
            let text = &self.src[start..at];
            let made = match float {
                false => text.parse::<BigInt>().ok().map(from_big),
                true => text
                    .parse()
                    .ok()
                    .filter(|v: &f64| v.is_finite())
                    .map(Value::Float),
            };
            self.at = at;
            made.filter(|_| good)
                .ok_or_else(|| Bad::at(start, "عدد مكتوب بشكل لا تقبله JSON"))
        }

        fn string(&mut self) -> Result<String, Bad> {
            let start = self.at;
            self.at += 1;
            let mut out = String::new();
            loop {
                let rest = &self.src[self.at..];
                let Some(stop) = rest.find(|c: char| c == '"' || c == '\\' || c < ' ') else {
                    return Err(Bad::at(start, "نص لم يُغلق"));
                };
                out.push_str(&rest[..stop]);
                self.at += stop;
                match rest.as_bytes()[stop] {
                    b'"' => {
                        self.at += 1;
                        return Ok(out);
                    }
                    b'\\' => out.push(self.escape()?),
                    _ => return Err(Bad::at(self.at, "سطر جديد أو محرف تحكم داخل نص. اكتبه \\n")),
                }
            }
        }

        fn unit(&mut self) -> Option<u32> {
            let hex = self.src.get(self.at..self.at + 4)?;
            let n = hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
                .then(|| u32::from_str_radix(hex, 16).ok())?;
            self.at += 4;
            n
        }

        fn escape(&mut self) -> Result<char, Bad> {
            let start = self.at;
            let c = self.src[start + 1..].chars().next().unwrap_or(' ');
            self.at += 1 + c.len_utf8();
            let c = match c {
                '"' | '\\' | '/' => Some(c),
                'n' => Some('\n'),
                't' => Some('\t'),
                'r' => Some('\r'),
                'b' => Some('\u{8}'),
                'f' => Some('\u{c}'),
                'u' => self.unit().and_then(|high| {
                    if !(0xD800..0xDC00).contains(&high) {
                        return char::from_u32(high);
                    }
                    // محرف مكتوب على جزأين.
                    self.src[self.at..]
                        .starts_with("\\u")
                        .then(|| self.at += 2)?;
                    let low = self.unit().filter(|n| (0xDC00..0xE000).contains(n))?;
                    char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00))
                }),
                _ => None,
            };
            c.ok_or_else(|| Bad::at(start, "تسلسل \\ غير معروف"))
        }
    }

    // ───── الكتابة ─────

    struct Writer {
        out: String,
        indent: usize,
        sorted: bool,
    }

    /// يحوّل قيمة إلى نص بصيغة JSON. العربية تبقى مقروءة كما هي.
    /// المعاملات:
    ///   القيمة: قاموس مفاتيحه نصوص، أو قائمة، أو صف، أو نص، أو عدد، أو منطقي، أو عدم
    ///   المسافات: عدد المسافات قبل كل مستوى. ٠ تكتب كل شيء في سطر واحد
    ///   مرتب: صح لترتيب المفاتيح
    /// ترجع: نص
    /// الأخطاء: خطأ_نوع إن كان فيها ما لا تعرفه JSON، مثل كائن من صنفك
    /// مثال: json.حوّل_لنص({"الاسم": "سلمى"}) ← "{{\"الاسم\": \"سلمى\"}}"
    #[dad_function("حوّل_لنص")]
    fn dump(
        cx: &mut Cx,
        #[ar("القيمة")] value: Value,
        #[ar("المسافات")]
        #[default(0)]
        indent: i64,
        #[ar("مرتب")]
        #[default(false)]
        sorted: bool,
    ) -> Eval<String> {
        let Some(indent) = usize::try_from(indent).ok().filter(|n| *n <= 16) else {
            return Err(cx.invalid(1, "عدد المسافات لا يصلح", "من ٠ إلى ١٦").into());
        };
        let mut w = Writer {
            out: String::new(),
            indent,
            sorted,
        };
        w.value(cx, &value, 0)?;
        Ok(w.out)
    }

    /// القيمة في سطر واحد، لوحدات أخرى.
    pub fn encoded(cx: &mut Cx, value: &Value) -> Eval<String> {
        let mut w = Writer {
            out: String::new(),
            indent: 0,
            sorted: false,
        };
        w.value(cx, value, 0)?;
        Ok(w.out)
    }

    impl Writer {
        fn line(&mut self, depth: usize) {
            if self.indent > 0 {
                self.out.push('\n');
                self.out
                    .extend(std::iter::repeat_n(' ', self.indent * depth));
            }
        }

        fn value(&mut self, cx: &mut Cx, v: &Value, depth: usize) -> Eval<()> {
            if depth > DEEPEST {
                return Err(cx
                    .invalid(0, "القيمة أعمق من أن تُكتب بصيغة JSON", "هل تحتوي نفسها؟")
                    .into());
            }
            match v.base() {
                Value::Null => self.out.push_str("null"),
                Value::Bool(b) => self.out.push_str(if b { "true" } else { "false" }),
                Value::Int(n) => self.out.push_str(&n.to_string()),
                Value::BigInt(n) => self.out.push_str(&n.get().to_string()),
                Value::Float(x) => self.out.push_str(&format!("{x:?}")),
                Value::Str(s) => quote(&mut self.out, &s.as_str()),
                Value::List(_) | Value::Tuple(_) => {
                    let items = cx.collect(&v.base())?;
                    if items.is_empty() {
                        self.out.push_str("[]");
                        return Ok(());
                    }
                    self.out.push('[');
                    for (i, x) in items.iter().enumerate() {
                        self.between(i, depth);
                        self.value(cx, x, depth + 1)?;
                    }
                    self.line(depth);
                    self.out.push(']');
                }
                Value::Dict(d) => {
                    let mut all = vec![];
                    for (k, v) in &*d.data.borrow() {
                        let Some(k) = k.value.as_str() else {
                            let d = cx.error(
                                ErrorCode::BAD_ARGUMENT,
                                format!(
                                    "مفاتيح JSON نصوص، وفي القاموس مفتاح نوعه «{}»",
                                    k.value.type_name()
                                ),
                                "تعذر تحويل هذه القيمة",
                            );
                            let d =
                                d.help("حوّل المفاتيح أولاً: {نص(م): ق لكل م، ق في القاموس.عناصر()}");
                            return Err(Box::<Raise>::from(d).class("خطأ_نوع"));
                        };
                        all.push((k.to_owned(), *v));
                    }
                    if self.sorted {
                        all.sort_by(|a, b| a.0.cmp(&b.0));
                    }
                    if all.is_empty() {
                        self.out.push_str("{}");
                        return Ok(());
                    }
                    self.out.push('{');
                    for (i, (k, x)) in all.iter().enumerate() {
                        self.between(i, depth);
                        quote(&mut self.out, k);
                        self.out.push_str(": ");
                        self.value(cx, x, depth + 1)?;
                    }
                    self.line(depth);
                    self.out.push('}');
                }
                other => {
                    let d = cx.error(
                        ErrorCode::BAD_ARGUMENT,
                        format!("لا مقابل في JSON لـ{}", other.described()),
                        "تعذر تحويل هذه القيمة",
                    );
                    let d = d.help("حوّلها أولاً إلى قاموس أو قائمة أو نص");
                    return Err(Box::<Raise>::from(d).class("خطأ_نوع"));
                }
            }
            Ok(())
        }

        fn between(&mut self, i: usize, depth: usize) {
            if i > 0 {
                self.out.push(',');
                if self.indent == 0 {
                    self.out.push(' ');
                }
            }
            self.line(depth + 1);
        }
    }

    fn quote(out: &mut String, s: &str) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
    }
}

pub use module::{encoded, MODULE};
