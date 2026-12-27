use dad_macros::dad_module;

#[dad_module("_قاعدة")]
mod module {
    use crate::os;
    use dad_runtime::bridge::{Cx, PathArg};
    use dad_runtime::{Eval, Gc, Handle, Value};

    #[cfg(not(web))]
    use super::real;

    const WHAT: &str = "قاعدة البيانات";

    /// قاعدة جديدة، في ملف أو في الذاكرة.
    #[dad_function("_افتح")]
    fn open(
        cx: &mut Cx,
        #[ar("المسار")] path: Option<PathArg>,
        #[ar("للقراءة")] read_only: bool,
        #[ar("المهلة")] wait: f64,
    ) -> Eval<Value> {
        os::has_device(cx, WHAT)?;
        if path.is_some() {
            os::may_keep_database(cx)?;
        }
        #[cfg(web)]
        let made = {
            let _ = (read_only, wait);
            Ok(Value::Null)
        };
        #[cfg(not(web))]
        let made = real::open(cx, path.map(|p| p.0), read_only, wait);
        made
    }

    /// صفوف تغيرت، أو (نوع القيد، الرسالة) إن منعه قيد. الأوامر كلها هنا، لأن المتصفح ليس فيه شيء منها.
    #[dad_function("_اعمل")]
    fn act(
        cx: &mut Cx,
        #[ar("المقبض")] h: Gc<Handle>,
        #[ar("العمل")] what: String,
        #[ar("الأمر")]
        #[default(Value::Null)]
        sql: Value,
        #[ar("القيم")]
        #[default(Value::Null)]
        values: Value,
    ) -> Eval<Value> {
        #[cfg(web)]
        {
            let _ = (h, what, sql, values);
            os::has_device(cx, WHAT)?;
            Ok(Value::Null)
        }
        #[cfg(not(web))]
        real::act(cx, h, &what, sql, values)
    }

    /// يغلق القاعدة. مرتين لا يضر.
    #[dad_function("_أغلق")]
    fn close(_cx: &mut Cx, #[ar("المقبض")] h: Gc<Handle>) -> Eval<()> {
        h.data.replace(None);
        Ok(())
    }

    /// هل أُغلقت؟
    #[dad_function("_مغلقة")]
    fn closed(_cx: &mut Cx, #[ar("المقبض")] h: Gc<Handle>) -> Eval<bool> {
        Ok(h.data.borrow().is_none())
    }
}

pub use module::MODULE;

#[cfg(not(web))]
mod real {
    use crate::database::{constraint, syntax, values, Db, Trouble, Values};
    use crate::os;
    use dad_diagnostics::ErrorCode;
    use dad_runtime::bridge::Cx;
    use dad_runtime::{from_big, Eval, Gc, Handle, Raise, Value};
    use rusqlite::{Error, ErrorCode as Sqlite};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub fn open(cx: &mut Cx, path: Option<PathBuf>, read_only: bool, wait: f64) -> Eval<Value> {
        let Some(wait) = Duration::try_from_secs_f64(wait)
            .ok()
            .filter(|w| w.as_secs() < 1 << 20)
        else {
            return Err(cx.invalid(2, "المهلة عدد ثوانٍ، صفر أو أكثر", "هنا").into());
        };
        if let Some(p) = path.as_deref() {
            check_path(cx, p, read_only)?;
        }
        let signal = cx.rt.signal();
        match Db::open(path.as_deref(), read_only, wait, signal) {
            Ok(db) => Ok(Handle::holding("قاعدة بيانات", db)),
            Err(e) => Err(failed(cx, e, path.as_deref())),
        }
    }

    /// ما تقول فيه SQLite «تعذر فتح الملف» وحدها، ونعرف نحن سببه.
    fn check_path(cx: &Cx, p: &Path, read_only: bool) -> Eval<()> {
        if p.as_os_str().is_empty() || p.as_os_str() == ":memory:" {
            let d = cx.invalid(0, "هذا ليس مسار ملف", "هنا");
            return Err(d.help("لقاعدة مؤقتة: قاعدة_بيانات.في_الذاكرة()").into());
        }
        let absent = !dad_host::fs::present(p);
        let folder = match p.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        if dad_host::fs::is_dir(p) || (absent && (read_only || !dad_host::fs::is_dir(folder))) {
            let kind = match absent {
                true => std::io::ErrorKind::NotFound,
                false => std::io::ErrorKind::IsADirectory,
            };
            return Err(os::failed(cx, "فتح", p, &kind.into()));
        }
        Ok(())
    }

    pub fn act(cx: &mut Cx, h: Gc<Handle>, what: &str, sql: Value, given: Value) -> Eval<Value> {
        let at = cx.span();
        cx.rt.tick(at)?;
        let most = cx.rt.steps_left();
        let text = sql.as_str().map_or_else(String::new, |s| s.to_owned());
        if matches!(what, "نفذ" | "لكل" | "استعلم" | "أول") && sql.as_str().is_none()
        {
            let d = os::bad_format(cx, "الأمر نص SQL", "هنا")
                .help("مثل: القاعدة.استعلم(\"select * from طلاب\")");
            return Err(Box::<Raise>::from(d).class("خطأ_نوع"));
        }
        // ما قد يستدعي شيفرة المستخدم قبل أن نمسك القاعدة.
        let many = match what {
            "لكل" | "رحل" => cx.collect(&given)?,
            _ => vec![],
        };
        let rt = &mut *cx.rt;
        let done = h.with(|db: &mut Db| {
            db.begin(most);
            let r = match what {
                "نفذ" => values(&given)
                    .and_then(|v| db.execute(&text, &[v]))
                    .map(|n| from_big(n.into())),
                "لكل" => many
                    .iter()
                    .map(values)
                    .collect::<Result<Vec<Values>, _>>()
                    .and_then(|all| db.execute(&text, &all))
                    .map(|n| from_big(n.into())),
                "استعلم" => values(&given)
                    .and_then(|v| db.query(rt, at, &text, &v, usize::MAX))
                    .map(Value::list),
                "أول" => values(&given)
                    .and_then(|v| db.query(rt, at, &text, &v, 1))
                    .map(|all| all.first().copied().unwrap_or(Value::Null)),
                "رحل" => many
                    .iter()
                    .map(|m| match m.as_str() {
                        Some(m) => Ok(m.to_owned()),
                        None => Err(Trouble::Ours(
                            "كل ترحيل نص SQL".into(),
                            "مثل: [\"create table طلاب(الاسم text)\"]",
                        )),
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .and_then(|all| db.migrate(&all))
                    .map(|n| Value::Int(n as i64)),
                "ابدأ" => db.start().map(|()| Value::Null),
                "احفظ" => db.finish(true).map(|()| Value::Null),
                "ألغ" => db.finish(false).map(|()| Value::Null),
                _ => Ok(Value::Int(db.last_id())),
            };
            (r, db.spent())
        });
        let Some((done, spent)) = done else {
            let d = cx.error(ErrorCode::DATABASE, "القاعدة مغلقة", "أُغلقت من قبل");
            return Err(d.help("افتحها من جديد، أو انقل هذا السطر داخل «مع»").into());
        };
        // Ctrl+C أثناء الأمر، أو نفاد الخطوات.
        cx.rt.tick(at)?;
        cx.rt.steps(at, spent)?;
        match done {
            Ok(v) => Ok(v),
            Err(Trouble::Sql(e, sql)) => match constraint(&e) {
                Some((kind, message)) => {
                    Ok(Value::tuple(vec![Value::text(kind), Value::text(message)]))
                }
                None => Err(failed(cx, Trouble::Sql(e, sql), None)),
            },
            Err(e) => Err(failed(cx, e, None)),
        }
    }

    fn failed(cx: &Cx, e: Trouble, path: Option<&Path>) -> Box<Raise> {
        let label = "مشكلة في قاعدة البيانات";
        let (e, sql) = match e {
            Trouble::Raised(r) => return r,
            Trouble::Ours(m, help) => {
                return cx.error(ErrorCode::DATABASE, m, label).help(help).into()
            }
            Trouble::Sql(e, sql) => (e, sql),
        };
        let (code, original) = match &e {
            Error::SqliteFailure(f, m) => {
                (Some(f.code), m.clone().unwrap_or_else(|| f.to_string()))
            }
            Error::SqlInputError { error, msg, .. } => (Some(error.code), msg.clone()),
            e => (None, e.to_string()),
        };
        // الملف نفسه، لا الأمر.
        let of_file = match code {
            Some(Sqlite::DatabaseBusy | Sqlite::DatabaseLocked) => Some((
                "القاعدة مشغولة: برنامج آخر يكتب فيها",
                "حاول بعد قليل، أو زد المهلة: افتح(المسار، المهلة = ٣٠)",
            )),
            Some(Sqlite::NotADatabase) => Some((
                "الملف ليس قاعدة بيانات SQLite",
                "تأكد من المسار. ملف آخر بهذا الاسم؟",
            )),
            Some(Sqlite::DatabaseCorrupt) => Some(("ملف القاعدة تالف", "ارجع إلى نسخة احتياطية")),
            Some(Sqlite::ReadOnly) => Some((
                "القاعدة مفتوحة للقراءة وحدها",
                "افتحها دون «للقراءة = صح»، وتأكد أن الملف ومجلده يقبلان الكتابة",
            )),
            Some(Sqlite::DiskFull) => Some((
                "امتلأ القرص، أو بلغت القاعدة حدها",
                "أفسح مكاناً ثم أعد المحاولة",
            )),
            Some(Sqlite::OutOfMemory) => Some((
                "احتاج الأمر ذاكرة أكثر من المسموح",
                "اقرأ صفوفاً أقل بـ limit",
            )),
            Some(Sqlite::CannotOpen | Sqlite::PermissionDenied | Sqlite::SystemIoFailure) => {
                Some((
                    "تعذر فتح ملف القاعدة أو الكتابة فيه",
                    "تأكد من صلاحيات الملف ومجلده",
                ))
            }
            _ => None,
        };
        let mut d = match of_file {
            Some((m, help)) => cx.error(ErrorCode::DATABASE, m, label).help(help),
            None => {
                let (m, help) = syntax(&original);
                let d = cx.error(ErrorCode::DATABASE, m, label);
                match (foreign_marks(&sql), help) {
                    (true, _) => d.help("في SQL تُكتب الفاصلة , وعلامة القيمة ? والأرقام 123 بالإنجليزية، حتى مع الأسماء العربية"),
                    (false, Some(h)) => d.help(h),
                    (false, None) => d,
                }
            }
        };
        if let Some(p) = path {
            d = d.note(format!("المسار: {}", p.display()));
        }
        let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        if !sql.is_empty() {
            let short: String = sql.chars().take(120).collect();
            let more = if short.len() < sql.len() { "…" } else { "" };
            d = d.note(format!("الأمر: {short}{more}"));
        }
        let r = Box::<Raise>::from(d.note(format!("السبب من SQLite: {original}")));
        match of_file {
            Some(_) => r.class("خطأ_نظام"),
            None => r,
        }
    }

    /// لوحة المفاتيح العربية تكتب هذه بدل علامات SQL، وتعدها SQLite من حروف الأسماء.
    fn foreign_marks(sql: &str) -> bool {
        // ما بين علامتي ' نص، فيه ما يشاء.
        sql.split('\'').step_by(2).any(|part| {
            part.contains([
                '،', '؟', '؛', '٠', '١', '٢', '٣', '٤', '٥', '٦', '٧', '٨', '٩',
            ])
        })
    }
}
