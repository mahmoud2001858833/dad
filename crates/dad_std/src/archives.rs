use dad_macros::dad_module;

#[dad_module("_ضغط")]
mod module {
    use crate::os::{self, bad_format};
    use dad_diagnostics::ErrorCode;
    use dad_host::fs::{self, File};
    use dad_runtime::bridge::{Cx, PathArg, Raw};
    use dad_runtime::{Eval, Raise, Value};
    use dad_span::to_eastern;
    use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use flate2::Compression;
    use std::io::{self, BufReader, BufWriter, Read, Write};
    use std::path::{Path, PathBuf};
    use zip::result::ZipError;
    use zip::write::SimpleFileOptions;
    use zip::{ZipArchive, ZipWriter};

    fn damaged(cx: &Cx, path: &Path, e: &ZipError) -> Box<Raise> {
        if let ZipError::Io(e) = e {
            if e.raw_os_error().is_some() {
                return os::failed(cx, "قراءة", path, e);
            }
        }
        let m = format!("«{}» ليس ملف zip سليماً", path.display());
        bad_format(cx, m, "تعذر فتحه")
            .note(format!("السبب: {e}"))
            .into()
    }

    /// ينسخ على قطع، ويفحص Ctrl+C بينها.
    fn copy(cx: &mut Cx, from: &mut dyn Read, to: &mut dyn Write) -> Eval<io::Result<()>> {
        let mut buf = vec![0; 128 << 10];
        loop {
            let at = cx.span();
            cx.rt.tick(at)?;
            match from.read(&mut buf) {
                Ok(0) => return Ok(to.flush()),
                Ok(n) => {
                    if let Err(e) = to.write_all(&buf[..n]) {
                        return Ok(Err(e));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Ok(Err(e)),
            }
        }
    }

    /// كل ما في المجلد، مرتباً، فلا يختلف الأرشيف من جهاز لآخر.
    fn walk(
        path: &Path,
        name: String,
        all: &mut Vec<(PathBuf, String)>,
    ) -> Result<(), (PathBuf, io::Error)> {
        if !fs::is_dir(path) {
            all.push((path.to_owned(), name));
            return Ok(());
        }
        let failed = |e| (path.to_owned(), e);
        let mut inside = vec![];
        for e in fs::read_dir(path).map_err(failed)? {
            inside.push(e.map_err(failed)?);
        }
        inside.sort_by_key(fs::DirEntry::file_name);
        all.push((path.to_owned(), format!("{name}/")));
        for e in inside {
            // رابط إلى مجلد أب يجعل المرور بلا نهاية.
            if !e.file_type().map_err(failed)?.is_symlink() {
                walk(
                    &e.path(),
                    format!("{name}/{}", e.file_name().to_string_lossy()),
                    all,
                )?;
            }
        }
        Ok(())
    }

    /// يجمع ملفات ومجلدات في ملف zip واحد. الأسماء العربية محفوظة على كل الأنظمة.
    /// المعاملات:
    ///   الوجهة: ملف zip الجديد، ويستبدل القديم
    ///   المصادر: قائمة مسارات. والمجلد يدخل بكل ما فيه
    /// ترجع: عدد الملفات
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_قيمة إن تكرر اسم
    /// مثال: ضغط.أنشئ_zip("نسخة.zip"، ["تقارير"، "ملاحظات.txt"])
    #[dad_function("أنشئ_zip")]
    fn create(
        cx: &mut Cx,
        #[ar("الوجهة")] to: PathArg,
        #[ar("المصادر")] from: Vec<PathArg>,
    ) -> Eval<i64> {
        let mut all = vec![];
        for p in &from {
            let full = fs::absolute(&p.0).unwrap_or_else(|_| p.0.clone());
            let name = full.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = name.unwrap_or_else(|| "محتوى".into());
            walk(&p.0, name, &mut all).map_err(|(p, e)| os::failed(cx, "قراءة", &p, &e))?;
        }
        // الملف الجديد قد يكون داخل مجلد نضغطه.
        let target = fs::absolute(&to.0).ok();
        all.retain(|(p, _)| fs::absolute(p).ok() != target);
        let mut seen = std::collections::HashSet::new();
        if let Some((_, twice)) = all.iter().find(|(_, n)| !seen.insert(n.clone())) {
            let m = format!("في المصادر ملفان باسم واحد: {twice}");
            return Err(cx.invalid(1, m, "غيّر اسم أحدهما").into());
        }
        // نفتح المصادر قبل أن نمحو الأرشيف القديم.
        for (p, _) in &all {
            if !fs::is_dir(p) {
                fs::open(p).map_err(|e| os::failed(cx, "قراءة", p, &e))?;
            }
        }
        let bad = |cx: &Cx, e: &io::Error| os::failed(cx, "كتابة", &to.0, e);
        let f = fs::create(&to.0).map_err(|e| bad(cx, &e))?;
        let mut z = ZipWriter::new(BufWriter::new(f));
        let mut count = 0;
        for (p, name) in &all {
            let large = fs::metadata(p).is_ok_and(|m| m.len() >= u32::MAX.into());
            let options = SimpleFileOptions::default().large_file(large);
            let made = match fs::is_dir(p) {
                true => z.add_directory(name.trim_end_matches('/'), options),
                false => z.start_file(name.as_str(), options),
            };
            made.map_err(|e| bad(cx, &io::Error::other(e)))?;
            if !fs::is_dir(p) {
                let mut f = fs::open(p).map_err(|e| os::failed(cx, "قراءة", p, &e))?;
                copy(cx, &mut f, &mut z)?.map_err(|e| bad(cx, &e))?;
                count += 1;
            }
        }
        let mut f = z.finish().map_err(|e| bad(cx, &io::Error::other(e)))?;
        f.flush().map_err(|e| bad(cx, &e))?;
        Ok(count)
    }

    fn open(cx: &Cx, path: &Path) -> Eval<ZipArchive<BufReader<File>>> {
        let f = fs::open(path).map_err(|e| os::failed(cx, "قراءة", path, &e))?;
        ZipArchive::new(BufReader::new(f)).map_err(|e| damaged(cx, path, &e))
    }

    /// أسماء ما في ملف zip وأحجامه، دون فكه.
    /// ترجع: قائمة صفوف (الاسم، الحجم بالبايت). والمجلد ينتهي اسمه بـ /
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_قيمة إن لم يكن ملف zip
    /// مثال: ضغط.قائمة_zip("نسخة.zip")
    #[dad_function("قائمة_zip")]
    fn list(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<Vec<Value>> {
        let mut z = open(cx, &path.0)?;
        let mut all = vec![];
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(|e| damaged(cx, &path.0, &e))?;
            let name = f.name().map_err(|e| damaged(cx, &path.0, &e))?;
            all.push(Value::tuple(vec![
                Value::text(name),
                Value::Int(f.size() as i64),
            ]));
        }
        Ok(all)
    }

    /// يقرأ ملفاً نصياً واحداً من داخل zip.
    /// المعاملات:
    ///   المسار: ملف zip
    ///   الاسم: كما في قائمة_zip
    /// ترجع: نص
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_قيمة إن لم يكن نصاً بترميز UTF-8
    /// مثال: ضغط.اقرأ_من_zip("نسخة.zip"، "ملاحظات.txt")
    #[dad_function("اقرأ_من_zip")]
    fn read(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("الاسم")] name: String,
    ) -> Eval<String> {
        let mut z = open(cx, &path.0)?;
        let mut f = match z.by_name(&name) {
            Ok(f) => f,
            Err(ZipError::FileNotFound) => {
                let d = cx
                    .error(
                        ErrorCode::FILE_ACTION,
                        format!("لا يوجد في الأرشيف ملف باسم «{name}»"),
                        "هنا",
                    )
                    .help("لترى الأسماء: ضغط.قائمة_zip(المسار)");
                return Err(Box::<Raise>::from(d).class("خطأ_ملف_غير_موجود"));
            }
            Err(e) => return Err(damaged(cx, &path.0, &e)),
        };
        let mut bytes = vec![];
        copy(cx, &mut f, &mut bytes)?.map_err(|e| damaged(cx, &path.0, &ZipError::Io(e)))?;
        String::from_utf8(bytes).map_err(|_| {
            bad_format(cx, format!("«{name}» ليس نصاً بترميز UTF-8"), "تعذرت قراءته").into()
        })
    }

    /// يفك ملف zip في مجلد، وينشئ المجلد إن لم يوجد. الملفات الموجودة تُستبدل.
    /// المعاملات:
    ///   المسار: ملف zip
    ///   المجلد: أين نفك
    /// ترجع: عدد الملفات
    /// الأخطاء: خطأ_قيمة إن كان تالفاً، أو كان فيه اسم يخرج من المجلد
    /// مثال: ضغط.فك_zip("نسخة.zip"، "النسخة")
    #[dad_function("فك_zip")]
    fn extract(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("المجلد")] into: PathArg,
    ) -> Eval<i64> {
        let mut z = open(cx, &path.0)?;
        // نفحص كل الأسماء قبل أن نكتب شيئاً.
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(|e| damaged(cx, &path.0, &e))?;
            if f.enclosed_name().is_none() || f.is_symlink() {
                let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
                let m = format!("في الأرشيف اسم يكتب خارج المجلد: {name}");
                return Err(bad_format(cx, m, "لم يُفك منه شيء")
                    .help("هذا الأرشيف غير آمن. لا تفكه")
                    .into());
            }
        }
        fs::create_dir_all(&into.0).map_err(|e| os::failed(cx, "كتابة", &into.0, &e))?;
        let mut count = 0;
        for i in 0..z.len() {
            let mut f = z.by_index(i).map_err(|e| damaged(cx, &path.0, &e))?;
            let Some(name) = f.enclosed_name() else {
                continue;
            };
            let to = into.0.join(name);
            let bad = |cx: &Cx, e: &io::Error| os::failed(cx, "كتابة", &to, e);
            if f.is_dir() {
                fs::create_dir_all(&to).map_err(|e| bad(cx, &e))?;
                continue;
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| bad(cx, &e))?;
            }
            let mut out = BufWriter::new(fs::create(&to).map_err(|e| bad(cx, &e))?);
            copy(cx, &mut f, &mut out)?.map_err(|e| match e.raw_os_error() {
                Some(_) => bad(cx, &e),
                None => damaged(cx, &path.0, &ZipError::Io(e)),
            })?;
            count += 1;
        }
        Ok(count)
    }

    /// يضغط ملفاً واحداً بصيغة gzip.
    /// المعاملات:
    ///   المصدر: الملف الأصلي، ويبقى كما هو
    ///   الوجهة: الملف المضغوط
    /// الأخطاء: كأخطاء ملفات.انسخ
    /// مثال: ضغط.اضغط_gzip("سجل.txt"، "سجل.txt.gz")
    #[dad_function("اضغط_gzip")]
    fn gzip(
        cx: &mut Cx, #[ar("المصدر")] from: PathArg, #[ar("الوجهة")] to: PathArg
    ) -> Eval<()> {
        let mut f = fs::open(&from.0).map_err(|e| os::failed(cx, "قراءة", &from.0, &e))?;
        same(cx, &from.0, &to.0)?;
        let bad = |cx: &Cx, e: &io::Error| os::failed(cx, "كتابة", &to.0, e);
        let out = fs::create(&to.0).map_err(|e| bad(cx, &e))?;
        let mut z = GzEncoder::new(BufWriter::new(out), Compression::default());
        copy(cx, &mut f, &mut z)?.map_err(|e| bad(cx, &e))?;
        z.finish()
            .and_then(|mut f| f.flush())
            .map_err(|e| bad(cx, &e))
    }

    fn same(cx: &Cx, from: &Path, to: &Path) -> Eval<()> {
        match (fs::canonicalize(from), fs::canonicalize(to)) {
            (Ok(a), Ok(b)) if a == b => Err(cx
                .invalid(1, "المصدر والوجهة ملف واحد", "اختر اسماً آخر")
                .into()),
            _ => Ok(()),
        }
    }

    /// يفك ملف gzip.
    /// المعاملات:
    ///   المصدر: الملف المضغوط
    ///   الوجهة: الملف الأصلي
    /// الأخطاء: خطأ_قيمة إن لم يكن gzip سليماً
    /// مثال: ضغط.فك_gzip("سجل.txt.gz"، "سجل.txt")
    #[dad_function("فك_gzip")]
    fn gunzip(
        cx: &mut Cx, #[ar("المصدر")] from: PathArg, #[ar("الوجهة")] to: PathArg
    ) -> Eval<()> {
        let f = fs::open(&from.0).map_err(|e| os::failed(cx, "قراءة", &from.0, &e))?;
        same(cx, &from.0, &to.0)?;
        let mut z = MultiGzDecoder::new(BufReader::new(f));
        if z.header().is_none() {
            let m = format!("«{}» ليس ملف gzip", from.0.display());
            return Err(bad_format(cx, m, "تعذر فكه").into());
        }
        let bad = |cx: &Cx, e: &io::Error| os::failed(cx, "كتابة", &to.0, e);
        let mut out = BufWriter::new(fs::create(&to.0).map_err(|e| bad(cx, &e))?);
        copy(cx, &mut z, &mut out)?.map_err(|e| match e.raw_os_error() {
            Some(_) => bad(cx, &e),
            None => bad_format(cx, format!("«{}» تالف", from.0.display()), "تعذر فكه").into(),
        })
    }

    fn unknown(cx: &Cx, format: &str) -> Box<Raise> {
        let m = format!("صيغة الضغط «{format}» غير معروفة");
        cx.invalid(2, m, "zlib أو gzip أو deflate").into()
    }

    /// يضغط بايتات في الذاكرة.
    /// المعاملات:
    ///   البيانات: ما نضغطه
    ///   الصيغة: "zlib" (داخل صور PNG وملفات PDF)، أو "gzip"، أو "deflate" بلا ترويسة
    /// ترجع: بايتات
    /// الأخطاء: خطأ_قيمة إن كانت الصيغة غير معروفة
    /// مثال: طول(ضغط.اضغط_بايتات(بايتات("مرحبا " * ١٠٠٠))) < ١٠٠ ← صح
    #[dad_function("اضغط_بايتات")]
    fn pack(
        cx: &mut Cx,
        #[ar("البيانات")] data: Raw,
        #[ar("الصيغة")]
        #[default("zlib")]
        format: String,
    ) -> Eval<Raw> {
        let (level, mut from) = (Compression::default(), &data.0[..]);
        // الكتابة في الذاكرة لا تفشل.
        let done = match format.as_str() {
            "zlib" => {
                let mut z = ZlibEncoder::new(vec![], level);
                copy(cx, &mut from, &mut z)?.and_then(|()| z.finish())
            }
            "gzip" => {
                let mut z = GzEncoder::new(vec![], level);
                copy(cx, &mut from, &mut z)?.and_then(|()| z.finish())
            }
            "deflate" => {
                let mut z = DeflateEncoder::new(vec![], level);
                copy(cx, &mut from, &mut z)?.and_then(|()| z.finish())
            }
            _ => return Err(unknown(cx, &format)),
        };
        let done = done.map_err(|e| bad_format(cx, e.to_string(), "تعذر الضغط"))?;
        Ok(Raw(done))
    }

    /// يفك بايتات مضغوطة في الذاكرة.
    /// المعاملات:
    ///   البيانات: ما ضغطته اضغط_بايتات، أو ما جاء من ملف أو من الشبكة
    ///   الصيغة: "zlib" أو "gzip" أو "deflate"
    ///   الحد: أكبر حجم بعد الفك، بالبايت. فالقليل المضغوط قد يكون هائلاً
    /// ترجع: بايتات
    /// الأخطاء: خطأ_قيمة إن كانت تالفة أو ناقصة، أو تجاوزت الحد
    /// مثال: ضغط.فك_بايتات(ضغط.اضغط_بايتات(بايتات("ضاد"))).نص() ← "ضاد"
    #[dad_function("فك_بايتات")]
    fn unpack(
        cx: &mut Cx,
        #[ar("البيانات")] data: Raw,
        #[ar("الصيغة")]
        #[default("zlib")]
        format: String,
        #[ar("الحد")]
        #[default(268_435_456)]
        most: i64,
    ) -> Eval<Raw> {
        let Ok(most) = u64::try_from(most) else {
            return Err(cx.invalid(3, "الحد لا يكون سالباً", "عدد البايتات").into());
        };
        let from = &data.0[..];
        let from: Box<dyn Read> = match format.as_str() {
            "zlib" => Box::new(ZlibDecoder::new(from)),
            "gzip" => Box::new(MultiGzDecoder::new(from)),
            "deflate" => Box::new(DeflateDecoder::new(from)),
            _ => return Err(unknown(cx, &format)),
        };
        let mut out = vec![];
        copy(cx, &mut from.take(most.saturating_add(1)), &mut out)?.map_err(|_| {
            let m = format!("البيانات ليست {format} سليمة");
            bad_format(cx, m, "تعذر فكها").help("إن كانت الصيغة غيرها فمررها: الصيغة = \"gzip\"")
        })?;
        if out.len() as u64 > most {
            let m = format!(
                "حجمها بعد الفك أكبر من {} بايت",
                to_eastern(&most.to_string())
            );
            return Err(bad_format(cx, m, "توقف الفك عند الحد")
                .help("إن كنت تثق بمصدرها فزد الحد: الحد = ...")
                .into());
        }
        Ok(Raw(out))
    }
}

pub use module::MODULE;
