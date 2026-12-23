use dad_macros::dad_module;

#[dad_module("_شبكة")]
mod module {
    use crate::background;
    use dad_diagnostics::ErrorCode;
    use dad_host::time::Instant;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{Eval, Gc, Handle, Raise, Value};
    use std::io::{Error, ErrorKind, Read, Write};
    use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
    use std::time::Duration;

    const CLOSED: &str = "الاتصال مغلق";

    struct Link {
        stream: TcpStream,
        /// ما وصل ولم يُطلب بعد. قد ينقطع الحرف العربي بين قطعتين.
        rest: Vec<u8>,
        ended: bool,
    }

    fn failed(cx: &Cx, place: &str, e: &Error) -> Box<Raise> {
        let (m, help) = match e.kind() {
            ErrorKind::ConnectionRefused => (
                "رفض الجهاز الآخر الاتصال",
                "تأكد أن الخادم يعمل، ومن رقم المنفذ",
            ),
            ErrorKind::TimedOut | ErrorKind::WouldBlock => {
                ("تأخر الجهاز الآخر أكثر من المهلة", "زد المهلة، أو حاول لاحقاً")
            }
            ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::ConnectionAborted => {
                ("قطع الجهاز الآخر الاتصال", "اتصل من جديد")
            }
            ErrorKind::AddrInUse => (
                "المنفذ مشغول ببرنامج آخر",
                "أوقف البرنامج الآخر، أو اختر منفذاً غيره",
            ),
            ErrorKind::PermissionDenied => ("المنفذ يحتاج صلاحية خاصة", "اختر منفذاً أكبر من ١٠٢٣"),
            _ => ("تعذر الاتصال", "تأكد من العنوان ومن اتصالك بالشبكة"),
        };
        let mut d = cx
            .error(ErrorCode::NETWORK, m, "مشكلة في الشبكة")
            .help(help);
        if !place.is_empty() {
            d = d.note(format!("العنوان: {place}"));
        }
        if m == "تعذر الاتصال" {
            d = d.note(format!("السبب من نظام التشغيل: {e}"));
        }
        d.into()
    }

    fn port(cx: &Cx, n: i64) -> Eval<u16> {
        u16::try_from(n).map_err(|_| {
            cx.error(ErrorCode::BAD_ARGUMENT, "رقم المنفذ من ٠ إلى ٦٥٥٣٥", "هنا")
                .into()
        })
    }

    fn wait(cx: &Cx, seconds: Option<f64>) -> Eval<Option<Duration>> {
        let Some(s) = seconds else { return Ok(None) };
        match Duration::try_from_secs_f64(s) {
            Ok(d) if !d.is_zero() => Ok(Some(d)),
            _ => Err(cx
                .error(
                    ErrorCode::BAD_ARGUMENT,
                    "المهلة عدد ثوانٍ أكبر من صفر",
                    "هنا",
                )
                .into()),
        }
    }

    /// يكرر محاولة قصيرة حتى تنجح أو تنتهي المهلة، ويفحص Ctrl+C بينها.
    fn until<T>(
        cx: &mut Cx,
        limit: Option<Duration>,
        mut attempt: impl FnMut() -> std::io::Result<T>,
    ) -> Eval<T> {
        cx.rt.flush();
        let start = Instant::now();
        let mut pause = Duration::from_micros(50);
        loop {
            match attempt() {
                Ok(v) => return Ok(v),
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) =>
                {
                    let at = cx.span();
                    cx.rt.tick(at)?;
                    if limit.is_some_and(|l| start.elapsed() >= l) {
                        return Err(failed(cx, "", &ErrorKind::TimedOut.into()));
                    }
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
                Err(e) => return Err(failed(cx, "", &e)),
            }
        }
    }

    const LONGEST_PAUSE: Duration = Duration::from_millis(5);

    fn link(stream: TcpStream) -> std::io::Result<Value> {
        // لا مهلة على المقبس نفسه: ويندوز لا يضمن حاله بعد إرسال انتهت مهلته، فلا يجوز أن نعيد.
        stream.set_nonblocking(true)?;
        let _ = stream.set_nodelay(true);
        Ok(Handle::holding(
            "اتصال",
            Link {
                stream,
                rest: vec![],
                ended: false,
            },
        ))
    }

    /// يتصل بجهاز آخر.
    #[dad_function("_اتصل")]
    fn connect(
        cx: &mut Cx,
        #[ar("العنوان")] host: String,
        #[ar("المنفذ")] n: i64,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<Value> {
        if dad_host::IN_BROWSER {
            return Err(crate::os::needs_device(cx, "الاتصال المباشر بجهاز آخر"));
        }
        let n = port(cx, n)?;
        let limit = wait(cx, seconds)?.unwrap_or(Duration::from_secs(3600));
        let place = format!("{host}:{n}");
        let got = background::run(cx, move || {
            let mut last = Error::from(ErrorKind::NotFound);
            for a in (host.as_str(), n).to_socket_addrs()? {
                match TcpStream::connect_timeout(&a, limit) {
                    Ok(s) => return Ok(s),
                    Err(e) => last = e,
                }
            }
            Err(last)
        })?;
        got.and_then(link).map_err(|e| failed(cx, &place, &e))
    }

    fn with<R>(cx: &Cx, h: Gc<Handle>, f: impl FnOnce(&mut Link) -> R) -> Eval<R> {
        cx.handle(h, CLOSED, f)
    }

    /// يرسل نصاً كله.
    #[dad_function("_أرسل")]
    fn send(
        cx: &mut Cx,
        #[ar("الاتصال")] h: Gc<Handle>,
        #[ar("النص")] text: String,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<()> {
        let limit = wait(cx, seconds)?;
        let mut stream = with(cx, h, |l| l.stream.try_clone())?.map_err(|e| failed(cx, "", &e))?;
        let mut left = text.as_bytes();
        while !left.is_empty() {
            let n = until(cx, limit, || match stream.write(left)? {
                0 => Err(ErrorKind::BrokenPipe.into()),
                n => Ok(n),
            })?;
            left = &left[n..];
        }
        Ok(())
    }

    /// يقرأ قطعة من الشبكة إلى `rest`. خطأ إن انتهى الاتصال.
    fn fill(cx: &mut Cx, h: Gc<Handle>, limit: Option<Duration>) -> Eval<bool> {
        if with(cx, h, |l| l.ended)? {
            return Ok(false);
        }
        let mut stream = with(cx, h, |l| l.stream.try_clone())?.map_err(|e| failed(cx, "", &e))?;
        let mut buf = vec![0; 64 << 10];
        let n = until(cx, limit, || stream.read(&mut buf))?;
        with(cx, h, |l| {
            l.ended = n == 0;
            l.rest.extend_from_slice(&buf[..n]);
            n > 0
        })
    }

    fn text(bytes: Vec<u8>) -> Value {
        Value::text(String::from_utf8_lossy(&bytes))
    }

    /// ما وصل حتى الآن، وينتظر إن لم يصل شيء. عدم إن أغلق الطرف الآخر.
    #[dad_function("_استقبل")]
    fn receive(
        cx: &mut Cx,
        #[ar("الاتصال")] h: Gc<Handle>,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<Value> {
        let limit = wait(cx, seconds)?;
        loop {
            let ready = with(cx, h, |l| {
                let whole = match std::str::from_utf8(&l.rest) {
                    // آخر حرف لم يكتمل: نتركه للقطعة التالية.
                    Err(e) if e.error_len().is_none() && !l.ended => e.valid_up_to(),
                    _ => l.rest.len(),
                };
                (whole > 0).then(|| l.rest.drain(..whole).collect::<Vec<_>>())
            })?;
            if let Some(bytes) = ready {
                return Ok(text(bytes));
            }
            if !fill(cx, h, limit)? && with(cx, h, |l| l.rest.is_empty())? {
                return Ok(Value::Null);
            }
        }
    }

    /// سطر واحد بلا علامة نهايته. عدم إن أغلق الطرف الآخر.
    #[dad_function("_استقبل_سطرا")]
    fn receive_line(
        cx: &mut Cx,
        #[ar("الاتصال")] h: Gc<Handle>,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<Value> {
        let limit = wait(cx, seconds)?;
        loop {
            let ready = with(cx, h, |l| {
                let end = l.rest.iter().position(|b| *b == b'\n');
                let mut line: Vec<u8> = match end {
                    Some(i) => l.rest.drain(..=i).collect(),
                    None if l.ended && !l.rest.is_empty() => std::mem::take(&mut l.rest),
                    None => return None,
                };
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                Some(line)
            })?;
            if let Some(line) = ready {
                return Ok(text(line));
            }
            if !fill(cx, h, limit)? && with(cx, h, |l| l.rest.is_empty())? {
                return Ok(Value::Null);
            }
        }
    }

    /// يغلق اتصالاً أو مستمعاً. مرتان لا تضران.
    #[dad_function("_أغلق")]
    fn close(_cx: &mut Cx, #[ar("المقبض")] h: Gc<Handle>) -> Eval<()> {
        h.with(|l: &mut Link| {
            let _ = l.stream.shutdown(Shutdown::Both);
        });
        *h.data.borrow_mut() = None;
        Ok(())
    }

    /// (العنوان، المنفذ) للطرف الآخر.
    #[dad_function("_الطرف_الآخر")]
    fn peer(cx: &mut Cx, #[ar("الاتصال")] h: Gc<Handle>) -> Eval<Value> {
        let a = with(cx, h, |l| l.stream.peer_addr())?.map_err(|e| failed(cx, "", &e))?;
        Ok(address(a))
    }

    fn address(a: SocketAddr) -> Value {
        Value::tuple(vec![
            Value::text(a.ip().to_string()),
            Value::Int(a.port().into()),
        ])
    }

    /// يستمع للاتصالات. يرجع (المقبض، المنفذ).
    #[dad_function("_استمع")]
    fn listen(
        cx: &mut Cx,
        #[ar("العنوان")] host: String,
        #[ar("المنفذ")] n: i64,
    ) -> Eval<(Value, i64)> {
        if dad_host::IN_BROWSER {
            return Err(crate::os::needs_device(cx, "الاستماع على منفذ"));
        }
        let n = port(cx, n)?;
        let made = TcpListener::bind((host.as_str(), n)).and_then(|l| {
            l.set_nonblocking(true)?;
            let port = l.local_addr()?.port();
            Ok((Handle::holding("مستمع", l), port.into()))
        });
        made.map_err(|e| failed(cx, &format!("{host}:{n}"), &e))
    }

    /// ينتظر اتصالاً ويقبله.
    #[dad_function("_اقبل")]
    fn accept(
        cx: &mut Cx,
        #[ar("المستمع")] h: Gc<Handle>,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<Value> {
        let limit = wait(cx, seconds)?;
        let l = cx.handle(h, "المستمع مغلق", |l: &mut TcpListener| {
            l.try_clone()
        })?;
        let l = l.map_err(|e| failed(cx, "", &e))?;
        let (stream, _) = until(cx, limit, || l.accept())?;
        link(stream).map_err(|e| failed(cx, "", &e))
    }

    /// يفتح منفذ UDP. يرجع (المقبض، المنفذ).
    #[dad_function("_افتح_udp")]
    fn udp(
        cx: &mut Cx,
        #[ar("العنوان")] host: String,
        #[ar("المنفذ")] n: i64,
    ) -> Eval<(Value, i64)> {
        if dad_host::IN_BROWSER {
            return Err(crate::os::needs_device(cx, "الاتصال المباشر بجهاز آخر"));
        }
        let n = port(cx, n)?;
        let made = UdpSocket::bind((host.as_str(), n)).and_then(|s| {
            s.set_nonblocking(true)?;
            let port = s.local_addr()?.port();
            Ok((Handle::holding("udp", s), port.into()))
        });
        made.map_err(|e| failed(cx, &format!("{host}:{n}"), &e))
    }

    /// يرسل رسالة UDP واحدة.
    #[dad_function("_أرسل_إلى")]
    fn send_to(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("النص")] text: String,
        #[ar("العنوان")] host: String,
        #[ar("المنفذ")] n: i64,
    ) -> Eval<()> {
        let n = port(cx, n)?;
        let sent = cx.handle(h, CLOSED, |s: &mut UdpSocket| {
            s.send_to(text.as_bytes(), (host.as_str(), n))
        })?;
        sent.map(|_| ())
            .map_err(|e| failed(cx, &format!("{host}:{n}"), &e))
    }

    /// ينتظر رسالة UDP. يرجع (النص، (العنوان، المنفذ)).
    #[dad_function("_استقبل_من")]
    fn receive_from(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<(Value, Value)> {
        let limit = wait(cx, seconds)?;
        let s = cx.handle(h, CLOSED, |s: &mut UdpSocket| s.try_clone())?;
        let s = s.map_err(|e| failed(cx, "", &e))?;
        let mut buf = vec![0; 64 << 10];
        let (n, from) = until(cx, limit, || {
            // ويندوز يخبرنا هنا أن رسالة أرسلناها من قبل لم تجد من يستقبلها. وليست خطأ في الاستقبال.
            s.recv_from(&mut buf).map_err(|e| match e.kind() {
                ErrorKind::ConnectionReset => ErrorKind::Interrupted.into(),
                _ => e,
            })
        })?;
        buf.truncate(n);
        Ok((text(buf), address(from)))
    }
}

pub use module::MODULE;
