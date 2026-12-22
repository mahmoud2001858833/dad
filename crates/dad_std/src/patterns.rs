use dad_macros::dad_module;

#[dad_module("_تعابير")]
mod module {
    use crate::os::bad_format;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Value};
    use regex::{Captures, Regex, RegexBuilder};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        /// التعابير المترجمة. البرنامج يعيد التعبير نفسه كثيراً، وترجمته أبطأ من البحث به.
        static READY: RefCell<HashMap<(String, bool), Regex>> = RefCell::new(HashMap::new());
    }

    fn compiled(cx: &Cx, pattern: &str, insensitive: bool) -> Eval<Regex> {
        let key = (pattern.to_owned(), insensitive);
        if let Some(r) = READY.with_borrow(|all| all.get(&key).cloned()) {
            return Ok(r);
        }
        let made = RegexBuilder::new(pattern)
            .case_insensitive(insensitive)
            .multi_line(true)
            .build();
        let r = made.map_err(|e| {
            let why = match &e {
                regex::Error::CompiledTooBig(_) => "التعبير أكبر من المسموح".to_owned(),
                _ => reason(&e.to_string()),
            };
            Box::<dad_runtime::Raise>::from(
                bad_format(
                    cx,
                    format!("التعبير النمطي غير صحيح: {why}"),
                    "تعذر فهم هذا التعبير",
                )
                .note(format!("التعبير: {pattern}"))
                .help("للبحث عن محرف خاص مثل ( أو + اكتب قبله \\\\، أو استخدم تعابير.حرفي(النص)"),
            )
        })?;
        READY.with_borrow_mut(|all| {
            if all.len() >= 256 {
                all.clear();
            }
            all.insert(key, r.clone());
        });
        Ok(r)
    }

    /// رسائل المكتبة إنجليزية، وهذه أكثرها حدوثاً.
    fn reason(text: &str) -> String {
        for (english, arabic) in [
            ("unclosed group", "قوس ( لم يُغلق"),
            ("unopened group", "قوس ) لم يُفتح"),
            ("unclosed character class", "قوس [ لم يُغلق"),
            (
                "repetition operator missing",
                "علامة تكرار مثل * أو + ليس قبلها ما يتكرر",
            ),
            ("unclosed counted repetition", "قوس { لم يُغلق"),
            ("repetition quantifier expects", "ينقص العدد بين { و}"),
            (
                "invalid repetition count",
                "الحد الأدنى للتكرار أكبر من الأقصى",
            ),
            ("invalid character class range", "مدى معكوس داخل [ ]"),
            ("unrecognized escape", "\\ وبعدها محرف لا معنى له هنا"),
            ("incomplete escape", "\\ في آخر التعبير"),
            ("look-around", "النظر إلى الأمام أو الخلف غير مدعوم"),
            ("backreferences", "الإشارة إلى مجموعة سابقة غير مدعومة"),
            ("duplicate capture group name", "اسم مجموعة مكرر"),
        ] {
            if text.contains(english) {
                return arabic.to_owned();
            }
        }
        "شكله لا يُفهم".to_owned()
    }

    /// يحوّل مواقع البايتات إلى أرقام محارف، وهي متزايدة في نتائج البحث.
    struct Counter<'a> {
        text: &'a str,
        byte: usize,
        chars: i64,
    }

    impl Counter<'_> {
        fn at(&mut self, byte: usize) -> i64 {
            if byte >= self.byte {
                self.chars += self.text[self.byte..byte].chars().count() as i64;
            } else {
                self.chars -= self.text[byte..self.byte].chars().count() as i64;
            }
            self.byte = byte;
            self.chars
        }
    }

    /// صف: قائمة المجموعات، كل واحدة (النص، البداية، النهاية) أو عدم، ثم قاموس الأسماء إلى أرقامها.
    fn shown(cx: &mut Cx, r: &Regex, c: &Captures, count: &mut Counter) -> Eval<Value> {
        let groups = c.iter().map(|g| match g {
            Some(m) => Value::tuple(vec![
                Value::text(m.as_str()),
                Value::Int(count.at(m.start())),
                Value::Int(count.at(m.end())),
            ]),
            None => Value::Null,
        });
        let groups = Value::list(groups.collect());
        let names = r.capture_names().enumerate();
        let names = names.filter_map(|(i, n)| Some((n?, Value::Int(i as i64))));
        let names = cx.dict(names.collect())?;
        Ok(Value::tuple(vec![groups, names]))
    }

    /// أول تطابق، أو عدم.
    #[dad_function("_ابحث")]
    fn find(
        cx: &mut Cx,
        #[ar("النمط")] pattern: String,
        #[ar("النص")] text: String,
        #[ar("بلا_حالة")] ci: bool,
        #[ar("كامل")] whole: bool,
    ) -> Eval<Value> {
        // المجموعة غير الملتقطة تجعل البدائل | كلها داخل حدود النص.
        let r = match whole {
            true => {
                compiled(cx, &pattern, ci)?;
                compiled(cx, &format!("\\A(?:{pattern})\\z"), ci)?
            }
            false => compiled(cx, &pattern, ci)?,
        };
        let mut count = Counter {
            text: &text,
            byte: 0,
            chars: 0,
        };
        match r.captures(&text) {
            Some(c) => shown(cx, &r, &c, &mut count),
            None => Ok(Value::Null),
        }
    }

    /// كل التطابقات.
    #[dad_function("_ابحث_الكل")]
    fn find_all(
        cx: &mut Cx,
        #[ar("النمط")] pattern: String,
        #[ar("النص")] text: String,
        #[ar("بلا_حالة")] ci: bool,
    ) -> Eval<Vec<Value>> {
        let r = compiled(cx, &pattern, ci)?;
        let mut count = Counter {
            text: &text,
            byte: 0,
            chars: 0,
        };
        let mut all = vec![];
        for c in r.captures_iter(&text) {
            all.push(shown(cx, &r, &c, &mut count)?);
        }
        Ok(all)
    }

    /// يقسم النص عند كل تطابق.
    /// المعاملات:
    ///   النمط: التعبير الذي يفصل بين الأجزاء
    ///   النص: ما نقسمه
    ///   بلا_حالة: صح ليتساوى الحرف الإنجليزي الكبير والصغير
    /// ترجع: قائمة نصوص
    /// الأخطاء: خطأ_قيمة إن كان التعبير غير صحيح
    /// مثال: تعابير.قسّم("[،,] *"، "أ، ب,ج") ← ["أ"، "ب"، "ج"]
    #[dad_function("قسّم")]
    fn split(
        cx: &mut Cx,
        #[ar("النمط")] pattern: String,
        #[ar("النص")] text: String,
        #[ar("بلا_حالة")]
        #[default(false)]
        ci: bool,
    ) -> Eval<Vec<Value>> {
        let r = compiled(cx, &pattern, ci)?;
        Ok(r.split(&text).map(Value::text).collect())
    }

    /// يضع البديل مكان كل تطابق.
    #[dad_function("_استبدل")]
    fn replace(
        cx: &mut Cx,
        #[ar("النمط")] pattern: String,
        #[ar("النص")] text: String,
        #[ar("البديل")] with: String,
        #[ar("العدد")] limit: i64,
        #[ar("بلا_حالة")] ci: bool,
    ) -> Eval<String> {
        let r = compiled(cx, &pattern, ci)?;
        let limit = usize::try_from(limit).unwrap_or(0);
        Ok(r.replacen(&text, limit, with.as_str()).into_owned())
    }

    /// نص يطابق نفسه حرفياً، بلا معنى خاص لأي محرف فيه.
    /// ترجع: نص يصلح جزءاً من تعبير
    /// مثال: تعابير.حرفي("١+١") ← "١\\+١"
    #[dad_function("حرفي")]
    fn escape(_cx: &mut Cx, #[ar("النص")] text: String) -> Eval<String> {
        Ok(regex::escape(&text))
    }
}

pub use module::MODULE;
