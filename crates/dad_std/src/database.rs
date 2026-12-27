//! ما تحت وحدة قاعدة_بيانات: اتصال SQLite، والقيم مربوطة دائماً لا مدموجة في نص SQL.
//!
//! SQLite تفتح ملفاتها بنفسها فلا تمر بـ [`dad_host::fs`]. لذلك لا يفتح الوضع المعزول إلا قاعدة في
//! الذاكرة، و[`Gate`] يمنع في كل الأوضاع ما يفتح ملفاً آخر من داخل SQL: ‏ATTACH وVACUUM INTO.

use dad_runtime::{Key, Map, Raise, Runtime, Shared, Signal, Value};
use dad_span::{eastern, Span};
use rusqlite::config::DbConfig;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::{Assign, ValueRef};
use rusqlite::{ffi, Connection, Error, ErrorCode, OpenFlags, Statement, ToSql};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// كل كم عملية داخلية نفحص Ctrl+C وحد الخطوات.
const CHECK_EVERY: i32 = 1000;
/// ذاكرة SQLite في الوضع المعزول، بالبايت. ليست في كومة ضاد فلا يشملها حدها.
const ISOLATED_MEMORY: u32 = 64 << 20;
/// جدول الترحيلات التي طُبقت.
const MIGRATIONS: &str = "_ترحيلات";

/// ما يُقرأ به وصف القاعدة، ولا يغير طريقة عملها. غيرها قد يكتب ملفاً أو يفسد القاعدة.
const PRAGMAS: &[&str] = &[
    "table_info",
    "table_xinfo",
    "table_list",
    "index_list",
    "index_info",
    "index_xinfo",
    "foreign_key_list",
    "foreign_key_check",
    "integrity_check",
    "quick_check",
    "optimize",
];

const OTHER_FILE: u8 = 1;
const TRANSACTION: u8 = 2;
const PRAGMA: u8 = 3;

/// ما يُسمح به داخل SQL، وما يقطع أمراً طال.
struct Gate {
    /// الأمر من هذه الوحدة، لا من المستخدم.
    ours: AtomicBool,
    /// لا معاملة مفتوحة، ثم بدأت VACUUM. تفتح معاملتها بنفسها.
    idle: AtomicBool,
    vacuum: AtomicBool,
    denied: AtomicU8,
    /// ما عمله الأمر الحالي، وأكثر ما يجوز له.
    done: AtomicU64,
    most: AtomicU64,
    signal: Arc<Signal>,
}

impl Gate {
    fn judge(&self, a: &AuthAction) -> Authorization {
        let bad = match a {
            _ if self.ours.load(Relaxed) => return Authorization::Allow,
            // VACUUM تضيف قاعدة مؤقتة بلا اسم.
            AuthAction::Attach { filename: "" } => {
                self.vacuum.store(self.idle.load(Relaxed), Relaxed);
                return Authorization::Allow;
            }
            AuthAction::Transaction { .. } if self.vacuum.load(Relaxed) => {
                return Authorization::Allow
            }
            AuthAction::Attach { .. } => OTHER_FILE,
            // اسم الملف قيمة مربوطة، فلا يُعرف الآن.
            AuthAction::Unknown { code, .. } if *code == ffi::SQLITE_ATTACH => OTHER_FILE,
            AuthAction::Function { function_name } if *function_name == "load_extension" => {
                OTHER_FILE
            }
            AuthAction::Transaction { .. } | AuthAction::Savepoint { .. } => TRANSACTION,
            AuthAction::Pragma { pragma_name, .. }
                if !PRAGMAS.contains(&pragma_name.to_ascii_lowercase().as_str()) =>
            {
                PRAGMA
            }
            _ => return Authorization::Allow,
        };
        self.denied.store(bad, Relaxed);
        Authorization::Deny
    }

    fn too_long(&self) -> bool {
        let done = self.done.fetch_add(CHECK_EVERY as u64, Relaxed) + CHECK_EVERY as u64;
        self.signal.stopped() || done > self.most.load(Relaxed)
    }
}

pub struct Db {
    conn: Connection,
    gate: Arc<Gate>,
    /// كم معاملة مفتوحة، بعضها داخل بعض.
    depth: usize,
    /// دور المهمة التي بدأت المعاملة.
    turn: u64,
}

pub enum Trouble {
    Sql(Error, String),
    /// الرسالة، والمساعدة.
    Ours(String, &'static str),
    /// من ضاد نفسها.
    Raised(Box<Raise>),
}

type Done<T> = Result<T, Trouble>;

fn ours<T>(m: impl Into<String>, help: &'static str) -> Done<T> {
    Err(Trouble::Ours(m.into(), help))
}

/// قيمة معدّة للربط.
pub enum Bound {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl ToSql for Bound {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        match self {
            Bound::Null => a.assign_null(),
            Bound::Int(n) => a.assign_int(*n),
            Bound::Real(n) => a.assign_real(*n),
            Bound::Text(s) => s.as_str().to_sql(a),
            Bound::Blob(b) => b.as_slice().to_sql(a),
        }
    }
}

/// قيم أمر واحد: لعلامات `?` بترتيبها، أو لـ `:اسم` بأسمائها.
pub enum Values {
    Ordered(Vec<Bound>),
    Named(Vec<(String, Bound)>),
}

fn bound(v: &Value) -> Done<Bound> {
    Ok(match v {
        Value::Null => Bound::Null,
        Value::Bool(b) => Bound::Int(i64::from(*b)),
        Value::Int(n) => Bound::Int(*n),
        // SQLite تحفظ «ليس عدداً» كأنها عدم، فتضيع بلا خبر.
        Value::Float(n) if n.is_nan() => {
            return ours("«ليس_عددا» لا تُحفظ في القاعدة", "أعطِ عدداً، أو عدم")
        }
        Value::Float(n) => Bound::Real(*n),
        Value::Str(s) => Bound::Text(s.as_str().to_owned()),
        Value::Bytes(b) => Bound::Blob(b.get().clone()),
        Value::BigInt(_) => {
            return ours(
                "العدد أكبر مما تحفظه القاعدة",
                "أكبر عدد صحيح فيها نحو ٩ كوينتليون. احفظ الأكبر منه نصاً: نص(العدد)",
            )
        }
        v => {
            return ours(
                format!("قيمة من نوع «{}» لا تُحفظ في القاعدة", v.type_name()),
                "تُحفظ الأعداد والنصوص والبايتات وصح وخطأ وعدم. حوّل غيرها: نص(التاريخ)، أو json.حوّل_لنص(القاموس)",
            )
        }
    })
}

pub fn values(v: &Value) -> Done<Values> {
    match v.base() {
        Value::List(l) => l.data.borrow().iter().map(bound).collect::<Done<_>>(),
        Value::Tuple(t) => t.get().iter().map(bound).collect(),
        Value::Dict(d) => {
            let mut out = vec![];
            for (k, v) in d.data.borrow().iter() {
                let Some(name) = k.value.as_str() else {
                    return ours("أسماء القيم نصوص", "مثل: {\"الاسم\": \"سلمى\"}");
                };
                out.push((name.to_owned(), bound(v)?));
            }
            return Ok(Values::Named(out));
        }
        _ => {
            return ours(
                "القيم تُعطى في قائمة، أو في قاموس",
                "لقيمة واحدة: [القيمة]. ولأسماء مثل :الاسم أعطِ {\"الاسم\": القيمة}",
            )
        }
    }
    .map(Values::Ordered)
}

/// يربط القيم، ويرفض الناقص والزائد. SQLite تجعل ما لم يُربط عدماً بلا خبر.
fn bind(s: &mut Statement, given: &Values) -> Done<()> {
    let wanted = s.parameter_count();
    let sql = |e| Trouble::Sql(e, String::new());
    match given {
        Values::Ordered(all) => {
            if let Some(name) = (1..=wanted).find_map(|i| {
                s.parameter_name(i)
                    .filter(|n| !n.starts_with('?'))
                    .map(str::to_owned)
            }) {
                return ours(
                    format!("في الأمر «{name}»، فقيمته تُعطى باسمها"),
                    "أعطِ قاموساً: {\"الاسم\": القيمة}",
                );
            }
            if all.len() != wanted {
                return ours(
                    format!(
                        "في الأمر {} من علامات ?، والقيم {}",
                        eastern(wanted),
                        eastern(all.len())
                    ),
                    "لكل علامة ? قيمة واحدة، بالترتيب نفسه",
                );
            }
            for (i, v) in all.iter().enumerate() {
                s.raw_bind_parameter(i + 1, v).map_err(sql)?;
            }
        }
        Values::Named(all) => {
            let mut used = 0;
            for i in 1..=wanted {
                let name = s.parameter_name(i).filter(|n| !n.starts_with('?'));
                let Some(name) = name.map(|n| n[1..].to_owned()) else {
                    return ours(
                        "في الأمر علامة ? بلا اسم، والقيم معطاة بأسمائها",
                        "أعطِ القيم في قائمة، أو اكتب :الاسم مكان كل ?",
                    );
                };
                let Some((_, v)) = all.iter().find(|(n, _)| *n == name) else {
                    return ours(
                        format!("لم تُعطَ قيمة «:{name}»"),
                        "أضفها إلى القاموس بالاسم نفسه دون النقطتين",
                    );
                };
                s.raw_bind_parameter(i, v).map_err(sql)?;
                used += 1;
            }
            if used < all.len() {
                let extra = all.iter().find(|(n, _)| {
                    !(1..=wanted).any(|i| s.parameter_name(i).is_some_and(|p| p[1..] == **n))
                });
                let name = extra.map_or("", |(n, _)| n);
                return ours(
                    format!("القيمة «{name}» ليس لها مكان في الأمر"),
                    "تأكد من الاسم، أو احذفها من القاموس",
                );
            }
        }
    }
    Ok(())
}

impl Db {
    /// `path` عدم لقاعدة في الذاكرة.
    pub fn open(
        path: Option<&Path>,
        read_only: bool,
        wait: Duration,
        signal: Arc<Signal>,
    ) -> Done<Db> {
        let failed = |e| Trouble::Sql(e, String::new());
        let mut flags = OpenFlags::SQLITE_OPEN_NO_MUTEX;
        flags |= match read_only {
            true => OpenFlags::SQLITE_OPEN_READ_ONLY,
            false => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        };
        let mut conn = match path {
            // كاملاً، فلا يبدأ بـ «file:» التي تقبل SQLite بعدها خيارات.
            Some(p) => {
                let full = dad_host::fs::absolute(p).unwrap_or_else(|_| p.to_owned());
                Connection::open_with_flags(full, flags)
            }
            None => Connection::open_in_memory_with_flags(flags),
        }
        .map_err(failed)?;
        conn.busy_timeout(wait).map_err(failed)?;
        for (what, on) in [
            (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
            (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
            (DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, true),
            // "اسم" عمود، و'نص' نص. بدون هذا يصبح العمود الذي فيه غلطة إملائية نصاً.
            (DbConfig::SQLITE_DBCONFIG_DQS_DML, false),
            (DbConfig::SQLITE_DBCONFIG_DQS_DDL, false),
        ] {
            conn.set_db_config(what, on).map_err(failed)?;
        }
        if dad_host::jail::locked() {
            let limits =
                format!("PRAGMA hard_heap_limit={ISOLATED_MEMORY}; PRAGMA temp_store=MEMORY;");
            run_all(&conn, &limits)?;
        }
        if path.is_some() {
            // يقرأ أول الملف، فيظهر هنا إن لم يكن قاعدة. وWAL يجعل القراءة لا تنتظر الكتابة.
            run_all(&conn, "SELECT count(*) FROM sqlite_schema;")?;
            if !read_only {
                run_all(&conn, "PRAGMA journal_mode=WAL;")?;
            }
        }
        let gate = Arc::new(Gate {
            ours: AtomicBool::new(false),
            idle: AtomicBool::new(true),
            vacuum: AtomicBool::new(false),
            denied: AtomicU8::new(0),
            done: AtomicU64::new(0),
            most: AtomicU64::new(u64::MAX),
            signal,
        });
        let g = gate.clone();
        conn.authorizer(Some(move |c: AuthContext| g.judge(&c.action)))
            .map_err(failed)?;
        let g = gate.clone();
        conn.progress_handler(CHECK_EVERY, Some(move || g.too_long()))
            .map_err(failed)?;
        Ok(Db {
            conn,
            gate,
            depth: 0,
            turn: 0,
        })
    }

    /// قبل كل استدعاء. يرجع بعده [`Db::spent`] ما عُمل.
    pub fn begin(&self, most: Option<u64>) {
        self.gate.most.store(most.unwrap_or(u64::MAX), Relaxed);
        self.gate.done.store(0, Relaxed);
        self.gate.denied.store(0, Relaxed);
        self.gate.idle.store(self.depth == 0, Relaxed);
        self.gate.vacuum.store(false, Relaxed);
    }

    pub fn spent(&self) -> u64 {
        self.gate.done.load(Relaxed)
    }

    fn own<T>(&self, f: impl FnOnce(&Connection) -> Done<T>) -> Done<T> {
        self.gate.ours.store(true, Relaxed);
        let r = f(&self.conn);
        self.gate.ours.store(false, Relaxed);
        r
    }

    /// في المعاملة يعمل من بدأها وحده. ولو سمحنا بـ «انتظر» داخلها لدخل فيها أمر مهمة أخرى.
    fn alone(&self) -> Done<()> {
        if self.depth > 0 && self.turn != crate::events::turn() {
            return ours(
                "في القاعدة معاملة مفتوحة منذ ما قبل «انتظر»",
                "لا تكتب «انتظر» داخل «مع القاعدة.معاملة()»: انتظر أولاً، ثم افتح المعاملة",
            );
        }
        Ok(())
    }

    fn prepare(&self, sql: &str) -> Done<Statement<'_>> {
        self.alone()?;
        self.conn.prepare(sql).map_err(|e| self.explain(e, sql))
    }

    /// ما منعناه نحن له رسالته، وما سواه من SQLite.
    fn explain(&self, e: Error, sql: &str) -> Trouble {
        let (m, help) = match self.gate.denied.swap(0, Relaxed) {
            _ if matches!(e, Error::MultipleStatement) => (
                "في النص أكثر من أمر SQL واحد",
                "نفّذ كل أمر وحده. ولإنشاء الجداول استعمل: القاعدة.رحّل([...])",
            ),
            OTHER_FILE => (
                "لا يفتح أمر SQL ملفاً آخر",
                "افتح القاعدة الأخرى وحدها: قاعدة_بيانات.افتح(المسار)",
            ),
            TRANSACTION => (
                "المعاملة لا تُفتح بأمر SQL",
                "اكتب: مع القاعدة.معاملة()، فتُلغى وحدها إن وقع خطأ",
            ),
            PRAGMA => (
                "هذا الإعداد لا يُغيّر من SQL",
                "تضبط ضاد إعدادات القاعدة عند فتحها. والمسموح ما يصف الجداول، مثل pragma table_info",
            ),
            _ => return Trouble::Sql(e, sql.to_owned()),
        };
        Trouble::Ours(m.to_owned(), help)
    }

    /// ينفذ أمراً لا يرجع صفوفاً، مرة لكل مجموعة قيم. يرجع كم صفاً تغير.
    pub fn execute(&self, sql: &str, each: &[Values]) -> Done<u64> {
        let mut s = self.prepare(sql)?;
        if s.column_count() > 0 {
            return ours(
                "هذا الأمر يرجع صفوفاً",
                "استعمل: القاعدة.استعلم(...)، أو القاعدة.أول(...) لصف واحد",
            );
        }
        let before = self.conn.total_changes();
        let mut changed = 0;
        for v in each {
            bind(&mut s, v)?;
            changed += s.raw_execute().map_err(|e| self.explain(e, sql))? as u64;
        }
        // أمر مثل create table لا يغير صفوفاً، و`changes` تبقى فيه من الأمر الذي قبله.
        Ok(match self.conn.total_changes() == before {
            true => 0,
            false => changed,
        })
    }

    /// صفوف الناتج قواميس. `most` أكثر ما نقرأ منها.
    pub fn query(
        &self,
        rt: &mut Runtime,
        at: Span,
        sql: &str,
        given: &Values,
        most: usize,
    ) -> Done<Vec<Value>> {
        let mut s = self.prepare(sql)?;
        if s.column_count() == 0 {
            return ours("هذا الأمر لا يرجع صفوفاً", "استعمل: القاعدة.نفّذ(...)");
        }
        let mut keys: Vec<(String, Key)> = vec![];
        for name in s.column_names() {
            if keys.iter().any(|(n, _)| n == name) {
                return ours(
                    format!("في الناتج عمودان باسم «{name}»"),
                    "سمِّ أحدهما باسم آخر: select أ.الاسم as اسم_الطالب",
                );
            }
            let k = rt.key(&Value::text(name), at).map_err(Trouble::Raised)?;
            keys.push((name.to_owned(), k));
        }
        bind(&mut s, given)?;
        let mut out = vec![];
        let mut rows = s.raw_query();
        while out.len() < most {
            let Some(row) = rows.next().map_err(|e| self.explain(e, sql))? else {
                break;
            };
            let mut one = Map::default();
            for (i, (name, k)) in keys.iter().enumerate() {
                let v = row.get_ref(i).map_err(|e| self.explain(e, sql))?;
                let v = match v {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => Value::Int(n),
                    ValueRef::Real(n) => Value::Float(n),
                    ValueRef::Blob(b) => Value::bytes(b.to_vec()),
                    ValueRef::Text(t) => match std::str::from_utf8(t) {
                        Ok(t) => Value::text(t),
                        Err(_) => {
                            return ours(
                                format!("في العمود «{name}» نص ليس بترميز UTF-8"),
                                "اقرأه بايتات: select cast(العمود as blob) as العمود",
                            );
                        }
                    },
                };
                one.insert(k.clone(), v);
            }
            out.push(Value::Dict(Shared::new(one)));
        }
        Ok(out)
    }

    pub fn last_id(&self) -> i64 {
        self.conn.last_insert_rowid()
    }

    pub fn start(&mut self) -> Done<()> {
        self.alone()?;
        let sql = match self.depth {
            // تحجز الكتابة من البداية: لو حجزتها عند أول تعديل لفشلت إن سبقها برنامج آخر.
            0 if !self.conn.is_readonly("main").unwrap_or(false) => "BEGIN IMMEDIATE".to_owned(),
            0 => "BEGIN".to_owned(),
            n => format!("SAVEPOINT dad_{n}"),
        };
        self.own(|c| run_all(c, &sql))?;
        self.gate.idle.store(false, Relaxed);
        self.turn = crate::events::turn();
        self.depth += 1;
        Ok(())
    }

    /// ينهي آخر معاملة فُتحت. إن فشل الحفظ أُلغيت.
    pub fn finish(&mut self, keep: bool) -> Done<()> {
        if self.depth == 0 {
            return ours("لا توجد معاملة مفتوحة", "افتحها بـ: مع القاعدة.معاملة()");
        }
        self.depth -= 1;
        // امتلاء القرص مثلاً يلغي المعاملة كلها من داخل SQLite.
        if self.conn.is_autocommit() {
            self.depth = 0;
            return match keep {
                true => ours(
                    "أُلغيت المعاملة كلها بسبب خطأ وقع فيها",
                    "لم يُحفظ منها شيء، فأعدها",
                ),
                false => Ok(()),
            };
        }
        let n = self.depth;
        let (save, undo) = match n {
            0 => ("COMMIT".to_owned(), "ROLLBACK".to_owned()),
            n => (
                format!("RELEASE dad_{n}"),
                format!("ROLLBACK TO dad_{n}; RELEASE dad_{n}"),
            ),
        };
        self.own(|c| {
            let saved = match keep {
                true => run_all(c, &save),
                false => return run_all(c, &undo),
            };
            if saved.is_err() {
                let _ = run_all(c, &undo);
            }
            saved
        })
    }

    /// يطبق ما لم يُطبق من الترحيلات، كلها أو لا شيء منها. يرجع كم طُبق.
    pub fn migrate(&mut self, all: &[String]) -> Done<usize> {
        if self.depth > 0 {
            return ours(
                "الترحيلات تفتح معاملتها بنفسها",
                "استدعِ «رحّل» خارج «مع القاعدة.معاملة()»",
            );
        }
        // إعادة بناء جدول تحذفه أولاً، فتُحذف معه الصفوف التي تشير إليه. نفحص الروابط كلها في الآخر.
        self.conn
            .set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, false)
            .map_err(|e| Trouble::Sql(e, String::new()))?;
        let r = self.start().and_then(|()| {
            let r = self.apply(all);
            let kept = self.finish(r.is_ok());
            r.and_then(|n| kept.map(|()| n))
        });
        self.conn
            .set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, true)
            .map_err(|e| Trouble::Sql(e, String::new()))?;
        r
    }

    fn apply(&self, all: &[String]) -> Done<usize> {
        let failed = |e| Trouble::Sql(e, String::new());
        let table = format!(
            "CREATE TABLE IF NOT EXISTS \"{MIGRATIONS}\" (\
             \"الرقم\" INTEGER PRIMARY KEY, \"البصمة\" TEXT NOT NULL, \
             \"الوقت\" TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)"
        );
        run_all(&self.conn, &table)?;
        let mut before = vec![];
        {
            let sql = format!("SELECT \"البصمة\" FROM \"{MIGRATIONS}\" ORDER BY \"الرقم\"");
            let mut s = self.conn.prepare(&sql).map_err(failed)?;
            let mut rows = s.raw_query();
            while let Some(r) = rows.next().map_err(failed)? {
                before.push(r.get::<_, String>(0).map_err(failed)?);
            }
        }
        if before.len() > all.len() {
            return ours(
                format!(
                    "طُبق على القاعدة {} من الترحيلات، وفي البرنامج {}",
                    eastern(before.len()),
                    eastern(all.len())
                ),
                "هذه نسخة أقدم من البرنامج، أو حُذف منها ترحيل. الترحيلات تُضاف في آخر القائمة ولا تُحذف",
            );
        }
        for (i, sql) in all.iter().enumerate() {
            // المسافات في الطرفين تتغير مع ترتيب الملف.
            let mark: String = Sha256::digest(sql.trim().as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            match before.get(i) {
                Some(old) if *old == mark => continue,
                Some(_) => {
                    return ours(
                        format!("الترحيل {} تغيّر بعد أن طُبق على القاعدة", eastern(i + 1)),
                        "أعده كما كان، واكتب التعديل ترحيلاً جديداً في آخر القائمة",
                    )
                }
                None => {}
            }
            let mut batch = rusqlite::Batch::new(&self.conn, sql);
            loop {
                let step = FallibleIterator::next(&mut batch).and_then(|s| match s {
                    Some(mut s) if s.column_count() > 0 => {
                        let mut rows = s.raw_query();
                        while rows.next()?.is_some() {}
                        Ok(true)
                    }
                    Some(mut s) => s.raw_execute().map(|_| true),
                    None => Ok(false),
                });
                match step.map_err(|e| self.explain(e, sql)) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(Trouble::Ours(m, help)) => {
                        return ours(format!("{m}، في الترحيل {}", eastern(i + 1)), help)
                    }
                    Err(e) => return Err(e),
                }
            }
            let done = format!("INSERT INTO \"{MIGRATIONS}\"(\"الرقم\", \"البصمة\") VALUES (?, ?)");
            self.conn
                .execute(&done, (i as i64 + 1, &mark))
                .map_err(failed)?;
        }
        if before.len() < all.len() {
            let mut s = self
                .conn
                .prepare("PRAGMA foreign_key_check")
                .map_err(failed)?;
            let mut rows = s.raw_query();
            if let Some(r) = rows.next().map_err(failed)? {
                let table: String = r.get(0).map_err(failed)?;
                return ours(
                    format!("بعد الترحيلات في الجدول «{table}» صف يشير إلى ما لا يوجد"),
                    "لم يُطبق شيء. أصلح الصفوف في الترحيل نفسه قبل آخره",
                );
            }
        }
        Ok(all.len() - before.len())
    }
}

fn run_all(c: &Connection, sql: &str) -> Done<()> {
    c.execute_batch(sql)
        .map_err(|e| Trouble::Sql(e, String::new()))
}

/// قيد في الجدول منع التعديل: نوعه، والرسالة.
pub fn constraint(e: &Error) -> Option<(&'static str, String)> {
    let Error::SqliteFailure(e, m) = e else {
        return None;
    };
    if e.code != ErrorCode::ConstraintViolation {
        return None;
    }
    let what = m.as_deref().unwrap_or("");
    let what = what.split_once("failed: ").map_or("", |(_, w)| w).trim();
    // «طلاب.الاسم, طلاب.الصف»
    let columns = what.replace(", ", " و");
    Some(match e.extended_code.get() {
        ffi::SQLITE_CONSTRAINT_UNIQUE
        | ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        | ffi::SQLITE_CONSTRAINT_ROWID => ("تكرار", format!("القيمة موجودة من قبل في «{columns}»")),
        ffi::SQLITE_CONSTRAINT_NOTNULL => ("ناقص", format!("«{columns}» لا يقبل عدم")),
        ffi::SQLITE_CONSTRAINT_FOREIGNKEY => (
            "رابط",
            "صف يشير إلى صف غير موجود في جدول آخر، أو يشير إليه غيره".to_owned(),
        ),
        ffi::SQLITE_CONSTRAINT_CHECK => ("شرط", format!("القيمة تخالف الشرط «{columns}»")),
        // من raise(abort, 'رسالة') في مشغّل.
        _ => (
            "شرط",
            m.clone()
                .unwrap_or_else(|| "قيد في الجدول منع التعديل".into()),
        ),
    })
}

/// ما لم تفهمه القاعدة من SQL، بالعربية.
pub fn syntax(message: &str) -> (String, Option<&'static str>) {
    let after = |start: &str| message.strip_prefix(start).map(str::trim);
    if let Some(t) = after("no such table: ") {
        let help = "تأكد من الاسم. والجداول تُنشأ بـ: القاعدة.رحّل([\"create table ...\"])";
        return (format!("لا يوجد جدول باسم «{t}»"), Some(help));
    }
    if let Some(c) = after("no such column: ") {
        let c = c
            .split(" - should this")
            .next()
            .unwrap_or(c)
            .trim_matches('"');
        let help = "تأكد من الاسم. والنص داخل SQL بين علامتي '، والأفضل أن يكون ? وقيمته في القائمة";
        return (format!("لا يوجد عمود باسم «{c}»"), Some(help));
    }
    if let Some(f) = after("no such function: ") {
        return (format!("لا توجد في SQL دالة باسم «{f}»"), None);
    }
    if message == "SQL is empty or comment only" {
        let help = "اكتب أمر SQL، مثل: select * from طلاب";
        return ("أمر SQL فارغ".into(), Some(help));
    }
    if message == "incomplete input" {
        return (
            "أمر SQL ناقص".into(),
            Some("تأكد أن كل قوس وكل علامة نص مغلقة"),
        );
    }
    let near = after("near \"").and_then(|m| m.strip_suffix("\": syntax error"));
    if let Some(near) = near {
        return (format!("أمر SQL غير صحيح عند «{near}»"), None);
    }
    if let Some(t) = message
        .strip_suffix(" already exists")
        .and_then(|m| m.strip_prefix("table "))
    {
        return (
            format!("الجدول «{}» موجود من قبل", t.trim_matches('"')),
            None,
        );
    }
    ("أمر SQL غير صحيح".into(), None)
}
