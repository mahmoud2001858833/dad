use dad_macros::dad_module;

#[dad_module("_تجزئة")]
mod module {
    use crate::os::{self, bad_format};
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use base64::Engine;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::{Cx, PathArg, Raw, TextOrRaw};
    use dad_runtime::Eval;
    use sha2::digest::{Digest, DynDigest};
    use std::io::Read;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn of<D: Digest>(content: &[u8]) -> String {
        hex(&D::digest(content))
    }

    /// بصمة SHA-256 لنص بترميز UTF-8 أو لبايتات، بالست عشري. تغيير حرف واحد يغيرها كلها.
    /// ترجع: نص من ٦٤ خانة
    /// مثال: تجزئة.sha256("ضاد")[:٨] ← "a0bd0a4c"
    #[dad_function("sha256")]
    fn sha256(_cx: &mut Cx, #[ar("النص")] text: TextOrRaw) -> Eval<String> {
        Ok(of::<sha2::Sha256>(&text.0))
    }

    /// بصمة SHA-1. قديمة ويمكن تزويرها، فلا تستخدمها للحماية.
    /// ترجع: نص من ٤٠ خانة
    /// مثال: تجزئة.sha1("abc") ← "a9993e364706816aba3e25717850c26c9cd0d89d"
    #[dad_function("sha1")]
    fn sha1(_cx: &mut Cx, #[ar("النص")] text: TextOrRaw) -> Eval<String> {
        Ok(of::<sha1::Sha1>(&text.0))
    }

    /// بصمة MD5. قديمة ويمكن تزويرها، فلا تستخدمها للحماية.
    /// ترجع: نص من ٣٢ خانة
    /// مثال: تجزئة.md5("abc") ← "900150983cd24fb0d6963f7d28e17f72"
    #[dad_function("md5")]
    fn md5(_cx: &mut Cx, #[ar("النص")] text: TextOrRaw) -> Eval<String> {
        Ok(of::<md5::Md5>(&text.0))
    }

    /// بصمة ملف مهما كان محتواه أو حجمه.
    /// المعاملات:
    ///   المسار: نص أو مسار
    ///   النوع: "sha256" أو "sha1" أو "md5"
    /// ترجع: نص بالست عشري
    /// الأخطاء: كأخطاء ملفات.اقرأ_نص
    /// مثال: تجزئة.ملف("صورة.png")
    #[dad_function("ملف")]
    fn file(
        cx: &mut Cx,
        #[ar("المسار")] path: PathArg,
        #[ar("النوع")]
        #[default("sha256")]
        kind: String,
    ) -> Eval<String> {
        let mut d: Box<dyn DynDigest> = match kind.as_str() {
            "sha256" => Box::new(sha2::Sha256::default()),
            "sha1" => Box::new(sha1::Sha1::default()),
            "md5" => Box::new(md5::Md5::default()),
            _ => {
                let m = format!("نوع البصمة «{kind}» غير معروف");
                return Err(cx
                    .error(ErrorCode::BAD_ARGUMENT, m, "هنا")
                    .help("المتاح: sha256 وsha1 وmd5")
                    .into());
            }
        };
        let failed = |cx: &Cx, e| os::failed(cx, "قراءة", &path.0, &e);
        let mut f = dad_host::fs::open(&path.0).map_err(|e| failed(cx, e))?;
        let mut buf = vec![0; 64 << 10];
        loop {
            match f.read(&mut buf).map_err(|e| failed(cx, e))? {
                0 => return Ok(hex(&d.finalize())),
                n => d.update(&buf[..n]),
            }
            let at = cx.span();
            cx.rt.tick(at)?;
        }
    }

    /// يكتب النص بترميز base64، من حروف إنجليزية فقط. ليس تشفيراً: يفكه أي أحد.
    /// المعاملات:
    ///   النص: نص بترميز UTF-8، أو بايتات
    ///   للروابط: صح ليصلح في الروابط: - و_ بدل + و/، بلا =
    /// ترجع: نص
    /// مثال: تجزئة.رمّز_base64("ضاد") ← "2LbYp9iv"
    #[dad_function("رمّز_base64")]
    fn encode(
        _cx: &mut Cx,
        #[ar("النص")] text: TextOrRaw,
        #[ar("للروابط")]
        #[default(false)]
        url: bool,
    ) -> Eval<String> {
        Ok(if url {
            URL_SAFE_NO_PAD.encode(text.0)
        } else {
            STANDARD.encode(text.0)
        })
    }

    fn unpack(cx: &Cx, text: &str) -> Eval<Vec<u8>> {
        let clean: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '=')
            .collect();
        let clean = clean.replace('+', "-").replace('/', "_");
        URL_SAFE_NO_PAD
            .decode(clean)
            .map_err(|_| bad_format(cx, "هذا النص ليس base64 صحيحاً", "تعذر فكه").into())
    }

    /// يرجع النص الأصلي من base64، بشكليه.
    /// ترجع: نص
    /// الأخطاء: خطأ_قيمة إن لم يكن base64، أو لم يكن الأصل نصاً، وعندها استعمل فك_base64_بايتات
    /// مثال: تجزئة.فك_base64("2LbYp9iv") ← "ضاد"
    #[dad_function("فك_base64")]
    fn decode(cx: &mut Cx, #[ar("النص")] text: String) -> Eval<String> {
        let bytes = unpack(cx, &text)?;
        String::from_utf8(bytes).map_err(|_| {
            bad_format(cx, "الأصل ليس نصاً بترميز UTF-8", "فُك، لكن الناتج ليس نصاً").into()
        })
    }

    /// يرجع البايتات الأصلية من base64، بشكليه. للصور وكل ما ليس نصاً.
    /// ترجع: بايتات
    /// الأخطاء: خطأ_قيمة إن لم يكن base64
    /// مثال: تجزئة.فك_base64_بايتات("/9g=") ← بايتات([٢٥٥، ٢١٦])
    #[dad_function("فك_base64_بايتات")]
    fn decode_bytes(cx: &mut Cx, #[ar("النص")] text: String) -> Eval<Raw> {
        unpack(cx, &text).map(Raw)
    }
}

pub use module::MODULE;
