//! الحديث مع لوحة إلكترونية (أردوينو، ESP32) موصولة بسلك USB.

use dad_macros::dad_module;

#[dad_module("_تسلسلي")]
mod module {
    use super::{device, Line};
    use dad_diagnostics::ErrorCode;
    use dad_host::time::Instant;
    use dad_runtime::bridge::{Cx, Raw, TextOrRaw};
    use dad_runtime::{Eval, Gc, Handle, Raise, Value};
    use std::io::{Error, ErrorKind, Read, Write};
    use std::rc::Rc;
    use std::time::Duration;

    const CLOSED: &str = "المنفذ التسلسلي مغلق";
    const WHAT: &str = "الاتصال بجهاز موصول بسلك";
    const LONGEST_PAUSE: Duration = Duration::from_millis(4);
    /// جهاز يرسل بلا علامة نهاية سطر لا يملأ الذاكرة.
    const LONGEST_LINE: usize = 1 << 20;

    struct Port {
        file: Rc<Line>,
        rest: Vec<u8>,
    }

    fn failed(cx: &Cx, name: &str, e: &Error) -> Box<Raise> {
        let (m, help) = match e.kind() {
            ErrorKind::NotFound => (
                "لا جهاز موصولاً بهذا المنفذ",
                "تأكد من السلك، فبعض الأسلاك للشحن وحده. ولترى الموصول: تسلسلي.المنافذ()",
            ),
            ErrorKind::ResourceBusy => (
                "المنفذ يستعمله برنامج آخر",
                "أغلق البرنامج الآخر، مثل شاشة المراقبة في Arduino IDE",
            ),
            ErrorKind::PermissionDenied => (
                "لا صلاحية لفتح المنفذ",
                "على لينكس أضف حسابك إلى مجموعة dialout ثم ادخل من جديد",
            ),
            ErrorKind::TimedOut => (
                "لم يرد الجهاز قبل انتهاء المهلة",
                "تأكد أن السرعة هنا هي نفسها في برنامج الجهاز، أو زد المهلة",
            ),
            ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe => {
                ("انفصل الجهاز", "تأكد من السلك، ثم افتح المنفذ من جديد")
            }
            ErrorKind::InvalidInput => (
                "السرعة أو المنفذ لا يقبله النظام",
                "جرّب ٩٦٠٠ أو ١١٥٢٠٠، وتأكد أن الاسم من تسلسلي.المنافذ()",
            ),
            ErrorKind::Unsupported => (
                "المنافذ التسلسلية لا تعمل على هذا النظام بعد",
                "تعمل على ماك ولينكس. وعلى غيرهما صِل الجهاز بالشبكة واستعمل وحدة شبكة",
            ),
            _ => ("تعذر الحديث مع الجهاز", "افصل السلك ثم صِله من جديد"),
        };
        let mut d = cx
            .error(ErrorCode::NETWORK, m, "مشكلة في المنفذ التسلسلي")
            .help(help);
        if !name.is_empty() {
            d = d.note(format!("المنفذ: {name}"));
        }
        if m == "تعذر الحديث مع الجهاز" {
            d = d.note(format!("السبب من نظام التشغيل: {e}"));
        }
        d.into()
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
        start: Instant,
        limit: Option<Duration>,
        mut attempt: impl FnMut() -> std::io::Result<T>,
    ) -> Eval<T> {
        let mut pause = Duration::from_micros(100);
        loop {
            match attempt() {
                Ok(v) => return Ok(v),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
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

    fn with<R>(cx: &Cx, h: Gc<Handle>, f: impl FnOnce(&mut Port) -> R) -> Eval<R> {
        cx.handle(h, CLOSED, f)
    }

    /// أسماء المنافذ الموصولة الآن.
    #[dad_function("_المنافذ")]
    fn ports(cx: &mut Cx) -> Eval<Vec<String>> {
        crate::os::needs_real(cx, WHAT)?;
        device::list().map_err(|e| failed(cx, "", &e))
    }

    /// يفتح منفذاً بسرعة معلومة.
    #[dad_function("_افتح")]
    fn open(
        cx: &mut Cx, #[ar("المنفذ")] name: String, #[ar("السرعة")] speed: i64
    ) -> Eval<Value> {
        crate::os::needs_real(cx, WHAT)?;
        let made = u32::try_from(speed)
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| ErrorKind::InvalidInput.into())
            .and_then(|speed| device::open(&name, speed));
        let file = made.map_err(|e| failed(cx, &name, &e))?;
        Ok(Handle::holding(
            "منفذ_تسلسلي",
            Port {
                file: Rc::new(Line(file)),
                rest: vec![],
            },
        ))
    }

    /// يرسل نصاً أو بايتات كلها.
    #[dad_function("_أرسل")]
    fn send(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("البيانات")] data: TextOrRaw,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<()> {
        let limit = wait(cx, seconds)?;
        let file = with(cx, h, |p| p.file.clone())?;
        cx.rt.flush();
        let start = Instant::now();
        let mut left = data.0.as_slice();
        while !left.is_empty() {
            let n = until(cx, start, limit, || match (&file.0).write(left)? {
                0 => Err(ErrorKind::BrokenPipe.into()),
                n => Ok(n),
            })?;
            left = &left[n..];
        }
        Ok(())
    }

    /// ينتظر حتى يصل شيء، ويضيفه إلى `rest`. المهلة لما نقرؤه كله، لا لكل قطعة.
    fn fill(cx: &mut Cx, h: Gc<Handle>, start: Instant, limit: Option<Duration>) -> Eval<()> {
        let file = with(cx, h, |p| p.file.clone())?;
        cx.rt.flush();
        let mut buf = [0; 4096];
        let n = until(cx, start, limit, || match (&file.0).read(&mut buf)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            n => Ok(n),
        })?;
        with(cx, h, |p| p.rest.extend_from_slice(&buf[..n]))
    }

    /// سطر بلا علامة نهايته. ما وصل من سطر لم يكتمل يبقى للمرة القادمة.
    #[dad_function("_استقبل_سطرا")]
    fn receive_line(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<String> {
        let limit = wait(cx, seconds)?;
        let start = Instant::now();
        loop {
            let ready = with(cx, h, |p| {
                let end = p.rest.iter().position(|b| *b == b'\n');
                let end =
                    end.or_else(|| (p.rest.len() >= LONGEST_LINE).then_some(LONGEST_LINE - 1));
                end.map(|i| p.rest.drain(..=i).collect::<Vec<u8>>())
            })?;
            if let Some(line) = ready {
                let line = line.strip_suffix(b"\n").unwrap_or(&line);
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                return Ok(String::from_utf8_lossy(line).into_owned());
            }
            fill(cx, h, start, limit)?;
        }
    }

    /// عدد معلوم من البايتات.
    #[dad_function("_استقبل_بايتات")]
    fn receive_bytes(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("العدد")] count: i64,
        #[ar("المهلة")] seconds: Option<f64>,
    ) -> Eval<Raw> {
        let limit = wait(cx, seconds)?;
        let Ok(count) = usize::try_from(count) else {
            return Err(cx
                .error(ErrorCode::BAD_ARGUMENT, "العدد من صفر فأكثر", "هنا")
                .into());
        };
        let start = Instant::now();
        while with(cx, h, |p| p.rest.len())? < count {
            fill(cx, h, start, limit)?;
        }
        with(cx, h, |p| Raw(p.rest.drain(..count).collect()))
    }

    /// يرمي ما وصل ولم يُقرأ.
    #[dad_function("_أفرغ")]
    fn drain(cx: &mut Cx, #[ar("المقبض")] h: Gc<Handle>) -> Eval<()> {
        let file = with(cx, h, |p| {
            p.rest.clear();
            p.file.clone()
        })?;
        device::forget(&file.0).map_err(|e| failed(cx, "", &e))
    }

    /// يغلق المنفذ. مرتان لا تضران.
    #[dad_function("_أغلق")]
    fn close(_cx: &mut Cx, #[ar("المقبض")] h: Gc<Handle>) -> Eval<()> {
        *h.data.borrow_mut() = None;
        Ok(())
    }
}

/// منفذ محجوز لنا وحدنا. ومن غير أن نفك الحجز يبقى على لينكس بعد الإغلاق ما دام
/// برنامج آخر يفتح المنفذ، فلا يُفتح من جديد.
struct Line(std::fs::File);

impl Drop for Line {
    fn drop(&mut self) {
        device::release(&self.0);
    }
}

/// ما يخص النظام: فتح الجهاز وضبطه ليمرر البايتات كما هي.
#[cfg(all(unix, not(web)))]
mod device {
    use rustix::fs::{fstat, open as open_path, FileType, Mode, OFlags};
    use rustix::termios::{
        ioctl_tiocexcl, ioctl_tiocnxcl, tcflush, tcgetattr, tcsetattr, ControlModes,
        OptionalActions, QueueSelector,
    };
    use std::fs::File;
    use std::io::{Error, ErrorKind, Result};

    /// أول أسماء الأجهزة الموصولة بسلك، على ماك ثم لينكس.
    const NAMES: &[&str] = &["cu.", "ttyUSB", "ttyACM"];
    /// منافذ في كل ماك، ولا جهاز خلفها.
    const NOT_DEVICES: &[&str] = &[
        "cu.Bluetooth-Incoming-Port",
        "cu.debug-console",
        "cu.wlan-debug",
    ];

    pub fn list() -> Result<Vec<String>> {
        let mut found = vec![];
        for entry in dad_host::fs::read_dir("/dev")? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if NAMES.iter().any(|n| name.starts_with(n)) && !NOT_DEVICES.contains(&name.as_str()) {
                found.push(format!("/dev/{name}"));
            }
        }
        found.sort();
        Ok(found)
    }

    pub fn open(name: &str, speed: u32) -> Result<File> {
        // بلا انتظار: ماك يعلق عند فتح منفذ لا يرد جهازه.
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = open_path(name, flags, Mode::empty())?;
        if FileType::from_raw_mode(fstat(&fd)?.st_mode) != FileType::CharacterDevice {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut how = tcgetattr(&fd).map_err(|_| Error::from(ErrorKind::InvalidInput))?;
        how.make_raw();
        // ٨ بتات، وبت توقف واحد، بلا تماثل ولا إشارات انتظار، كما تعمل اللوحات كلها.
        how.control_modes -= ControlModes::CSTOPB | ControlModes::PARENB | ControlModes::CRTSCTS;
        how.control_modes |= ControlModes::CS8 | ControlModes::CLOCAL | ControlModes::CREAD;
        how.set_speed(speed)?;
        tcsetattr(&fd, OptionalActions::Now, &how)?;
        tcflush(&fd, QueueSelector::IOFlush)?;
        // آخراً، فلا يبقى محجوزاً منفذ لم ننجح في فتحه.
        ioctl_tiocexcl(&fd)?;
        Ok(File::from(fd))
    }

    pub fn forget(file: &File) -> Result<()> {
        Ok(tcflush(file, QueueSelector::IFlush)?)
    }

    pub fn release(file: &File) {
        // جهاز انفصل لا حجز عليه، فلا خطأ يهم أحداً.
        let _ = ioctl_tiocnxcl(file);
    }
}

#[cfg(not(all(unix, not(web))))]
mod device {
    use std::fs::File;
    use std::io::{ErrorKind, Result};

    pub fn list() -> Result<Vec<String>> {
        Err(ErrorKind::Unsupported.into())
    }

    pub fn open(_: &str, _: u32) -> Result<File> {
        Err(ErrorKind::Unsupported.into())
    }

    pub fn forget(_: &File) -> Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    pub fn release(_: &File) {}
}

pub use module::MODULE;
