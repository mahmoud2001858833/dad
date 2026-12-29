use crate::normalize::{is_direction_control, is_zero_width, normalize_ident, strip_marks};
use crate::number::{digit_value, hex_literal, int_literal, DigitSystem};
use crate::token::{keyword, Token, TokenKind};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_span::{to_eastern, FileId, Interner, Span};

/// يحوّل نص ملف إلى رموز، مع كل التشخيصات التي وجدها. لا يتوقف عند أول خطأ ولا ينهار أبداً.
/// آخر رمز دائماً هو Eof.
pub fn tokenize(src: &str, file: FileId, interner: &mut Interner) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut lx = Lexer {
        src,
        pos: 0,
        file,
        interner,
        tokens: vec![],
        diags: vec![],
        stack: vec![],
        code_depth: Depth::default(),
        at_line_start: true,
    };
    lx.run();
    (lx.tokens, lx.diags)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    Double,
    Triple,
    Guillemet,
}

impl Quote {
    fn close(self) -> &'static str {
        match self {
            Quote::Double => "\"",
            Quote::Triple => "\"\"\"",
            Quote::Guillemet => "»",
        }
    }
}

/// عمق الأقواس المفتوحة. المعقوفة منفصلة لأن «}» قد تغلق استيفاءً.
#[derive(Clone, Copy, Default)]
struct Depth {
    braces: u32,
    others: u32,
}

/// سياقات متداخلة. قاع المكدس هو الشيفرة العادية، ثم نص، ثم استيفاء داخله، ثم نص داخل الاستيفاء...
/// عند «{» داخل نص ندفع Interp، وعند «}» المقابلة نرجع إلى النص الذي كنا فيه.
enum Ctx {
    Str { quote: Quote, open: Span },
    Interp { open: Span, depth: Depth },
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    file: FileId,
    interner: &'a mut Interner,
    tokens: Vec<Token>,
    diags: Vec<Diagnostic>,
    stack: Vec<Ctx>,
    code_depth: Depth,
    at_line_start: bool,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.src[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek_nth(&self, n: usize) -> Option<char> {
        self.rest().chars().nth(n)
    }

    fn span(&self, start: usize) -> Span {
        Span::new(self.file, start, self.pos)
    }

    /// يتقدم ما دام الشرط محققاً.
    fn eat_while(&mut self, f: impl Fn(char) -> bool) {
        while let Some(c) = self.peek().filter(|c| f(*c)) {
            self.pos += c.len_utf8();
        }
    }

    fn eat(&mut self, s: &str) -> bool {
        let hit = self.rest().starts_with(s);
        if hit {
            self.pos += s.len();
        }
        hit
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        let span = self.span(start);
        self.push_at(kind, span);
    }

    fn push_at(&mut self, kind: TokenKind, span: Span) {
        let line_start = self.at_line_start && !kind.is_comment();
        if line_start {
            self.at_line_start = false;
        }
        self.tokens.push(Token {
            kind,
            span,
            line_start,
        });
    }

    fn report(&mut self, d: Diagnostic) {
        self.diags.push(d);
    }

    fn depth(&mut self) -> &mut Depth {
        for ctx in self.stack.iter_mut().rev() {
            if let Ctx::Interp { depth, .. } = ctx {
                return depth;
            }
        }
        &mut self.code_depth
    }

    fn run(&mut self) {
        self.eat("\u{FEFF}");
        while self.pos < self.src.len() {
            match self.stack.last() {
                Some(Ctx::Str { quote, .. }) => {
                    let quote = *quote;
                    self.string_chunk(quote);
                }
                _ => self.code_token(),
            }
        }
        if !self.stack.is_empty() {
            self.unwind(0);
        }
        self.code_depth = Depth::default();
        self.newline(self.pos);
        self.at_line_start = false;
        self.push(TokenKind::Eof, self.pos);
    }

    // ───── نهاية السطر ─────

    /// يصدر Newline إن كانت نهاية السطر تعني نهاية جملة فعلاً.
    fn newline(&mut self, start: usize) {
        let depth = *self.depth();
        let in_brackets = !self.stack.is_empty() || depth.braces + depth.others > 0;
        let last = self
            .tokens
            .iter()
            .rev()
            .map(|t| &t.kind)
            .find(|k| !k.is_comment());
        let ends_statement = last.is_some_and(|k| *k != TokenKind::Newline && !k.continues_line());
        if !in_brackets && ends_statement && !self.pours_next() {
            let span = self.span(start);
            self.tokens.push(Token {
                kind: TokenKind::Newline,
                span,
                line_start: false,
            });
        }
        self.at_line_start = true;
    }

    /// هل يبدأ السطر التالي بـ `|>`؟ عندها الجملة لم تنته. نتجاوز الأسطر الفارغة والتعليقات.
    fn pours_next(&self) -> bool {
        let lines = self.src[self.pos..].lines().map(str::trim_start);
        let mut code = lines.skip_while(|l| l.is_empty() || l.starts_with('#'));
        code.next().is_some_and(|l| l.starts_with("|>"))
    }

    /// أدنى نص مفتوح لا يجوز أن يمتد على أكثر من سطر.
    fn single_line_string(&self) -> Option<usize> {
        self.stack
            .iter()
            .position(|c| matches!(c, Ctx::Str { quote, .. } if *quote != Quote::Triple))
    }

    /// يغلق السياقات المفتوحة من `from` فصاعداً، ويسجل خطأً واحداً عن السبب الأصلي.
    fn unwind(&mut self, from: usize) {
        let opened: Vec<Ctx> = self.stack.drain(from..).collect();
        let interp = opened.iter().find_map(|c| match c {
            Ctx::Interp { open, .. } => Some(*open),
            Ctx::Str { .. } => None,
        });
        let Some(first) = opened.first().map(|c| match c {
            Ctx::Str { open, .. } | Ctx::Interp { open, .. } => *open,
        }) else {
            return;
        };
        self.push(TokenKind::Error, self.pos);
        if let Some(open) = interp {
            self.report(
                Diagnostic::error(ErrorCode::UNCLOSED_INTERP, "قوس الاستيفاء «{» لم يُغلق")
                    .label(open, "فُتح القوس هنا")
                    .help("أضف «}» بعد التعبير، مثل: \"مرحبا يا {الاسم}\"")
                    .help("إن كنت تريد القوس نفسه داخل النص، فاكتبه مرتين: {{"),
            );
        } else {
            let closer = match opened.first() {
                Some(Ctx::Str { quote, .. }) => quote.close(),
                _ => "\"",
            };
            let multi = closer == Quote::Triple.close();
            let mut d = Diagnostic::error(ErrorCode::UNCLOSED_STRING, "النص لم يُغلق")
                .label(first, "بدأ النص هنا")
                .help(format!("أضف علامة الإغلاق {closer} في نهاية النص"))
                .fix(
                    format!("أضف {closer}"),
                    Span::new(self.file, self.pos, self.pos),
                    closer,
                );
            if !multi {
                d = d.note(
                    "النص العادي ينتهي في سطره. لنص على عدة أسطر استخدم \"\"\" في أوله وآخره",
                );
            }
            self.report(d);
        }
        // القوس الذي كان يجب أن يغلق الاستدعاء ابتلعه النص المفتوح، فنحسبه مغلقاً.
        let raw = &self.src[first.start as usize..self.pos];
        let opens = raw.matches(['(', '[']).count();
        let closes = raw.matches([')', ']']).count();
        let depth = self.depth();
        depth.others = depth
            .others
            .saturating_sub(closes.saturating_sub(opens) as u32);
        for ctx in opened.iter().rev() {
            let kind = match ctx {
                Ctx::Str { .. } => TokenKind::StrEnd,
                Ctx::Interp { .. } => TokenKind::InterpEnd,
            };
            self.push(kind, self.pos);
        }
    }

    // ───── النصوص ─────

    fn open_string(&mut self, quote: Quote, start: usize) {
        self.push(TokenKind::StrStart, start);
        let open = self.span(start);
        self.stack.push(Ctx::Str { quote, open });
    }

    fn string_chunk(&mut self, quote: Quote) {
        let start = self.pos;
        let mut text = String::new();
        loop {
            let at = self.pos;
            if self.eat(quote.close()) {
                self.finish_part(text, start, at);
                self.push(TokenKind::StrEnd, at);
                self.stack.pop();
                return;
            }
            let Some(c) = self.peek() else {
                return self.finish_part(text, start, at);
            };
            match c {
                '\n' | '\r'
                    if quote != Quote::Triple && (c == '\n' || self.rest().starts_with("\r\n")) =>
                {
                    self.finish_part(text, start, at);
                    let from = self.single_line_string().unwrap_or(0);
                    return self.unwind(from);
                }
                // نهاية سطر ويندوز داخل نص متعدد الأسطر تصبح \n، فلا تتغير النتيجة بين الأنظمة.
                '\r' if self.rest().starts_with("\r\n") => self.pos += 1,
                '{' if self.eat("{{") => text.push('{'),
                '}' if self.eat("}}") => text.push('}'),
                '{' => {
                    self.finish_part(text, start, at);
                    self.pos += 1;
                    let open = self.span(at);
                    self.push(TokenKind::InterpStart, at);
                    self.stack.push(Ctx::Interp {
                        open,
                        depth: Depth::default(),
                    });
                    return;
                }
                '}' => {
                    self.pos += 1;
                    text.push('}');
                    let span = self.span(at);
                    self.report(
                        Diagnostic::error(ErrorCode::LONE_BRACE, "قوس «}» داخل النص بلا قوس يفتحه")
                            .label(span, "هذا القوس وحيد")
                            .help("إن كنت تريد القوس نفسه، فاكتبه مرتين: }}")
                            .fix("اكتبه مرتين", span, "}}"),
                    );
                }
                '\\' => self.escape(&mut text),
                _ => {
                    self.pos += c.len_utf8();
                    self.warn_direction(c, at);
                    text.push(c);
                }
            }
        }
    }

    fn finish_part(&mut self, text: String, start: usize, end: usize) {
        if !text.is_empty() {
            self.push_at(TokenKind::StrPart(text), Span::new(self.file, start, end));
        }
    }

    fn escape(&mut self, text: &mut String) {
        let start = self.pos;
        self.pos += 1;
        let Some(c) = self.peek().filter(|c| !matches!(c, '\n' | '\r')) else {
            text.push('\\');
            return self.bad_escape(start, "الشرطة المائلة في آخر السطر لا معنى لها");
        };
        self.pos += c.len_utf8();
        match c {
            'n' => text.push('\n'),
            't' => text.push('\t'),
            '\\' | '"' => text.push(c),
            'u' if self.eat("{") => {
                let from = self.pos;
                self.eat_while(|c| c.is_ascii_hexdigit());
                let code = u32::from_str_radix(&self.src[from..self.pos], 16)
                    .ok()
                    .and_then(char::from_u32);
                match (self.eat("}"), code) {
                    (true, Some(ch)) => text.push(ch),
                    _ => self.bad_escape(start, "رقم المحرف غير صالح، والشكل الصحيح مثل \\u{0628}"),
                }
            }
            _ => {
                text.push(c);
                self.bad_escape(start, "تسلسل الهروب هذا غير معروف");
            }
        }
    }

    fn bad_escape(&mut self, start: usize, label: &str) {
        let span = self.span(start);
        self.report(
            Diagnostic::error(ErrorCode::BAD_ESCAPE, "تسلسل هروب غير صالح داخل النص")
                .label(span, label)
                .help("المتاح: \\n سطر جديد، \\t مسافة جدولة، \\\" علامة تنصيص، \\\\ شرطة مائلة، \\u{0628} محرف برقمه")
                .help("لكتابة الشرطة المائلة نفسها اكتبها مرتين: \\\\"),
        );
    }

    /// التحكم بالاتجاه مسموح داخل النصوص والتعليقات، لكن بعضه يستطيع إخفاء شيفرة، فننبه إليه.
    fn warn_direction(&mut self, c: char, at: usize) {
        if matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}') {
            let span = Span::new(self.file, at, at + c.len_utf8());
            self.report(
                Diagnostic::warning(
                    ErrorCode::DIRECTION_IN_TEXT,
                    "محرف خفي يغيّر اتجاه عرض السطر",
                )
                .label(span, format!("المحرف U+{:04X}", c as u32))
                .note("قد يجعل السطر يبدو مختلفاً عما ينفذه فعلاً. احذفه إن لم تكن تقصده"),
            );
        }
    }

    // ───── الشيفرة ─────

    fn code_token(&mut self) {
        let start = self.pos;
        let Some(c) = self.peek() else { return };
        match c {
            '\n' => {
                if let Some(from) = self.single_line_string() {
                    self.unwind(from);
                }
                self.pos += 1;
                self.newline(start);
            }
            c if c.is_whitespace() => self.pos += c.len_utf8(),
            '#' => self.comment(),
            '"' => {
                let quote = if self.eat("\"\"\"") {
                    Quote::Triple
                } else {
                    self.pos += 1;
                    Quote::Double
                };
                self.open_string(quote, start);
            }
            '«' => {
                self.pos += c.len_utf8();
                self.open_string(Quote::Guillemet, start);
            }
            '“' | '”' | '„' | '\'' | '‘' | '’' | '`' => self.bad_quote(c),
            c if digit_value(c).is_some() => self.number(),
            c if is_ident_start(c) => self.ident(),
            c if is_direction_control(c) || is_zero_width(c) => {
                self.pos += c.len_utf8();
                self.hidden(c, start);
            }
            ';' | '؛' => {
                self.pos += c.len_utf8();
                let span = self.span(start);
                self.report(
                    Diagnostic::error(
                        ErrorCode::SEMICOLON,
                        format!("الفاصلة المنقوطة «{c}» لا تُستخدم في ضاد"),
                    )
                    .label(span, "احذفها")
                    .help("نهاية السطر تنهي الجملة، فاكتب كل جملة في سطر")
                    .help("للفصل بين العناصر استخدم الفاصلة العادية ،")
                    .fix("احذف الفاصلة المنقوطة", span, ""),
                );
                // نعاملها كنهاية جملة حتى نكمل فحص ما بعدها.
                let line_start = self.at_line_start;
                self.newline(start);
                self.at_line_start = line_start;
            }
            _ => self.symbol(c),
        }
    }

    fn hidden(&mut self, c: char, start: usize) {
        let span = Span::new(self.file, start, start + c.len_utf8());
        let (code, msg, why) = if is_direction_control(c) {
            (
                ErrorCode::HIDDEN_DIRECTION,
                "محرف خفي يغيّر اتجاه الكتابة داخل الشيفرة",
                "هذه المحارف قد تجعل الشيفرة تبدو مختلفة عما تفعله، لذلك ترفضها ضاد خارج النصوص والتعليقات",
            )
        } else {
            (
                ErrorCode::ZERO_WIDTH,
                "محرف خفي بلا عرض داخل الشيفرة",
                "يصل هذا المحرف عادة مع النسخ من صفحات الويب أو برامج المحادثة",
            )
        };
        self.report(
            Diagnostic::error(code, msg)
                .label(span, format!("المحرف U+{:04X} موجود هنا ولا يُرى", c as u32))
                .help("احذفه، أو امسح هذا الجزء واكتبه من جديد")
                .note(why)
                .fix("احذف المحرف الخفي", span, ""),
        );
    }

    fn comment(&mut self) {
        let start = self.pos;
        if self.eat("#[") {
            let open = self.span(start);
            let mut depth = 1;
            while depth > 0 {
                let at = self.pos;
                if self.eat("#[") {
                    depth += 1;
                } else if self.eat("]#") {
                    depth -= 1;
                } else if let Some(c) = self.peek() {
                    self.pos += c.len_utf8();
                    self.warn_direction(c, at);
                } else {
                    self.report(
                        Diagnostic::error(
                            ErrorCode::UNCLOSED_COMMENT,
                            "التعليق متعدد الأسطر لم يُغلق",
                        )
                        .label(open, "بدأ التعليق هنا")
                        .help("أغلقه بـ ]# في المكان الذي ينتهي فيه")
                        .note("إن كنت تريد تعليقاً من سطر واحد يبدأ بقوس، فاترك مسافة بعد #"),
                    );
                    break;
                }
            }
            self.push(TokenKind::Comment, start);
            return;
        }
        let doc = self.rest().starts_with("##");
        while let Some(c) = self.peek().filter(|c| *c != '\n') {
            let at = self.pos;
            self.pos += c.len_utf8();
            self.warn_direction(c, at);
        }
        self.push(
            if doc {
                TokenKind::DocComment
            } else {
                TokenKind::Comment
            },
            start,
        );
    }

    fn bad_quote(&mut self, open: char) {
        let start = self.pos;
        self.pos += open.len_utf8();
        let closers: &[char] = match open {
            '“' | '”' | '„' => &['”', '“', '"'],
            '\'' | '‘' | '’' => &['\'', '’'],
            _ => &['`'],
        };
        let line_end = self.rest().find('\n').unwrap_or(self.rest().len());
        let found = self.rest()[..line_end]
            .char_indices()
            .find(|(_, c)| closers.contains(c));
        let mut d = Diagnostic::error(
            ErrorCode::BAD_QUOTE,
            format!("العلامة {open} لا تحيط بالنصوص في ضاد"),
        );
        if let Some((i, c)) = found {
            let inner = self.rest()[..i].to_owned();
            self.pos += i + c.len_utf8();
            d = d.fix(
                "استخدم علامة التنصيص المزدوجة",
                self.span(start),
                format!("\"{inner}\""),
            );
        }
        let span = self.span(start);
        self.report(
            d.label(span, "نص بعلامات غير مدعومة")
                .help("استخدم \"...\" أو «...»")
                .note("برامج مثل Word وتطبيقات المحادثة تغيّر شكل علامات التنصيص عند النسخ"),
        );
        self.push(TokenKind::Error, start);
    }

    fn ident(&mut self) {
        let start = self.pos;
        while let Some(c) = self.peek() {
            let at = self.pos;
            if is_direction_control(c) || is_zero_width(c) {
                self.pos += c.len_utf8();
                self.hidden(c, at);
            } else if is_ident_continue(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        let original = &self.src[start..self.pos];
        let normalized = normalize_ident(original);
        if normalized.is_empty() {
            let span = self.span(start);
            self.report(
                Diagnostic::error(ErrorCode::EMPTY_NAME, "تطويل أو تشكيل بلا أي حرف")
                    .label(span, "لا يوجد اسم هنا")
                    .help("احذف هذه العلامات، أو اكتب الاسم كاملاً"),
            );
            return self.push(TokenKind::Error, start);
        }
        if let Some(kw) = keyword(&normalized) {
            return self.push(kw, start);
        }
        if mixes_scripts(&normalized) {
            let span = self.span(start);
            let shown = original.to_owned();
            self.report(
                Diagnostic::warning(
                    ErrorCode::MIXED_SCRIPT,
                    format!("الاسم «{shown}» يخلط حروفاً عربية ولاتينية"),
                )
                .label(span, "هل هذا مقصود؟")
                .help("افصل بين الجزأين بشرطة سفلية، مثل: عدد_x"),
            );
        }
        let sym = self.interner.intern_as(&normalized, &strip_marks(original));
        self.push(TokenKind::Ident(sym), start);
    }

    // ───── الأرقام ─────

    fn number(&mut self) {
        let start = self.pos;
        let system = self
            .peek()
            .and_then(digit_value)
            .map_or(DigitSystem::Western, |(_, s)| s);
        if self.eat("0x") || self.eat("0X") {
            return self.hex(start);
        }
        let mut clean = String::new();
        let mut mixed: Option<Span> = None;
        let mut bad_underscore = self.digits(&mut clean, system, &mut mixed);
        let mut is_float = false;
        let mut extra_dot = false;
        // الفاصلة العشرية تُحسب فقط بين رقمين مباشرة، فلا تختلط مع «س.طول».
        while matches!(self.peek(), Some('.' | '٫'))
            && self.peek_nth(1).and_then(digit_value).is_some()
        {
            extra_dot |= is_float;
            self.pos += self.peek().map_or(0, char::len_utf8);
            if !is_float {
                clean.push('.');
            }
            is_float = true;
            bad_underscore |= self.digits(&mut clean, system, &mut mixed);
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let signed = matches!(self.peek_nth(1), Some('+' | '-'));
            if self
                .peek_nth(1 + usize::from(signed))
                .and_then(digit_value)
                .is_some()
            {
                clean.push('e');
                self.pos += 1;
                if signed {
                    clean.extend(self.peek());
                    self.pos += 1;
                }
                is_float = true;
                bad_underscore |= self.digits(&mut clean, system, &mut mixed);
            }
        }
        if self
            .peek()
            .is_some_and(|c| is_ident_continue(c) && c != '_')
        {
            return self.digit_name(start);
        }

        let span = self.span(start);
        let shown = self.src[start..self.pos].to_owned();
        if let Some(at) = mixed {
            let western: String = shown
                .chars()
                .map(|c| digit_value(c).map_or(c, |(d, _)| (b'0' + d) as char))
                .collect::<String>();
            let western = western.replace('٫', ".");
            let eastern = to_eastern(&western).replace('.', "٫");
            self.report(
                Diagnostic::error(
                    ErrorCode::MIXED_DIGITS,
                    format!("العدد «{shown}» يخلط أرقاماً عربية وغربية"),
                )
                .label(at, "هنا تغيّر نظام الأرقام")
                .help(format!("اكتبه بنظام واحد: {eastern} أو {western}"))
                .fix(format!("اكتبه {eastern}"), span, eastern)
                .fix(format!("اكتبه {western}"), span, western),
            );
        }
        if extra_dot || bad_underscore {
            let why = if extra_dot {
                "في العدد أكثر من فاصلة عشرية"
            } else {
                "الشرطة السفلية يجب أن تكون بين رقمين"
            };
            self.report(
                Diagnostic::error(
                    ErrorCode::BAD_NUMBER,
                    format!("العدد «{shown}» غير مكتوب بشكل صحيح"),
                )
                .label(span, why)
                .help("أمثلة صحيحة: ٣٫١٤ و ١_٠٠٠_٠٠٠"),
            );
            return self.push(TokenKind::Error, start);
        }
        if is_float {
            match clean.parse::<f64>() {
                Ok(v) if v.is_finite() => return self.push(TokenKind::Float(v), start),
                _ => {
                    self.report(
                        Diagnostic::error(
                            ErrorCode::BAD_NUMBER,
                            "العدد العشري أكبر مما يمكن تمثيله",
                        )
                        .label(span, "هذا العدد كبير جداً")
                        .help("أكبر عدد عشري ممكن حوالي ١٫٨e٣٠٨. الأعداد الصحيحة ليس لها حد"),
                    );
                    return self.push(TokenKind::Error, start);
                }
            }
        }
        self.push(TokenKind::Int(int_literal(&clean)), start);
    }

    /// يقرأ أرقاماً تفصل بينها شرطات سفلية. يرجع true إن كانت شرطة في غير مكانها.
    fn digits(
        &mut self,
        clean: &mut String,
        system: DigitSystem,
        mixed: &mut Option<Span>,
    ) -> bool {
        let mut bad = false;
        while let Some(c) = self.peek() {
            let at = self.pos;
            if let Some((d, s)) = digit_value(c) {
                self.pos += c.len_utf8();
                clean.push((b'0' + d) as char);
                if s != system {
                    let here = self.span(at);
                    match mixed {
                        Some(m) if m.end == here.start => *m = m.to(here),
                        Some(_) => {}
                        None => *mixed = Some(here),
                    }
                }
            } else if c == '_' {
                self.pos += 1;
                bad |= self.peek().and_then(digit_value).is_none();
            } else {
                break;
            }
        }
        bad
    }

    fn hex(&mut self, start: usize) {
        let from = self.pos;
        self.eat_while(is_ident_continue);
        let digits = self.src[from..self.pos].to_owned();
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return self.push(TokenKind::Int(hex_literal(&digits)), start);
        }
        let span = self.span(start);
        self.report(
            Diagnostic::error(ErrorCode::BAD_NUMBER, "العدد الست عشري غير مكتوب بشكل صحيح")
                .label(span, "بعد 0x تأتي الأرقام 0-9 والحروف A-F فقط")
                .help("مثال صحيح: 0x1F"),
        );
        self.push(TokenKind::Error, start);
    }

    fn digit_name(&mut self, start: usize) {
        let letters = self.pos;
        self.eat_while(is_ident_continue);
        let (digits, name) = (&self.src[start..letters], &self.src[letters..self.pos]);
        let help = if matches!(digits, "٠" | "۰") && name.starts_with(['x', 'X']) {
            "الأعداد الست عشرية تُكتب بأرقام غربية، مثل: 0x1F".to_owned()
        } else {
            format!("إن كنت تقصد اسماً، فضع الرقم في آخره: {name}{digits}")
        };
        let msg = format!("«{digits}{name}» يبدأ برقم، والاسم لا يبدأ برقم");
        let span = self.span(start);
        self.report(
            Diagnostic::error(ErrorCode::NAME_STARTS_WITH_DIGIT, msg)
                .label(span, "رقم متبوع بحروف")
                .help(help)
                .help("إن كنت تقصد الضرب، فاكتب * بين العدد والاسم"),
        );
        self.push(TokenKind::Error, start);
    }

    // ───── الرموز ─────

    fn symbol(&mut self, c: char) {
        use TokenKind::*;
        let start = self.pos;
        // الأطول أولاً.
        const SYMBOLS: &[(&str, TokenKind)] = &[
            ("**=", StarStarEq),
            ("//=", SlashSlashEq),
            ("**", StarStar),
            ("//", SlashSlash),
            ("==", EqEq),
            ("!=", NotEq),
            ("<=", LtEq),
            (">=", GtEq),
            ("+=", PlusEq),
            ("-=", MinusEq),
            ("*=", StarEq),
            ("/=", SlashEq),
            ("%=", PercentEq),
            ("؟؟", Coalesce),
            ("??", Coalesce),
            ("؟.", SafeDot),
            ("?.", SafeDot),
            ("|>", Pour),
            ("->", Arrow),
            ("=>", FatArrow),
            ("+", Plus),
            ("-", Minus),
            ("*", Star),
            ("/", Slash),
            ("%", Percent),
            ("=", Eq),
            ("<", Lt),
            (">", Gt),
            (",", Comma),
            ("،", Comma),
            (".", Dot),
            (":", Colon),
            ("|", Pipe),
            ("&", Amp),
            ("@", At),
            ("(", LParen),
            (")", RParen),
            ("[", LBracket),
            ("]", RBracket),
            ("{", LBrace),
            ("}", RBrace),
        ];
        let doubled = self.rest().starts_with("&&") || self.rest().starts_with("||");
        let known = SYMBOLS.iter().find(|(s, _)| self.rest().starts_with(s));
        let Some((text, kind)) = known.filter(|_| !doubled) else {
            return self.unknown(c);
        };
        self.pos += text.len();
        match kind {
            LParen | LBracket => self.depth().others += 1,
            LBrace => self.depth().braces += 1,
            RParen | RBracket => {
                let d = self.depth();
                d.others = d.others.saturating_sub(1);
            }
            RBrace => {
                if let Some(Ctx::Interp {
                    depth: Depth { braces: 0, .. },
                    ..
                }) = self.stack.last()
                {
                    self.stack.pop();
                    return self.push(InterpEnd, start);
                }
                let d = self.depth();
                d.braces = d.braces.saturating_sub(1);
            }
            _ => {}
        }
        self.push(kind.clone(), start);
    }

    fn unknown(&mut self, c: char) {
        let start = self.pos;
        // سلسلة من المحرف نفسه (مثل &&) خطأ واحد.
        self.eat_while(|x| x == c);
        let span = self.span(start);
        let shown = self.src[start..self.pos].to_owned();
        let instead = match c {
            '×' => Some(("للضرب", "*")),
            '÷' => Some(("للقسمة", "/")),
            '−' | '–' | '—' => Some(("للطرح", "-")),
            '≠' => Some(("لعدم المساواة", "!=")),
            '≥' => Some(("لأكبر أو يساوي", ">=")),
            '≤' => Some(("لأصغر أو يساوي", "<=")),
            '٪' => Some(("لباقي القسمة", "%")),
            '&' => Some(("للربط بين شرطين", "و")),
            '|' => Some(("للاختيار بين شرطين", "أو")),
            '!' => Some(("للنفي", "ليس")),
            '^' => Some(("للأس", "**")),
            '٬' => Some(("لفصل الآلاف", "_")),
            '٫' => None,
            _ => None,
        };
        let mut d = Diagnostic::error(
            ErrorCode::UNKNOWN_CHAR,
            format!("الرمز «{shown}» غير معروف في ضاد"),
        )
        .label(span, "لم أفهم هذا الرمز");
        d = match (instead, c) {
            (Some((use_for, right)), _) => {
                // الكلمات تحتاج مسافات حولها، بخلاف الرموز.
                let fixed = if right.is_ascii() {
                    right.to_owned()
                } else {
                    format!(" {right} ")
                };
                d.help(format!("{use_for} استخدم «{right}»")).fix(
                    format!("استبدل بـ «{right}»"),
                    span,
                    fixed,
                )
            }
            (None, '٫') => {
                d.help("الفاصلة العشرية تأتي بين رقمين، مثل ٣٫١٤. ولفصل العناصر استخدم ،")
            }
            (None, '؟' | '?') => d
                .help("ضع علامات الترقيم داخل نص، مثل: \"كيف حالك؟\"")
                .help("ولقيمة قد تكون «عدم»: القيمة؟.الخاصية أو القيمة ؟؟ البديل"),
            _ => d.help("احذفه، أو ضعه داخل علامتي تنصيص إن كان جزءاً من نص"),
        };
        self.report(d);
        self.push(TokenKind::Error, start);
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || unicode_ident::is_xid_start(c)
}

fn is_ident_continue(c: char) -> bool {
    unicode_ident::is_xid_continue(c)
}

/// هل يجمع جزء واحد من الاسم حروفاً عربية ولاتينية؟ الشرطة السفلية تفصل بين الأجزاء.
fn mixes_scripts(name: &str) -> bool {
    name.split('_').any(|part| {
        part.chars().any(|c| c.is_ascii_alphabetic())
            && part.chars().any(|c| {
                c.is_alphabetic() && matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}')
            })
    })
}
