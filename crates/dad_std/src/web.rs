use dad_macros::dad_module;

#[dad_module("_http")]
mod module {
    use crate::background;
    use crate::folder::{self, Found, Slice};
    use crate::http::{
        open, send, Body, Got, Handed, Limits, Pieces, Reply, Request, Server, Trouble,
    };
    use crate::live::{Feed, Socket};
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, Fields, Pairs, PathArg, Raw, TextOrRaw};
    use dad_runtime::{Eval, Gc, Handle, Raise, Value};
    use std::io::{Seek, SeekFrom};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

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
            Trouble::Cut => ("انقطع الرد قبل أن يكتمل", "اطلبه مرة أخرى"),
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

    /// (الحالة، الرابط، الترويسات، النص، البايتات).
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
            Value::bytes(r.raw),
        ]))
    }

    fn duration(cx: &Cx, seconds: f64) -> Eval<Duration> {
        let wait = Duration::try_from_secs_f64(seconds).ok();
        wait.filter(|w| !w.is_zero()).ok_or_else(|| {
            let m = "المهلة عدد ثوانٍ أكبر من صفر";
            cx.error(ErrorCode::BAD_ARGUMENT, m, "هنا").into()
        })
    }

    fn request(
        cx: &Cx,
        method: String,
        url: &str,
        headers: Pairs,
        body: Option<TextOrRaw>,
        wait: f64,
    ) -> Eval<Request> {
        let url = escaped(url);
        if dad_host::jail::locked() {
            // رابط بلا اسم جهاز نعامله كجهاز غير مسموح.
            let (host, port) = crate::http::target(&url).unwrap_or_default();
            crate::os::may_connect(cx, &host, port)?;
        }
        let wait = duration(cx, wait)?;
        Ok(Request {
            method,
            url,
            headers: headers.0,
            body: body.map(|b| b.0),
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
        #[ar("المحتوى")] body: Option<TextOrRaw>,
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
        #[ar("المحتوى")] body: Option<TextOrRaw>,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<i64> {
        let r = request(cx, method, &url, headers, body, wait)?;
        Ok(background::start(move |_| {
            let got = send(r);
            Box::new(move |cx| shown(cx, &url, got))
        }))
    }

    const ENDED: &str = "البث مغلق";

    /// بث مفتوح، ورابطه لرسائل الخطأ. يُترك ما فيه حين يُغلق.
    struct Reading(Option<Pieces>, String);

    /// يرسل الطلب ويرجع حين يبدأ الرد: (الحالة، الرابط، الترويسات، البث).
    #[dad_function("_افتح_بثا")]
    fn open_stream(
        cx: &mut Cx,
        #[ar("الطريقة")] method: String,
        #[ar("الرابط")] url: String,
        #[ar("الترويسات")] headers: Pairs,
        #[ar("المحتوى")] body: Option<TextOrRaw>,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<Value> {
        let r = request(cx, method, &url, headers, body, wait)?;
        let got = background::run(cx, move || open(r))?.map_err(|e| failed(cx, &url, e))?;
        let headers = got.headers.iter();
        let headers = headers
            .map(|(k, v)| (k.as_str(), Value::text(v.as_str())))
            .collect();
        let headers = cx.dict(headers)?;
        Ok(Value::tuple(vec![
            Value::Int(got.status.into()),
            Value::text(got.url),
            headers,
            Handle::holding("بث", Reading(Some(got.pieces), url)),
        ]))
    }

    /// القطعة التالية من الرد كما وصلت، أو عدم في آخره.
    #[dad_function("_خذ_قطعة")]
    fn next_piece(
        cx: &mut Cx,
        #[ar("البث")] h: Gc<Handle>,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<Option<Raw>> {
        let wait = duration(cx, wait)?;
        let (pieces, url) = cx.handle(h, ENDED, |r: &mut Reading| (r.0.take(), r.1.clone()))?;
        let Some(pieces) = pieces else {
            return Ok(None);
        };
        let (got, pieces) = background::run(cx, move || (pieces.next(wait), pieces))?;
        // قطعة تأخرت قد تصل بعد هذا، فلا نترك البث.
        if matches!(got, Ok(Some(_)) | Err(Trouble::Late)) {
            cx.handle(h, ENDED, |r: &mut Reading| r.0 = Some(pieces))?;
        }
        match got {
            Ok(piece) => Ok(piece.map(Raw)),
            Err(e) => Err(failed(cx, &url, e)),
        }
    }

    /// يترك بقية الرد. إغلاقه مرتين لا يضر.
    #[dad_function("_أغلق_البث")]
    fn close_stream(cx: &mut Cx, #[ar("البث")] h: Gc<Handle>) -> Eval<()> {
        cx.handle(h, ENDED, |r: &mut Reading| r.0 = None)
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
        #[ar("أكبر_محتوى")] body: i64,
        #[ar("أكثر_اتصالات")] connections: i64,
        #[ar("المهلة")] wait: f64,
        #[ar("ترويسات_أمان")] safe_headers: bool,
    ) -> Eval<Value> {
        let Ok(port) = u16::try_from(port) else {
            return Err(cx
                .error(ErrorCode::BAD_ARGUMENT, "رقم المنفذ من ٠ إلى ٦٥٥٣٥", "هنا")
                .into());
        };
        let wait = duration(cx, wait)?;
        let (Ok(body), Ok(connections @ 1..)) = (u64::try_from(body), usize::try_from(connections))
        else {
            let m = "أكبر محتوى عدد بايتات لا يقل عن صفر، وأكثر اتصالات لا يقل عن ١";
            return Err(cx.error(ErrorCode::BAD_ARGUMENT, m, "هنا").into());
        };
        let limits = Limits {
            body,
            connections,
            wait,
            safe_headers,
        };
        crate::os::needs_real(cx, "الاستماع على منفذ")?;
        let server = Server::open(&host, port, limits).map_err(|e| {
            let (m, help) = match e.kind() {
                std::io::ErrorKind::AddrInUse => (
                    "المنفذ مشغول ببرنامج آخر",
                    "أوقف البرنامج الآخر، أو اختر منفذاً غيره",
                ),
                std::io::ErrorKind::PermissionDenied => {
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

    /// يتوقف عن الاستماع، وينتظر الردود التي بدأت.
    #[dad_function("_أوقف")]
    fn stop(cx: &mut Cx, #[ar("الخادم")] h: Gc<Handle>) -> Eval<()> {
        let server = h.with(|s: &mut Arc<Server>| s.clone());
        *h.data.borrow_mut() = None;
        match server {
            Some(s) => background::run(cx, move || s.close()),
            None => Ok(()),
        }
    }

    /// (مقبض الطلب، الطريقة، المسار، نص المعاملات، الترويسات، النص، البايتات، عنوان السائل).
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
            Value::text(got.text),
            Value::bytes(got.body),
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

    /// الملف الذي يقابل هذا الجزء من الرابط داخل المجلد. "" إن لم يوجد، و"/" إن لزمت شرطة في آخر الرابط.
    #[dad_function("_ملف_في_مجلد")]
    fn in_folder(
        _cx: &mut Cx,
        #[ar("المجلد")] root: PathArg,
        #[ar("الباقي")] rest: String,
    ) -> Eval<String> {
        Ok(match folder::find(&root.0, &rest) {
            Found::File(p) => p.to_string_lossy().into_owned(),
            Found::NeedsSlash => "/".into(),
            Found::None => String::new(),
        })
    }

    type FormPart = (String, Option<String>, String, Raw);

    /// أجزاء نموذج فيه ملفات: (الاسم، اسم الملف أو عدم، النوع، البايتات). عدم إن كان تالفاً.
    #[dad_function("_أجزاء_نموذج")]
    fn form_parts(
        _cx: &mut Cx,
        #[ar("النوع")] kind: String,
        #[ar("البايتات")] body: Raw,
    ) -> Eval<Option<Vec<FormPart>>> {
        let all = crate::multipart::parts(&kind, &body.0);
        Ok(all.map(|all| {
            let one = all.into_iter();
            one.map(|p| (p.name, p.file, p.kind, Raw(p.body.to_vec())))
                .collect()
        }))
    }

    /// ما في ترويسة Cookie. إن تكرر الاسم فالأول هو الأقرب إلى الصفحة.
    #[dad_function("_كوكيز")]
    fn cookies(cx: &mut Cx, #[ar("الترويسة")] text: String) -> Eval<Value> {
        let mut all: Vec<(String, String)> = vec![];
        for pair in text.split(';') {
            let Some((k, v)) = pair.split_once('=') else {
                continue;
            };
            let k = decoded(k.trim(), false);
            if !all.iter().any(|(name, _)| *name == k) {
                let v = v.trim();
                let bare = v.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
                all.push((k, decoded(bare.unwrap_or(v), false)));
            }
        }
        let all = all.iter().map(|(k, v)| (k.as_str(), Value::text(&**v)));
        cx.dict(all.collect())
    }

    /// رابط يصلح في ترويسة: ما ليس من محارف الروابط يصبح %XX، والباقي كما هو.
    #[dad_function("_رابط_ترويسة")]
    fn link(_cx: &mut Cx, #[ar("الرابط")] url: String) -> Eval<String> {
        Ok(escaped(&url))
    }

    fn check(cx: &Cx, headers: &Fields) -> Eval<()> {
        let Some(k) = crate::http::bad_header(&headers.0) else {
            return Ok(());
        };
        let instead = match k.to_ascii_lowercase().as_str() {
            "set-cookie" => "استعمل الجواب.ضع_كوكي(...)، فهي تقبل العربية",
            "location" => "استعمل http.تحويل(...)، فهي تقبل العربية",
            _ => "اسمها وقيمتها بمحارف إنجليزية في سطر واحد",
        };
        let m = format!("الترويسة «{k}» لا تصلح: {instead}");
        Err(cx
            .error(
                ErrorCode::BAD_ARGUMENT,
                m,
                "اسمها وقيمتها بمحارف إنجليزية في سطر واحد",
            )
            .help("للعربية في كوكي: الجواب.ضع_كوكي(...)، وفي رابط: http.رمّز_رابط(...)")
            .into())
    }

    fn status(n: i64) -> u16 {
        let n = u16::try_from(n).ok();
        n.filter(|s| (200..600).contains(s)).unwrap_or(500)
    }

    const TWICE: &str = "رُد على هذا الطلب من قبل";

    /// يرد بملف من القرص. ترجع خطأ إن لم يوجد، ولم يُرد على الطلب بعد.
    #[dad_function("_رد_بملف")]
    #[allow(clippy::too_many_arguments)]
    fn respond_file(
        cx: &mut Cx,
        #[ar("الطلب")] h: Gc<Handle>,
        #[ar("الحالة")] code: i64,
        #[ar("الترويسات")] headers: Fields,
        #[ar("المسار")] path: PathArg,
        #[ar("المحفوظ")] known: String,
        #[ar("الجزء")] range: String,
        #[ar("شرط_الجزء")] range_if: String,
    ) -> Eval<bool> {
        check(cx, &headers)?;
        let opened = || {
            let file = dad_host::fs::open(&path.0)?;
            let info = file.metadata()?;
            Ok::<_, std::io::Error>((file, info))
        };
        let Some((mut file, info)) = opened().ok().filter(|(_, m)| !m.is_dir()) else {
            return Ok(false);
        };
        let len = info.len();
        let when = info.modified().ok();
        let when = when.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        let tag = format!("\"{len:x}-{:x}\"", when.unwrap_or_default().as_nanos());
        let mut headers = headers.0;
        let usual = [
            ("Content-Type", folder::kind(Path::new(&path.0))),
            ("Cache-Control", "no-cache"),
            ("X-Content-Type-Options", "nosniff"),
            ("Accept-Ranges", "bytes"),
            ("ETag", tag.as_str()),
        ];
        for (k, v) in usual {
            if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(k)) {
                headers.push((k.into(), v.into()));
            }
        }
        let mut code = status(code);
        let mut size = len;
        if code == 200 {
            // نسخة الزائر من الملف قبل أن يتغير: لا نكمل عليها، بل نرسله كله.
            let same = range_if.is_empty() || range_if == tag;
            match folder::slice(&range, len) {
                _ if folder::fresh(&known, &tag) => code = 304,
                Slice::Part(from, n) if same && file.seek(SeekFrom::Start(from)).is_ok() => {
                    (code, size) = (206, n);
                    let shown = format!("bytes {from}-{}/{len}", from + n - 1);
                    headers.push(("Content-Range".into(), shown));
                }
                Slice::Outside if same => {
                    (code, size) = (416, 0);
                    headers.push(("Content-Range".into(), format!("bytes */{len}")));
                }
                _ => {}
            }
        }
        if let Some(request) = cx.handle(h, TWICE, |a: &mut Asked| a.0.take())? {
            request.respond(code, headers, Body::File(file, size));
        }
        Ok(true)
    }

    /// يرد على طلب. المحتوى نص بترميز UTF-8، أو بايتات.
    #[dad_function("_رد")]
    fn respond(
        cx: &mut Cx,
        #[ar("الطلب")] h: Gc<Handle>,
        #[ar("الحالة")] code: i64,
        #[ar("الترويسات")] headers: Fields,
        #[ar("المحتوى")] body: TextOrRaw,
    ) -> Eval<()> {
        check(cx, &headers)?;
        let Some(request) = cx.handle(h, TWICE, |a: &mut Asked| a.0.take())? else {
            return Ok(());
        };
        // الإرسال في خيط الاتصال: من أغلق المتصفح أو أبطأ لا يعطل غيره.
        request.respond(status(code), headers.0, Body::Bytes(body.0));
        Ok(())
    }

    /// رد يبقى مفتوحاً، ويصل فيه كل ما يُنشر في القناة.
    #[dad_function("_رد_ببث")]
    fn respond_stream(
        cx: &mut Cx,
        #[ar("الطلب")] h: Gc<Handle>,
        #[ar("الحالة")] code: i64,
        #[ar("الترويسات")] headers: Fields,
        #[ar("الاشتراك")] feed: Gc<Handle>,
    ) -> Eval<()> {
        check(cx, &headers)?;
        let feed = cx.handle(feed, TWICE, |f: &mut Arc<Feed>| f.clone())?;
        if let Some(request) = cx.handle(h, TWICE, |a: &mut Asked| a.0.take())? {
            request.respond(status(code), headers.0, Body::Stream(feed));
        }
        Ok(())
    }

    /// يحوّل الاتصال إلى مقبس. عدم إن لم يكن المفتاح صالحاً، ولم يُرد على الطلب بعد.
    #[dad_function("_اقبل_مقبس")]
    fn upgrade(
        cx: &mut Cx,
        #[ar("الطلب")] h: Gc<Handle>,
        #[ar("المفتاح")] key: String,
    ) -> Eval<Value> {
        let Some(answer) = crate::http::accept(&key) else {
            return Ok(Value::Null);
        };
        let socket = Arc::new(Socket::default());
        if let Some(request) = cx.handle(h, TWICE, |a: &mut Asked| a.0.take())? {
            let headers = vec![
                ("Upgrade".to_owned(), "websocket".to_owned()),
                ("Sec-WebSocket-Accept".to_owned(), answer),
            ];
            request.respond(101, headers, Body::Socket(socket.clone()));
        }
        Ok(Handle::holding("مقبس", socket))
    }

    /// يعرض الخطأ كاملاً بمكانه، كما يظهر خطأ لم يلتقطه أحد، ويكمل البرنامج.
    #[dad_function("_بلغ_خطأ")]
    fn report(cx: &mut Cx, #[ar("الخطأ")] e: Value, #[ar("أين")] note: String) -> Eval<()> {
        if let Value::Instance(i) = e {
            cx.rt.report(&i, note);
        }
        Ok(())
    }
}

pub use module::MODULE;
