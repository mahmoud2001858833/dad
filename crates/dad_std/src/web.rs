use dad_macros::dad_module;

#[dad_module("_http")]
mod module {
    use crate::background;
    use crate::http::{send, Got, Handed, Reply, Request, Server, Trouble};
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, Pairs};
    use dad_runtime::{Eval, Gc, Handle, Raise, Value};
    use std::sync::Arc;
    use std::time::Duration;

    // ───── الطلب ─────

    fn failed(cx: &Cx, url: &str, e: Trouble) -> Box<Raise> {
        let bad = |m: &str, help: &str| -> Box<Raise> {
            cx.error(ErrorCode::BAD_ARGUMENT, m, "هنا")
                .note(format!("الرابط: {url}"))
                .help(help)
                .into()
        };
        let (message, help) = match e {
            Trouble::BadUrl => {
                return bad(
                    "الرابط أو الترويسات غير صحيحة",
                    "الرابط يبدأ بـ http:// أو https://",
                )
            }
            Trouble::NoTls => {
                return bad(
                    "هذه النسخة من ضاد بُنيت بلا دعم https",
                    "ابنِ ضاد مع الميزة https",
                )
            }
            Trouble::Late => ("تأخر الرد أكثر من المهلة", "زد المهلة، مثل: المهلة = ٦٠"),
            Trouble::NoHost => (
                "لا يوجد خادم بهذا الاسم",
                "تأكد من كتابة الرابط، ومن اتصالك بالإنترنت",
            ),
            Trouble::Redirects => ("حوّلنا الخادم مرات كثيرة", "الرابط يدور على نفسه"),
            Trouble::TooBig => ("الرد أكبر من ٦٤ ميغابايت", "اطلب جزءاً أصغر"),
            Trouble::Refused => (
                "رفض الجهاز الآخر الاتصال",
                "تأكد أن الخادم يعمل، ومن رقم المنفذ",
            ),
            Trouble::Other(_) if dad_host::IN_BROWSER => (
                "تعذر الاتصال بالخادم",
                "المتصفح لا يسمح إلا بخوادم تأذن للصفحات الأخرى (CORS). جرّب من جهازك",
            ),
            Trouble::Other(_) => ("تعذر الاتصال بالخادم", "تأكد من الرابط ومن اتصالك بالإنترنت"),
        };
        let d = cx
            .error(ErrorCode::NETWORK, message, "تعذر هذا الطلب")
            .note(format!("الرابط: {url}"))
            .help(help);
        match e {
            Trouble::Other(why) if !why.is_empty() => d.note(format!("السبب: {why}")),
            _ => d,
        }
        .into()
    }

    /// (الحالة، الرابط، الترويسات، النص).
    fn shown(cx: &mut Cx, url: &str, r: Result<Reply, Trouble>) -> Eval<Value> {
        let r = r.map_err(|e| failed(cx, url, e))?;
        let headers = r
            .headers
            .iter()
            .map(|(k, v)| (k.as_str(), Value::text(v.as_str())))
            .collect();
        let headers = cx.dict(headers)?;
        Ok(Value::tuple(vec![
            Value::Int(r.status.into()),
            Value::text(r.url),
            headers,
            Value::text(r.text),
        ]))
    }

    fn request(
        cx: &Cx,
        method: String,
        url: &str,
        headers: Pairs,
        body: Option<String>,
        wait: f64,
    ) -> Eval<Request> {
        let url = escaped(url);
        if dad_host::jail::locked() {
            // رابط بلا اسم جهاز نعامله كجهاز غير مسموح.
            let (host, port) = crate::http::target(&url).unwrap_or_default();
            crate::os::may_connect(cx, &host, port)?;
        }
        let wait = Duration::try_from_secs_f64(wait)
            .ok()
            .filter(|w| !w.is_zero());
        let Some(wait) = wait else {
            return Err(cx
                .error(
                    ErrorCode::BAD_ARGUMENT,
                    "المهلة عدد ثوانٍ أكبر من صفر",
                    "هنا",
                )
                .into());
        };
        Ok(Request {
            method,
            url,
            headers: headers.0,
            body,
            wait,
        })
    }

    /// يطلب وينتظر الرد.
    #[dad_function("_اطلب")]
    fn fetch(
        cx: &mut Cx,
        #[ar("الطريقة")] method: String,
        #[ar("الرابط")] url: String,
        #[ar("الترويسات")] headers: Pairs,
        #[ar("المحتوى")] body: Option<String>,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<Value> {
        let r = request(cx, method, &url, headers, body, wait)?;
        let got = background::run(cx, move || send(r))?;
        shown(cx, &url, got)
    }

    /// يبدأ طلباً لحلقة الأحداث، ويرجع رقمه.
    #[dad_function("_ابدأ_طلبا")]
    fn begin(
        cx: &mut Cx,
        #[ar("الطريقة")] method: String,
        #[ar("الرابط")] url: String,
        #[ar("الترويسات")] headers: Pairs,
        #[ar("المحتوى")] body: Option<String>,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<i64> {
        let r = request(cx, method, &url, headers, body, wait)?;
        Ok(background::start(move |_| {
            let got = send(r);
            Box::new(move |cx| shown(cx, &url, got))
        }))
    }

    /// ما ليس من محارف الروابط يصبح %XX، والباقي يبقى.
    fn escaped(url: &str) -> String {
        let keep = |b: u8| {
            b.is_ascii_graphic()
                && !matches!(
                    b,
                    b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}'
                )
        };
        percent(url, keep)
    }

    fn percent(text: &str, keep: impl Fn(u8) -> bool) -> String {
        let mut out = String::new();
        for b in text.bytes() {
            if keep(b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    /// يكتب نصاً ليصلح جزءاً من رابط: كل ما ليس حرفاً إنجليزياً أو رقماً يصبح %XX.
    /// ترجع: نص
    /// مثال: http.رمّز_رابط("أ&ب") ← "%D8%A3%26%D8%A8"
    #[dad_function("رمّز_رابط")]
    fn quote(_cx: &mut Cx, #[ar("النص")] text: String) -> Eval<String> {
        Ok(percent(&text, |b| {
            b.is_ascii_alphanumeric() || b"-._~".contains(&b)
        }))
    }

    /// عكس رمّز_رابط. وعلامة + تصبح فراغاً.
    /// ترجع: نص
    /// مثال: http.فك_رابط("%D8%A3+1") ← "أ 1"
    #[dad_function("فك_رابط")]
    fn unquote(_cx: &mut Cx, #[ar("النص")] text: String) -> Eval<String> {
        Ok(decoded(&text, true))
    }

    fn decoded(text: &str, plus: bool) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            let hex = bytes.get(i + 1..i + 3).and_then(|h| {
                h.iter().all(u8::is_ascii_hexdigit).then_some(())?;
                u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()
            });
            match (bytes[i], hex) {
                (b'%', Some(b)) => {
                    out.push(b);
                    i += 2;
                }
                (b'+', _) if plus => out.push(b' '),
                (b, _) => out.push(b),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    // ───── الخادم ─────

    struct Asked(Option<Handed>);

    const CLOSED: &str = "الخادم متوقف";

    /// يستمع على المنفذ. ٠ لأي منفذ فارغ.
    #[dad_function("_استمع")]
    fn listen(
        cx: &mut Cx,
        #[ar("العنوان")] host: String,
        #[ar("المنفذ")] port: i64,
    ) -> Eval<Value> {
        let Ok(port) = u16::try_from(port) else {
            return Err(cx
                .error(ErrorCode::BAD_ARGUMENT, "رقم المنفذ من ٠ إلى ٦٥٥٣٥", "هنا")
                .into());
        };
        crate::os::needs_real(cx, "الاستماع على منفذ")?;
        let server = Server::open(&host, port).map_err(|kind| {
            let (m, help) = match kind {
                Some(std::io::ErrorKind::AddrInUse) => (
                    "المنفذ مشغول ببرنامج آخر",
                    "أوقف البرنامج الآخر، أو اختر منفذاً غيره",
                ),
                Some(std::io::ErrorKind::PermissionDenied) => {
                    ("المنفذ يحتاج صلاحية خاصة", "اختر منفذاً أكبر من ١٠٢٣")
                }
                _ => ("تعذر الاستماع على هذا العنوان", "جرّب العنوان 127.0.0.1"),
            };
            Box::<Raise>::from(
                cx.error(ErrorCode::NETWORK, m, "تعذر تشغيل الخادم")
                    .note(format!("العنوان: {host}:{port}"))
                    .help(help),
            )
        })?;
        Ok(Handle::holding("خادم", Arc::new(server)))
    }

    /// المنفذ الذي يستمع عليه.
    #[dad_function("_المنفذ")]
    fn port(cx: &mut Cx, #[ar("الخادم")] h: Gc<Handle>) -> Eval<i64> {
        cx.handle(h, CLOSED, |s: &mut Arc<Server>| s.port().into())
    }

    /// يتوقف عن الاستماع.
    #[dad_function("_أوقف")]
    fn stop(_cx: &mut Cx, #[ar("الخادم")] h: Gc<Handle>) -> Eval<()> {
        *h.data.borrow_mut() = None;
        Ok(())
    }

    /// (مقبض الطلب، الطريقة، المسار، نص المعاملات، الترويسات، المحتوى، عنوان السائل).
    fn asked(cx: &mut Cx, got: Option<Got>) -> Eval<Value> {
        let Some(got) = got else {
            return Ok(Value::Null);
        };
        let headers = got
            .headers
            .iter()
            .map(|(k, v)| (k.as_str(), Value::text(v.as_str())))
            .collect();
        let headers = cx.dict(headers)?;
        let (path, query) = match got.url.split_once('?') {
            Some((p, q)) => (decoded(p, false), q.to_owned()),
            None => (decoded(&got.url, false), String::new()),
        };
        Ok(Value::tuple(vec![
            Handle::holding("طلب", Asked(Some(got.handed))),
            Value::text(got.method),
            Value::text(path),
            Value::text(query),
            headers,
            Value::text(got.body),
            Value::text(got.from),
        ]))
    }

    fn server(cx: &Cx, h: Gc<Handle>) -> Eval<Arc<Server>> {
        cx.handle(h, CLOSED, |s: &mut Arc<Server>| s.clone())
    }

    /// الطلب التالي، أو عدم إن لم يصل شيء خلال المهلة.
    #[dad_function("_الطلب_التالي")]
    fn next(
        cx: &mut Cx, #[ar("الخادم")] h: Gc<Handle>, #[ar("المهلة")] wait: f64
    ) -> Eval<Value> {
        let s = server(cx, h)?;
        let wait = Duration::try_from_secs_f64(wait).unwrap_or_default();
        let got = background::run(cx, move || s.next(wait))?;
        asked(cx, got)
    }

    /// يبدأ انتظار الطلب التالي لحلقة الأحداث، ويرجع رقمه.
    #[dad_function("_ابدأ_انتظار_طلب")]
    fn begin_next(cx: &mut Cx, #[ar("الخادم")] h: Gc<Handle>) -> Eval<i64> {
        let s = server(cx, h)?;
        Ok(background::start(move |cancel| {
            let mut got = None;
            while got.is_none() && !cancel.cancelled() {
                got = s.next(Duration::from_millis(100));
            }
            Box::new(move |cx| asked(cx, got))
        }))
    }

    /// يرد على طلب. المحتوى نص بترميز UTF-8.
    #[dad_function("_رد")]
    fn respond(
        cx: &mut Cx,
        #[ar("الطلب")] h: Gc<Handle>,
        #[ar("الحالة")] status: i64,
        #[ar("الترويسات")] headers: Pairs,
        #[ar("المحتوى")] body: String,
    ) -> Eval<()> {
        if let Some(k) = crate::http::bad_header(&headers.0) {
            let m = format!("الترويسة «{k}» لا تصلح");
            return Err(cx
                .error(
                    ErrorCode::BAD_ARGUMENT,
                    m,
                    "اسمها وقيمتها بمحارف إنجليزية في سطر واحد",
                )
                .into());
        }
        let Some(request) = cx.handle(h, "رُد على هذا الطلب من قبل", |a: &mut Asked| a.0.take())?
        else {
            return Ok(());
        };
        let status = u16::try_from(status)
            .ok()
            .filter(|s| (200..600).contains(s))
            .unwrap_or(500);
        // من أغلق المتصفح قبل الرد لا يُسقط الخادم. والإرسال في خيط آخر، فلا يعطل البطيء غيره.
        background::start(move |_| {
            request.respond(status, headers.0, body);
            Box::new(|_| Ok(Value::Null))
        });
        Ok(())
    }
}

pub use module::MODULE;
