use dad_macros::dad_module;

#[dad_module("_ملفات")]
mod module {
    use crate::os;
    use dad_diagnostics::ErrorCode;
    use dad_host::fs::{self, File};
    use dad_runtime::bridge::{Cx, PathArg, Raw};
    use dad_runtime::encoding::{Encoding, NAMES};
    use dad_runtime::{Eval, Gc, Handle, Value};
    use std::io::{BufRead, BufReader, BufWriter, Read, Write};
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    struct Open {
        path: PathBuf,
        encoding: Encoding,
        what: What,
    }

    enum What {
        /// UTF-8 نقرؤه سطراً سطراً من القرص.
        Lines(BufReader<File>, u64),
        /// غيره نقرؤه كله أولاً.
        Text(String, usize),
        Write(BufWriter<File>, bool),
    }

    fn encoding(cx: &Cx, name: &str) -> Eval<Encoding> {
        Encoding::named(name).ok_or_else(|| {
            cx.error(
                ErrorCode::BAD_ARGUMENT,
                format!("الترميز «{name}» غير معروف"),
                "هنا",
            )
            .help(format!("المتاح: {NAMES}"))
            .into()
        })
    }

    fn undecodable(cx: &Cx, path: &Path, e: Encoding, at: u64) -> Box<dad_runtime::Raise> {
        let d = cx
            .error(
                ErrorCode::FILE_ENCODING,
                format!("محتوى «{}» ليس نصاً بالترميز المطلوب", path.display()),
                "تعذر فهم الملف",
            )
            .note(format!(
                "أول بايت لا يصلح رقمه {}",
                dad_span::eastern(at as usize)
            ));
        match e {
            Encoding::Utf8 => {
                d.help("الملفات العربية القديمة على ويندوز تُقرأ هكذا: الترميز = \"windows-1256\"")
            }
            _ => d.help("جرّب الترميز الافتراضي utf-8"),
        }
        .into()
    }

    fn unencodable(cx: &Cx, c: char) -> Box<dad_runtime::Raise> {
        cx.error(
            ErrorCode::FILE_ENCODING,
            format!("المحرف «{c}» لا يوجد في هذا الترميز"),
            "تعذرت الكتابة",
        )
        .help("استخدم الترميز الافتراضي utf-8، ففيه كل المحارف")
        .into()
    }

    fn read_all(cx: &Cx, path: &Path, e: Encoding) -> Eval<String> {
        let bytes = fs::read(path).map_err(|x| os::failed(cx, "قراءة", path, &x))?;
        e.decode(&bytes)
            .map_err(|at| undecodable(cx, path, e, at as u64))
    }

    const CLOSED: &str = "الملف مغلق";

    /// يقرأ الملف كله نصاً.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   الترميز: utf-8 أو utf-16 أو windows-1256
    /// ترجع: نص
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_صلاحيات، وخطأ إن لم يكن محتواه بهذا الترميز
    /// مثال: ملفات.اقرأ_نص("بيانات.txt")
    #[dad_function("اقرأ_نص")]
    fn read_text(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("الترميز")]
        #[default("utf-8")]
        name: String,
    ) -> Eval<String> {
        let e = encoding(cx, &name)?;
        read_all(cx, &path.0, e)
    }

    /// يقرأ أسطر الملف، بلا علامات نهاية السطر.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   الترميز: utf-8 أو utf-16 أو windows-1256
    /// ترجع: قائمة نصوص
    /// الأخطاء: كأخطاء اقرأ_نص
    /// مثال: ملفات.اقرأ_أسطر("بيانات.txt")
    #[dad_function("اقرأ_أسطر")]
    fn read_lines(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("الترميز")]
        #[default("utf-8")]
        name: String,
    ) -> Eval<Vec<Value>> {
        let e = encoding(cx, &name)?;
        Ok(read_all(cx, &path.0, e)?.lines().map(Value::text).collect())
    }

    fn write(cx: &Cx, path: &Path, text: &str, name: &str, append: bool) -> Eval<()> {
        let e = encoding(cx, name)?;
        let failed = |x: &std::io::Error| os::failed(cx, "كتابة", path, x);
        let fresh = !append || fs::metadata(path).map_or(true, |m| m.len() == 0);
        // نرمّز قبل أن نفتح، فلا يضيع المحتوى القديم إن تعذر الترميز.
        let bytes = e.encode(text, fresh).map_err(|c| unencodable(cx, c))?;
        let f = if append {
            fs::append(path)
        } else {
            fs::create(path)
        };
        let mut f = f.map_err(|x| failed(&x))?;
        f.write_all(&bytes).map_err(|x| failed(&x))
    }

    /// يكتب النص في الملف. إن كان الملف موجوداً يُستبدل محتواه.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   النص: ما نكتبه
    ///   الترميز: utf-8 أو utf-16 أو windows-1256
    /// الأخطاء: خطأ_ملف_غير_موجود إن لم يوجد المجلد، وخطأ_صلاحيات
    /// مثال: ملفات.اكتب_نص("ناتج.txt"، "مرحبا")
    #[dad_function("اكتب_نص")]
    fn write_text(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("النص")] text: String,
        #[ar("الترميز")]
        #[default("utf-8")]
        name: String,
    ) -> Eval<()> {
        write(cx, &path.0, &text, &name, false)
    }

    /// يضيف النص إلى آخر الملف، وينشئه إن لم يوجد.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   النص: ما نضيفه
    ///   الترميز: utf-8 أو utf-16 أو windows-1256
    /// الأخطاء: كأخطاء اكتب_نص
    /// مثال: ملفات.أضف_نص("سجل.txt"، "سطر جديد\n")
    #[dad_function("أضف_نص")]
    fn append_text(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("النص")] text: String,
        #[ar("الترميز")]
        #[default("utf-8")]
        name: String,
    ) -> Eval<()> {
        write(cx, &path.0, &text, &name, true)
    }

    /// يكتب كل نص في سطر.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   الأسطر: قائمة نصوص
    ///   الترميز: utf-8 أو utf-16 أو windows-1256
    /// الأخطاء: كأخطاء اكتب_نص
    /// مثال: ملفات.اكتب_أسطر("أسماء.txt"، ["سلمى"، "عمر"])
    #[dad_function("اكتب_أسطر")]
    fn write_lines(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("الأسطر")] lines: Vec<String>,
        #[ar("الترميز")]
        #[default("utf-8")]
        name: String,
    ) -> Eval<()> {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        write(cx, &path.0, &text, &name, false)
    }

    /// يقرأ الملف كله كما هو، بلا ترميز. للصور والملفات المضغوطة وكل ما ليس نصاً.
    /// ترجع: بايتات
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_صلاحيات
    /// مثال: ملفات.اقرأ_بايتات("صورة.png")
    #[dad_function("اقرأ_بايتات")]
    fn read_bytes(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<Raw> {
        let read = fs::read(&path.0);
        read.map(Raw)
            .map_err(|x| os::failed(cx, "قراءة", &path.0, &x))
    }

    fn write_raw(cx: &Cx, path: &Path, bytes: &[u8], append: bool) -> Eval<()> {
        let f = if append {
            fs::append(path)
        } else {
            fs::create(path)
        };
        f.and_then(|mut f| f.write_all(bytes))
            .map_err(|x| os::failed(cx, "كتابة", path, &x))
    }

    /// يكتب البايتات في الملف كما هي. إن كان الملف موجوداً يُستبدل محتواه.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   البايتات: ما نكتبه
    /// الأخطاء: كأخطاء اكتب_نص
    /// مثال: ملفات.اكتب_بايتات("ناتج.bin"، بايتات([١، ٢، ٣]))
    #[dad_function("اكتب_بايتات")]
    fn write_bytes(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("البايتات")] bytes: Raw,
    ) -> Eval<()> {
        write_raw(cx, &path.0, &bytes.0, false)
    }

    /// يضيف البايتات إلى آخر الملف، وينشئه إن لم يوجد.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   البايتات: ما نضيفه
    /// الأخطاء: كأخطاء اكتب_نص
    /// مثال: ملفات.أضف_بايتات("ناتج.bin"، بايتات([٤]))
    #[dad_function("أضف_بايتات")]
    fn append_bytes(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("البايتات")] bytes: Raw,
    ) -> Eval<()> {
        write_raw(cx, &path.0, &bytes.0, true)
    }

    /// هل يوجد ملف أو مجلد في هذا المسار؟
    /// ترجع: صح أو خطأ
    /// مثال: ملفات.موجود("لا يوجد ملف بهذا الاسم") ← خطأ
    #[dad_function("موجود")]
    fn exists(_cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<bool> {
        Ok(fs::present(&path.0))
    }

    /// هل في هذا المسار ملف؟
    /// ترجع: صح أو خطأ
    /// مثال: ملفات.هل_ملف(".") ← خطأ
    #[dad_function("هل_ملف")]
    fn is_file(_cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<bool> {
        Ok(fs::is_file(&path.0))
    }

    /// هل في هذا المسار مجلد؟
    /// ترجع: صح أو خطأ
    /// مثال: ملفات.هل_مجلد(".") ← صح
    #[dad_function("هل_مجلد")]
    fn is_dir(_cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<bool> {
        Ok(fs::is_dir(&path.0))
    }

    /// يحذف ملفاً، أو مجلداً فارغاً. الحذف نهائي، لا يمر بسلة المهملات.
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_نظام إن كان مجلداً فيه ملفات
    /// مثال: ملفات.احذف("قديم.txt")
    #[dad_function("احذف")]
    fn remove(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<()> {
        let info = fs::symlink_metadata(&path.0);
        let done = match info {
            Ok(m) if m.is_dir() => fs::remove_dir(&path.0),
            Ok(_) => fs::remove_file(&path.0),
            Err(e) => Err(e),
        };
        done.map_err(|e| os::failed(cx, "حذف", &path.0, &e))
    }

    /// يحذف مجلداً. الذي فيه ملفات لا يُحذف إلا إن طلبت ذلك صراحة، والحذف نهائي.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   بمحتوياته: صح لحذف كل ما فيه
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_نظام إن كان فيه ملفات ولم تطلب حذفها
    /// مثال: ملفات.احذف_مجلد("مؤقت"، بمحتوياته = صح)
    #[dad_function("احذف_مجلد")]
    fn remove_dir(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("بمحتوياته")]
        #[default(false)]
        all: bool,
    ) -> Eval<()> {
        let done = match all {
            true => fs::remove_dir_all(&path.0),
            false => fs::remove_dir(&path.0),
        };
        done.map_err(|e| os::failed(cx, "حذف", &path.0, &e))
    }

    fn free(cx: &Cx, to: &Path, replace: bool) -> Eval<()> {
        if replace || !fs::present(to) {
            return Ok(());
        }
        let d = cx
            .error(
                ErrorCode::FILE_ACTION,
                format!("«{}» موجود من قبل، فلم يتغير شيء", to.display()),
                "الوجهة مشغولة",
            )
            .help("لاستبداله أضف: استبدل = صح");
        Err(Box::<dad_runtime::Raise>::from(d).class("خطأ_نظام"))
    }

    /// ينسخ ملفاً.
    /// المعاملات:
    ///   المصدر: الملف الأصلي
    ///   الوجهة: مسار النسخة
    ///   استبدل: صح إن كان يجوز محو ملف موجود في الوجهة
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_نظام إن كانت الوجهة موجودة
    /// مثال: ملفات.انسخ("أ.txt"، "ب.txt")
    #[dad_function("انسخ")]
    fn copy(
        cx: &mut Cx,
        #[ar("المصدر")] from: PathArg,
        #[ar("الوجهة")] to: PathArg,
        #[ar("استبدل")]
        #[default(false)]
        replace: bool,
    ) -> Eval<()> {
        fs::metadata(&from.0).map_err(|e| os::failed(cx, "نسخ", &from.0, &e))?;
        free(cx, &to.0, replace)?;
        // نسخ الملف فوق نفسه يفرّغه.
        if let (Ok(a), Ok(b)) = (fs::canonicalize(&from.0), fs::canonicalize(&to.0)) {
            if a == b {
                return Ok(());
            }
        }
        match fs::copy(&from.0, &to.0) {
            Ok(_) => Ok(()),
            Err(e) if fs::is_file(&from.0) && !fs::present(&to.0) => {
                Err(os::failed(cx, "كتابة", &to.0, &e))
            }
            Err(e) => Err(os::failed(cx, "نسخ", &from.0, &e)),
        }
    }

    /// ينقل ملفاً أو مجلداً، أو يغيّر اسمه.
    /// المعاملات:
    ///   المصدر: المسار الحالي
    ///   الوجهة: المسار الجديد
    ///   استبدل: صح إن كان يجوز محو ملف موجود في الوجهة
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_نظام إن كانت الوجهة موجودة
    /// مثال: ملفات.انقل("قديم.txt"، "جديد.txt")
    #[dad_function("انقل")]
    fn rename(
        cx: &mut Cx,
        #[ar("المصدر")] from: PathArg,
        #[ar("الوجهة")] to: PathArg,
        #[ar("استبدل")]
        #[default(false)]
        replace: bool,
    ) -> Eval<()> {
        fs::symlink_metadata(&from.0).map_err(|e| os::failed(cx, "نقل", &from.0, &e))?;
        free(cx, &to.0, replace)?;
        match fs::rename(&from.0, &to.0) {
            // قرص آخر: ننسخ ثم نحذف.
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices && fs::is_file(&from.0) => {
                fs::copy(&from.0, &to.0).map_err(|e| os::failed(cx, "كتابة", &to.0, &e))?;
                fs::remove_file(&from.0).map_err(|e| os::failed(cx, "حذف", &from.0, &e))
            }
            done => done.map_err(|e| os::failed(cx, "نقل", &to.0, &e)),
        }
    }

    /// أسماء ما في المجلد، مرتبة.
    /// ترجع: قائمة نصوص
    /// الأخطاء: خطأ_ملف_غير_موجود، وخطأ_نظام إن لم يكن مجلداً
    /// مثال: ملفات.قائمة_المجلد(".")
    #[dad_function("قائمة_المجلد")]
    fn list(
        cx: &mut Cx,
        #[ar("المسار")]
        #[default(PathArg(".".into()))]
        path: PathArg,
    ) -> Eval<Vec<String>> {
        let failed = |e: std::io::Error| os::failed(cx, "قراءة", &path.0, &e);
        let mut all = vec![];
        for e in fs::read_dir(&path.0).map_err(failed)? {
            all.push(
                e.map_err(failed)?
                    .file_name()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        all.sort();
        Ok(all)
    }

    /// ينشئ مجلداً، ومعه المجلدات التي فوقه إن لم توجد. المجلد الموجود يبقى كما هو.
    /// الأخطاء: خطأ_نظام إن كان في المسار ملف، وخطأ_صلاحيات
    /// مثال: ملفات.أنشئ_مجلد("تقارير/٢٠٢٦")
    #[dad_function("أنشئ_مجلد")]
    fn create_dir(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<()> {
        fs::create_dir_all(&path.0).map_err(|e| os::failed(cx, "إنشاء", &path.0, &e))
    }

    /// حجم الملف ونوعه ووقت آخر تعديل.
    /// ترجع: قاموس فيه الحجم بالبايت، وهل_مجلد، ووقت_التعديل بالثواني مثل وقت.الآن()، وللقراءة_فقط
    /// الأخطاء: خطأ_ملف_غير_موجود
    /// مثال: ملفات.معلومات("بيانات.txt")
    #[dad_function("معلومات")]
    fn info(cx: &mut Cx, #[ar("المسار")] path: PathArg) -> Eval<Value> {
        let m = fs::metadata(&path.0).map_err(|e| os::failed(cx, "قراءة", &path.0, &e))?;
        let changed = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        cx.dict(vec![
            ("الحجم", Value::Int(m.len() as i64)),
            ("هل_مجلد", Value::Bool(m.is_dir())),
            (
                "وقت_التعديل",
                changed.map_or(Value::Null, |d| Value::Float(d.as_secs_f64())),
            ),
            ("للقراءة_فقط", Value::Bool(m.permissions().readonly())),
        ])
    }

    // ───── الملف المفتوح ─────

    /// يفتح ملفاً، ويرجع مقبضه.
    #[dad_function("_افتح")]
    fn open(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("الوضع")] mode: String,
        #[ar("الترميز")] name: String,
    ) -> Eval<Value> {
        let (path, e) = (path.0, encoding(cx, &name)?);
        let failed = |verb: &str, x: &std::io::Error| os::failed(cx, verb, &path, x);
        let what = match dad_lexer::normalize_ident(&mode).as_str() {
            "قراءة" if e == Encoding::Utf8 => {
                let f = fs::open(&path).map_err(|x| failed("قراءة", &x))?;
                if fs::is_dir(&path) {
                    return Err(failed("قراءة", &std::io::ErrorKind::IsADirectory.into()));
                }
                let mut r = BufReader::new(f);
                let start = r.fill_buf().map_err(|x| failed("قراءة", &x))?;
                if start.starts_with(b"\xEF\xBB\xBF") {
                    r.consume(3);
                }
                What::Lines(r, 0)
            }
            "قراءة" => What::Text(read_all(cx, &path, e)?, 0),
            "كتابة" => {
                let f = fs::create(&path).map_err(|x| failed("كتابة", &x))?;
                What::Write(BufWriter::new(f), true)
            }
            "اضافة" => {
                let f = fs::append(&path).map_err(|x| failed("كتابة", &x))?;
                let fresh = f.metadata().map_or(true, |m| m.len() == 0);
                What::Write(BufWriter::new(f), fresh)
            }
            _ => {
                return Err(cx
                    .error(
                        ErrorCode::BAD_ARGUMENT,
                        format!("وضع الفتح «{mode}» غير معروف"),
                        "هنا",
                    )
                    .help("المتاح: \"قراءة\" أو \"كتابة\" أو \"إضافة\"")
                    .into())
            }
        };
        Ok(Handle::holding(
            "ملف مفتوح",
            Open {
                path,
                encoding: e,
                what,
            },
        ))
    }

    /// ما يحدث داخل المقبض، ونحوّله إلى خطأ بعد الخروج منه.
    enum Failed {
        Io(std::io::Error),
        Bytes(u64),
        Char(char),
        Mode(&'static str),
    }

    fn using<R>(
        cx: &Cx,
        h: Gc<Handle>,
        verb: &str,
        f: impl FnOnce(&mut Open) -> Result<R, Failed>,
    ) -> Eval<R> {
        let made = cx.handle(h, CLOSED, |o: &mut Open| (f(o), o.path.clone(), o.encoding))?;
        let (result, path, e) = made;
        result.map_err(|why| match why {
            Failed::Io(x) => os::failed(cx, verb, &path, &x),
            Failed::Bytes(at) => undecodable(cx, &path, e, at),
            Failed::Char(c) => unencodable(cx, c),
            Failed::Mode(help) => cx
                .error(
                    ErrorCode::BAD_ARGUMENT,
                    format!("الملف «{}» غير مفتوح لل{verb}", path.display()),
                    "هنا",
                )
                .help(help)
                .into(),
        })
    }

    const TO_READ: Failed = Failed::Mode("للقراءة افتحه هكذا: ملفات.افتح(المسار)");

    /// ما بقي من الملف.
    #[dad_function("_اقرأ")]
    fn read(cx: &mut Cx, #[ar("الملف")] h: Gc<Handle>) -> Eval<String> {
        using(cx, h, "قراءة", |o| match &mut o.what {
            What::Lines(r, at) => {
                let mut bytes = vec![];
                r.read_to_end(&mut bytes).map_err(Failed::Io)?;
                let start = *at;
                *at += bytes.len() as u64;
                String::from_utf8(bytes)
                    .map_err(|e| Failed::Bytes(start + e.utf8_error().valid_up_to() as u64))
            }
            What::Text(s, at) => Ok(s[std::mem::replace(at, s.len())..].to_owned()),
            What::Write(..) => Err(TO_READ),
        })
    }

    /// السطر التالي بلا نهايته، أو عدم عند نهاية الملف.
    #[dad_function("_اقرأ_سطر")]
    fn read_line(cx: &mut Cx, #[ar("الملف")] h: Gc<Handle>) -> Eval<Option<String>> {
        using(cx, h, "قراءة", |o| {
            let mut line = match &mut o.what {
                What::Lines(r, at) => {
                    let mut bytes = vec![];
                    r.read_until(b'\n', &mut bytes).map_err(Failed::Io)?;
                    let start = *at;
                    *at += bytes.len() as u64;
                    String::from_utf8(bytes)
                        .map_err(|e| Failed::Bytes(start + e.utf8_error().valid_up_to() as u64))?
                }
                What::Text(s, at) => {
                    let rest = &s[*at..];
                    let line = rest.split_inclusive('\n').next().unwrap_or("").to_owned();
                    *at += line.len();
                    line
                }
                What::Write(..) => return Err(TO_READ),
            };
            if line.is_empty() {
                return Ok(None);
            }
            if line.ends_with('\n') {
                line.pop();
                if line.ends_with('\r') {
                    line.pop();
                }
            }
            Ok(Some(line))
        })
    }

    /// يكتب في ملف مفتوح.
    #[dad_function("_اكتب")]
    fn write_open(
        cx: &mut Cx,
        #[ar("الملف")] h: Gc<Handle>,
        #[ar("النص")] text: String,
    ) -> Eval<()> {
        using(cx, h, "كتابة", |o| {
            let What::Write(w, fresh) = &mut o.what else {
                return Err(Failed::Mode(
                    "للكتابة افتحه هكذا: ملفات.افتح(المسار، \"كتابة\")",
                ));
            };
            let bytes = o.encoding.encode(&text, *fresh).map_err(Failed::Char)?;
            *fresh = *fresh && text.is_empty();
            w.write_all(&bytes).map_err(Failed::Io)
        })
    }

    /// يوصل ما كُتب إلى القرص.
    #[dad_function("_ادفع")]
    fn flush(cx: &mut Cx, #[ar("الملف")] h: Gc<Handle>) -> Eval<()> {
        using(cx, h, "كتابة", |o| match &mut o.what {
            What::Write(w, _) => w.flush().map_err(Failed::Io),
            _ => Ok(()),
        })
    }

    /// يغلق الملف. الإغلاق مرتين لا يضر.
    #[dad_function("_أغلق")]
    fn close(cx: &mut Cx, #[ar("الملف")] h: Gc<Handle>) -> Eval<()> {
        let open = h.data.take().and_then(|b| b.downcast::<Open>().ok());
        let Some(mut o) = open else { return Ok(()) };
        if let What::Write(w, _) = &mut o.what {
            // امتلاء القرص يظهر هنا، لا عند الكتابة.
            w.flush()
                .map_err(|e| os::failed(cx, "كتابة", &o.path, &e))?;
        }
        Ok(())
    }

    /// هل أُغلق الملف؟
    #[dad_function("_مغلق")]
    fn closed(_cx: &mut Cx, #[ar("الملف")] h: Gc<Handle>) -> Eval<bool> {
        Ok(h.data.borrow().is_none())
    }
}

pub use module::MODULE;
