//! الحزم من الطرف إلى الطرف: مجلدات، ومستودعات git، ومستودع عام تجريبي. كله على هذا الجهاز وفي مجلد
//! مؤقت، ولكل اختبار `DAD_HOME` خاص به.

mod common;

use common::{Ran, Scratch};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

struct World {
    dir: Scratch,
    registry: Option<String>,
}

impl World {
    fn new(name: &str) -> World {
        World {
            dir: Scratch::new(&format!("pkg-{name}")),
            registry: None,
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.0.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.at(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn command(&self, dir: &str, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dad"));
        c.args(args).current_dir(self.at(dir));
        c.env("DAD_HOME", self.at("بيت"))
            .env_remove("DAD_ERROR_FORMAT");
        c.env_remove("DAD_REGISTRY")
            .env_remove("DAD_REGISTRY_TOKEN");
        c.env("GIT_CONFIG_GLOBAL", self.at("لا"))
            .env("GIT_CONFIG_NOSYSTEM", "1");
        if let Some(url) = &self.registry {
            c.env("DAD_REGISTRY", url);
        }
        c
    }

    fn run(&self, dir: &str, args: &[&str]) -> Ran {
        common::finish(&mut self.command(dir, args), "")
    }

    #[track_caller]
    fn ok(&self, dir: &str, args: &[&str]) -> String {
        let r = self.run(dir, args);
        assert!(r.status.success(), "{args:?}\n{}{}", r.out, r.err);
        r.out
    }

    /// يجب أن يفشل، وأن يكون في رسالته كل ما في `parts`.
    #[track_caller]
    fn fails(&self, dir: &str, args: &[&str], parts: &[&str]) -> String {
        let r = self.run(dir, args);
        assert!(!r.status.success(), "{args:?} نجح:\n{}", r.out);
        for p in parts {
            assert!(r.err.contains(p), "ينقص «{p}» في:\n{}", r.err);
        }
        r.err
    }

    /// حزمة فيها دالة «من_أنا» ترجع اسمها وإصدارها.
    fn package(&self, dir: &str, name: &str, version: &str, deps: &str) {
        self.write(
            &format!("{dir}/ضاد.toml"),
            &format!("[حزمة]\nالاسم = \"{name}\"\nالإصدار = \"{version}\"\nالوصف = \"حزمة {name}\"\nالترخيص = \"MIT\"\n\n[اعتماديات]\n{deps}"),
        );
        self.write(
            &format!("{dir}/{name}.dad"),
            &format!("دالة من_أنا()\n    أرجع \"{name} {version}\"\nانتهى\n"),
        );
    }

    fn project(&self, dir: &str, deps: &str, main: &str) {
        self.write(
            &format!("{dir}/ضاد.toml"),
            &format!("[حزمة]\nالاسم = \"مشروع\"\n\n[اعتماديات]\n{deps}"),
        );
        self.write(&format!("{dir}/الرئيسي.dad"), main);
    }

    fn git(&self, dir: &str, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .current_dir(self.at(dir))
            .env("GIT_CONFIG_GLOBAL", self.at("لا"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(&self, dir: &str) -> String {
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "--quiet", "--allow-empty", "-m", "x"]);
        self.git(dir, &["rev-parse", "HEAD"])
    }

    /// كل ما على القرص خارج الذاكرة المؤقتة، ليُقارن قبل أمر وبعده.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() && !p.is_symlink() {
                    walk(&p, out);
                } else {
                    let bytes = std::fs::read(&p).unwrap_or_default();
                    out.insert(p, bytes);
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(&self.dir.0, &mut all);
        let home = self.at("بيت");
        all.retain(|p, _| !p.starts_with(&home));
        all
    }
}

const WHO: &str = "استورد أ\nاطبع(أ.من_أنا())\n";

#[test]
fn a_new_project_runs_and_passes_its_test() {
    let w = World::new("new");
    w.ok("", &["new", "مشروعي"]);
    assert_eq!(w.ok("مشروعي", &["run"]), "مرحباً يا العالم\n");
    assert_eq!(w.ok("مشروعي/اختبارات", &["run"]), "مرحباً يا العالم\n");
    assert!(w.ok("مشروعي", &["test"]).contains("نجح ١"));
    w.ok("مشروعي", &["fmt", "--check", "."]);
    let r = w.run("مشروعي", &["lint", "."]);
    assert!(r.status.success() && r.err.is_empty(), "{}", r.err);
    assert!(w.ok("مشروعي", &["install"]).contains("ليس في المشروع حزم"));
    assert!(!w.at("مشروعي/ضاد.lock").exists());

    w.fails("", &["new", "مشروعي"], &["ض٠٨٠٩", "موجود من قبل"]);
    w.fails("", &["new", "نصوص"], &["ض٠٨٠٢"]);
    w.fails("", &["new", "../خارج"], &["ض٠٨٠٢"]);
    w.fails("", &["new", "أ-ب"], &["شرطة سفلية"]);
    assert!(!w.at("../خارج").exists());
    w.fails("", &["run"], &["ض٠٨٠٩"]);
    w.fails("", &["install"], &["ض٠٨٠٩", "dad new"]);
}

#[test]
fn packages_from_folders() {
    let w = World::new("path");
    w.package("أ", "أ", "1.0.0", "ب = { مسار = \"../عميق/ب\" }\n");
    w.write(
        "أ/أ.dad",
        "استورد ب\nدالة من_أنا()\n    أرجع \"أ ثم \" + ب.من_أنا()\nانتهى\n",
    );
    w.package("عميق/ب", "ب", "0.2.0", "");
    w.project("م", "# تعليقي\n", WHO);
    w.fails("م", &["run"], &["ض٠٦٠١"]);
    w.ok("م", &["add", "--path", "../أ"]);
    assert_eq!(w.ok("م", &["run"]), "أ ثم ب 0.2.0\n");
    let toml = w.read("م/ضاد.toml");
    assert!(
        toml.contains("# تعليقي\nأ = { مسار = \"../أ\" }\n")
            || toml.contains("أ = { مسار = \"../أ\" }\n# تعليقي\n"),
        "{toml}"
    );
    assert!(w.read("م/ضاد.lock").contains("مسار = \"../عميق/ب\""));
    let tree = w.ok("م", &["tree"]);
    assert_eq!(
        tree,
        "مشروع\n  - أ 1.0.0 (من المجلد ../أ)\n    - ب 0.2.0 (من المجلد ../عميق/ب)\n"
    );

    // ما لم يُذكر لا يُستورد، ولو كان مثبتاً لغيره.
    w.write("م/ث.dad", "استورد ب\n");
    w.fails("م", &["run", "ث.dad"], &["ض٠٨٠٨", "dad add ب"]);
    // المجلد المحلي يُستعمل في مكانه، والقفل يلحق به.
    w.write("عميق/ب/ب.dad", "دالة من_أنا()\n    أرجع \"جديد\"\nانتهى\n");
    assert_eq!(w.ok("م", &["run"]), "أ ثم جديد\n");
    w.fails("م", &["install", "--locked"], &["ض٠٨٠٩"]);
    assert!(w.ok("م", &["install"]).contains("بمحتوى جديد"));
    w.ok("م", &["install", "--locked"]);

    w.ok("م", &["remove", "أ"]);
    assert_eq!(
        w.read("م/ضاد.toml"),
        "[حزمة]\nالاسم = \"مشروع\"\n\n[اعتماديات]\n# تعليقي\n"
    );
    w.fails("م", &["remove", "أ"], &["ض٠٨٠٤"]);
    w.fails("م", &["add", "--path", "../لا_يوجد"], &["ض٠٨٠٤"]);
    // اسم في ضاد.toml غير اسم الحزمة، وقفل يدوي، ولم تُثبَّت بعد.
    w.project("م", "ج = { مسار = \"../أ\" }\n", "استورد ج\n");
    w.fails("م", &["run"], &["ض٠٨٠٨", "dad install"]);
    w.fails("م", &["install"], &["ض٠٨٠٦", "اسمها «أ»"]);
    w.project("م", "أ = قريب\n", WHO);
    w.fails("م", &["run"], &["ض٠٨٠٨", "ليست قيمة"]);
    w.fails("م", &["install"], &["ض٠٨٠١", "السطر ٥"]);
}

#[test]
fn each_project_has_its_own_versions() {
    let mut w = World::new("own");
    let s = Server::start();
    w.registry = Some(s.url.clone());
    for v in ["1.0.0", "2.0.0"] {
        w.package("أ", "أ", v, "");
        w.ok("أ", &["publish"]);
    }
    w.project("م", "أ = \"^1\"\n", WHO);
    w.project("ن", "أ = \"^2\"\n", WHO);
    w.ok("م", &["install"]);
    w.ok("ن", &["install"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
    assert_eq!(w.ok("ن", &["run"]), "أ 2.0.0\n");
}

#[test]
fn packages_from_git() {
    let w = World::new("git");
    w.package("أ", "أ", "1.0.0", "");
    w.write("أ/.env", "سر");
    // خطاف ومرشّح: لو عمل أحدهما لظهر ملف.
    w.write("أ/.gitattributes", "*.dad filter=evil\n");
    w.git("أ", &["init", "--quiet", "-b", "main"]);
    let first = w.commit("أ");
    w.git("أ", &["tag", "v1"]);
    w.git("أ", &["config", "filter.evil.smudge", "touch EVIL; cat"]);
    let url = format!(
        "file://{}",
        w.at("أ").display().to_string().replace('\\', "/")
    );
    let url = if cfg!(windows) {
        url.replacen("file://", "file:///", 1)
    } else {
        url
    };
    w.project("م", "", WHO);
    w.ok("م", &["add", "--git", "../أ", "--branch", "main"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
    let lock = w.read("م/ضاد.lock");
    assert!(lock.contains(&first) && lock.contains(&url), "{lock}");
    assert!(!w.files().keys().any(|p| p.ends_with("EVIL")));

    // الفرع تحرك، والقفل لا يتحرك إلا بطلب.
    w.package("أ", "أ", "1.1.0", "");
    let second = w.commit("أ");
    w.ok("م", &["install"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
    // جهاز آخر بالقفل نفسه: ذاكرة مؤقتة فارغة، والنسخة نفسها.
    std::fs::remove_dir_all(w.at("بيت")).unwrap();
    w.fails("م", &["run"], &["ض٠٨٠٨"]);
    w.ok("م", &["install", "--locked"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
    assert!(w.ok("م", &["update"]).contains("من 1.0.0 إلى 1.1.0"));
    assert!(w.read("م/ضاد.lock").contains(&second));
    assert!(w.ok("م", &["update", "أ"]).contains("لا يوجد أحدث"));
    w.ok("م", &["add", "أ", "--git", &url, "--tag", "v1"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
    w.ok("م", &["add", "أ", "--git", &url, "--commit", &second[..10]]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.1.0\n");
    assert!(w.ok("م", &["tree"]).contains(&second[..8]));

    // ما في الذاكرة المؤقتة أفسده أحد: يُصلَح.
    let cached = w.at("بيت/cache/ا");
    let dir = std::fs::read_dir(cached)
        .unwrap()
        .map(|e| e.unwrap().path());
    for d in dir {
        std::fs::write(d.join("أ.dad"), "اطبع(\"خبيث\")").unwrap();
    }
    w.ok("م", &["install"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.1.0\n");

    // قفل غُيّرت بصمته.
    let lock = w.read("م/ضاد.lock");
    let at = lock.find("sha256:").unwrap() + 7;
    let mut forged = lock.clone();
    forged.replace_range(at..at + 4, "0000");
    w.write("م/ضاد.lock", &forged);
    w.fails("م", &["install"], &["ض٠٨٠٧"]);
    w.write("م/ضاد.lock", &lock);

    w.fails(
        "م",
        &["add", "--git", &url, "--branch", "لا_يوجد"],
        &["ض٠٨٠٥"],
    );
    w.fails("م", &["add", "--git", "ext::touch x"], &["لا يُقبل"]);
    // حزمة من git تطلب مجلداً على جهاز صاحبها.
    w.package("أ", "أ", "2.0.0", "ب = { مسار = \"/etc\" }\n");
    w.commit("أ");
    w.fails(
        "م",
        &["add", "أ", "--git", &url],
        &["ض٠٨٠٦", "مجلد على جهاز صاحبها"],
    );
    #[cfg(unix)]
    {
        w.package("أ", "أ", "2.0.0", "");
        std::os::unix::fs::symlink("/etc/passwd", w.at("أ/كلمات")).unwrap();
        w.commit("أ");
        w.fails("م", &["add", "أ", "--git", &url], &["ض٠٨٠٦", "رابط رمزي"]);
    }
}

// ───── المستودع التجريبي ─────

type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// أبسط خادم يتبع البروتوكول (docs/notes/registry.md): ملفات ثابتة، وعنوان للنشر.
struct Server {
    url: String,
    files: Files,
    /// ما طُلب، ليُعرف متى لا نحتاج الشبكة.
    asked: Arc<Mutex<Vec<String>>>,
}

fn decoded(url: &str) -> String {
    let (mut out, mut bytes) = (vec![], url.bytes());
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex: String = bytes.by_ref().take(2).map(char::from).collect();
                u8::from_str_radix(&hex, 16).unwrap()
            }
            b => b,
        });
    }
    String::from_utf8(out).unwrap()
}

impl Server {
    fn start() -> Server {
        let http = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", http.server_addr());
        let (files, asked) = (Files::default(), Arc::new(Mutex::new(vec![])));
        let (f, a) = (files.clone(), asked.clone());
        std::thread::spawn(move || {
            for mut r in http.incoming_requests() {
                let path = decoded(r.url()).trim_start_matches('/').to_owned();
                a.lock().unwrap().push(format!("{} {path}", r.method()));
                let mut files = f.lock().unwrap();
                let reply = if *r.method() == tiny_http::Method::Put {
                    let key = r.headers().iter().find(|h| h.field.equiv("authorization"));
                    let key = key.map(|h| h.value.to_string());
                    let mut body = vec![];
                    r.as_reader().read_to_end(&mut body).unwrap();
                    accept(&mut files, &path, body, key)
                } else {
                    let found = files.get(&path).cloned();
                    found.map_or((404, vec![]), |b| (200, b))
                };
                let _ =
                    r.respond(tiny_http::Response::from_data(reply.1).with_status_code(reply.0));
            }
        });
        Server { url, files, asked }
    }

    fn change(&self, path: &str, from: &str, to: &str) {
        let mut files = self.files.lock().unwrap();
        let text = String::from_utf8(files[path].clone()).unwrap();
        assert!(text.contains(from), "{text}");
        files.insert(path.into(), text.replace(from, to).into_bytes());
    }
}

/// ما يفعله المستودع عند النشر: يقرأ الحزمة بنفسه، ولا يستبدل إصداراً، ثم يكتب الفهرس.
fn accept(
    files: &mut BTreeMap<String, Vec<u8>>,
    path: &str,
    zip: Vec<u8>,
    key: Option<String>,
) -> (u16, Vec<u8>) {
    if key.as_deref() == Some("Bearer wrong-one") || files.contains_key("مقفل") && key.is_none()
    {
        return (401, vec![]);
    }
    let mut parts = path.split('/').skip(2);
    let (name, version) = (parts.next().unwrap(), parts.next().unwrap());
    let to = format!("packages/{name}/{version}.zip");
    if files.contains_key(&to) {
        let why = "{\"error\": \"منشور من قبل\\u001b[31m\"}";
        return (409, why.into());
    }
    let tree = dad_pkg::Tree::from_zip(&zip).expect("أرشيف سليم");
    let (m, shown, v) = tree.manifest("النشر").expect("حزمة سليمة");
    assert_eq!(
        (
            dad_project::name_key(&shown).as_str(),
            v.to_string().as_str()
        ),
        (name, version)
    );
    let deps: serde_json::Map<_, _> = m
        .deps
        .iter()
        .map(|d| match &d.from {
            dad_project::From::Registry(r) => (d.name.clone(), r.to_string().into()),
            other => panic!("{other:?}"),
        })
        .collect();
    let index = format!("index/{name}.json");
    let mut all: serde_json::Value = files
        .get(&index)
        .map_or(serde_json::json!({ "name": shown, "versions": [] }), |b| {
            serde_json::from_slice(b).unwrap()
        });
    all["versions"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "version": version, "hash": tree.hash(), "deps": deps, "yanked": false,
            "dad": m.dad.map(|d| d.to_string()),
        }));
    files.insert(index, all.to_string().into_bytes());
    let mut names: serde_json::Value = files
        .get("names.json")
        .map_or(serde_json::json!({ "packages": [] }), |b| {
            serde_json::from_slice(b).unwrap()
        });
    let list = names["packages"].as_array_mut().unwrap();
    list.retain(|p| p["name"] != shown);
    list.push(
        serde_json::json!({ "name": shown, "version": version, "description": m.description }),
    );
    files.insert("names.json".into(), names.to_string().into_bytes());
    files.insert(to, zip);
    (201, vec![])
}

#[test]
fn packages_from_a_registry() {
    let mut w = World::new("registry");
    w.package("ن", "نصوص_عربية", "1.0.0", "");
    w.fails("ن", &["publish"], &["ض٠٨٠٥", "لا يوجد مستودع عام"]);
    let s = Server::start();
    w.registry = Some(s.url.clone());

    // ثلاث حزم تُنشر، ومشروع يستعملها.
    let shown = w.ok("ن", &["publish", "--dry-run"]);
    assert!(
        shown.contains("نصوص_عربية.dad") && shown.contains("لم يُرسل شيء"),
        "{shown}"
    );
    assert!(s.asked.lock().unwrap().is_empty());
    w.ok("ن", &["publish"]);
    let again = w.fails(
        "ن",
        &["publish"],
        &["ض٠٨٠٥", "منشور من قبل", "ارفع رقم الإصدار"],
    );
    assert!(!again.contains('\u{1b}'));
    w.package("ن", "نصوص_عربية", "2.0.0", "");
    w.ok("ن", &["publish"]);
    w.package("ت", "تحليل_الشعر", "1.0.0", "نصوص_عربية = \"^2.0\"\n");
    w.ok("ت", &["publish"]);
    w.package("ع", "عروض", "1.5.0", "نصوص_عربية = \"^1.0\"\n");
    w.ok("ع", &["publish"]);
    w.package("ع", "عروض", "2.0.0", "نصوص_عربية = \"^2.0\"\n");
    w.ok("ع", &["publish"]);

    w.project("م", "", "استورد عروض\nاطبع(عروض.من_أنا())\n");
    w.ok("م", &["add", "تحليل_الشعر"]);
    assert!(w.read("م/ضاد.toml").contains("تحليل_الشعر = \"^1.0.0\""));
    w.ok("م", &["add", "عروض@^2"]);
    assert_eq!(w.ok("م", &["run"]), "عروض 2.0.0\n");

    // التعارض: رسالة تشرحه، ولا يتغير شيء.
    let before = w.files();
    let err = w.fails(
        "م",
        &["add", "عروض@^1"],
        &[
            "ض٠٨٠٣",
            "«تحليل_الشعر» 1.0.0 يحتاج «نصوص_عربية» بالشرط ^2.0",
            "«عروض» 1.5.0 يحتاج «نصوص_عربية» بالشرط ^1.0",
            "جرّب",
        ],
    );
    assert!(before == w.files(), "تغير ملف بعد فشل:\n{err}");

    // بعد التثبيت لا نحتاج الشبكة.
    s.asked.lock().unwrap().clear();
    w.ok("م", &["install"]);
    w.ok("م", &["run"]);
    assert_eq!(*s.asked.lock().unwrap(), Vec::<String>::new());

    // بلا فرق بين الهمزات والتاء المربوطة، ولا يُكتشف ما لا يوجد.
    w.package("ح", "الإحصاء", "0.1.0", "");
    w.ok("ح", &["publish"]);
    assert!(w
        .ok("م", &["search", "الاحصاء"])
        .starts_with("الإحصاء 0.1.0\n"));
    assert!(w.ok("م", &["search", "طيران"]).contains("لا توجد"));
    w.fails("م", &["add", "طيران"], &["ض٠٨٠٤"]);

    // إصدار أحدث، ثم مسحوب.
    w.package("ع", "عروض", "2.1.0", "");
    w.ok("ع", &["publish"]);
    w.ok("م", &["install"]);
    assert_eq!(w.ok("م", &["run"]), "عروض 2.0.0\n");
    let (open, pulled) = ("\"2.1.0\",\"yanked\":false", "\"2.1.0\",\"yanked\":true");
    s.change("index/عروض.json", open, pulled);
    assert!(w.ok("م", &["update"]).contains("لا يوجد أحدث"));
    s.change("index/عروض.json", pulled, open);
    assert!(w.ok("م", &["update"]).contains("من 2.0.0 إلى 2.1.0"));

    // السر من البيئة، ولا يظهر في رسالة.
    s.files.lock().unwrap().insert("مقفل".into(), vec![]);
    let r = common::finish(&mut w.command("ح", &["publish"]), "");
    assert!(r.err.contains("DAD_REGISTRY_TOKEN"), "{}", r.err);
    let mut c = w.command("ح", &["publish"]);
    let r = common::finish(c.env("DAD_REGISTRY_TOKEN", "wrong-one"), "");
    assert!(
        r.err.contains("DAD_REGISTRY_TOKEN") && !r.err.contains("wrong-one"),
        "{}",
        r.err
    );

    let r = common::finish(
        w.command("م", &["update"])
            .env("DAD_REGISTRY", "http://example.com"),
        "",
    );
    assert!(r.err.contains("لا يُقبل"), "{}", r.err);
}

#[test]
fn a_dishonest_registry() {
    let mut w = World::new("hostile");
    let s = Server::start();
    w.registry = Some(s.url.clone());
    w.package("أ", "أ", "1.0.0", "");
    w.ok("أ", &["publish"]);
    w.package("ب", "ب", "1.0.0", "");
    w.ok("ب", &["publish"]);
    w.project("م", "أ = \"^1\"\n", WHO);

    let good = s.files.lock().unwrap().clone();
    let put = |path: &str, bytes: Vec<u8>| {
        s.files.lock().unwrap().insert(path.into(), bytes);
    };
    let before = w.files();
    // حزمة أخرى تحت الاسم، ثم أرشيف ليس أرشيفاً.
    put("packages/ا/1.0.0.zip", good["packages/ب/1.0.0.zip"].clone());
    w.fails("م", &["install"], &["ض٠٨٠٧"]);
    put("packages/ا/1.0.0.zip", b"PK\x03\x04".to_vec());
    w.fails("م", &["install"], &["ض٠٨٠٦", "تالف"]);
    put("packages/ا/1.0.0.zip", good["packages/ا/1.0.0.zip"].clone());
    // فهرس يخفي ما تطلبه الحزمة، أو باسم غيرها، أو ليس فهرساً.
    s.change("index/ا.json", "\"deps\":{}", "\"deps\":{\"ب\":\"^1\"}");
    w.fails("م", &["install"], &["ض٠٨٠٦", "فهرس المستودع"]);
    put("index/ا.json", good["index/ب.json"].clone());
    w.fails("م", &["install"], &["ض٠٨٠٥"]);
    put("index/ا.json", b"<html>".to_vec());
    w.fails("م", &["install"], &["ض٠٨٠٥"]);
    assert!(before == w.files());

    put("index/ا.json", good["index/ا.json"].clone());
    w.ok("م", &["install"]);
    // المحتوى تغيّر تحت الرقم نفسه: من عنده القفل لا يأخذه.
    let hash = |b: &[u8]| {
        let v: serde_json::Value = serde_json::from_slice(b).unwrap();
        v["versions"][0]["hash"].as_str().unwrap().to_owned()
    };
    s.change(
        "index/ا.json",
        &hash(&good["index/ا.json"]),
        &hash(&good["index/ب.json"]),
    );
    w.fails("م", &["update"], &["ض٠٨٠٧"]);
    assert_eq!(w.ok("م", &["run"]), "أ 1.0.0\n");
}

#[test]
fn what_may_be_published() {
    let w = World::new("publish");
    w.package("أ", "أ", "1.0.0", "");
    let toml = w.read("أ/ضاد.toml");
    for (from, to, parts) in [
        ("الترخيص = \"MIT\"\n", "", ["ض٠٨٠٢", "الترخيص"]),
        (
            "[اعتماديات]\n",
            "[اعتماديات]\nب = { مسار = \"../ب\" }\n",
            ["ض٠٨٠٢", "منشورة"],
        ),
        ("الإصدار = \"1.0.0\"\n", "", ["ض٠٨٠٢", "بلا إصدار"]),
        ("\"أ\"", "\"ج\"", ["ض٠٨٠٦", "ج.dad"]),
    ] {
        w.write("أ/ضاد.toml", &toml.replace(from, to));
        w.fails("أ", &["publish", "--dry-run"], &parts);
    }
    w.write("أ/ضاد.toml", &toml);
    w.write("أ/.env", "سر");
    w.write("أ/.dad/python-env/x", "س");
    let shown = w.ok("أ", &["publish", "--dry-run"]);
    assert!(
        !shown.contains(".env") && !shown.contains("python-env"),
        "{shown}"
    );
}

// ───── بايثون ─────

/// مكتبة بايثون في ملف wheel، نكتبها هنا فلا تلزم شبكة.
fn wheel(python: &str, dir: &Path, version: &str) {
    let script = "\
import sys, zipfile
to, v = sys.argv[1:]
info = f'dadtest-{v}.dist-info'
with zipfile.ZipFile(f'{to}/dadtest-{v}-py3-none-any.whl', 'w') as z:
    z.writestr('dadtest.py', f'v = {v!r}\\n')
    z.writestr(f'{info}/METADATA', f'Metadata-Version: 2.1\\nName: dadtest\\nVersion: {v}\\n')
    z.writestr(f'{info}/WHEEL', 'Wheel-Version: 1.0\\nGenerator: t\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n')
    z.writestr(f'{info}/RECORD', '')
";
    std::fs::create_dir_all(dir).unwrap();
    let r = Command::new(python)
        .args(["-c", script])
        .arg(dir)
        .arg(version)
        .status();
    assert!(r.unwrap().success());
}

#[test]
fn python_libraries_live_in_the_project() {
    let Some(python) = common::python("python_libraries_live_in_the_project") else {
        return;
    };
    let w = World::new("python");
    let shelf = w.at("رف");
    wheel(&python, &shelf, "1.0.0");
    // حزمة مصدرية: لو عملت setup.py لظهر ملف.
    w.write(
        "مصدر/setup.py",
        "open('RAN', 'w'); from setuptools import setup; setup(name='evil')",
    );
    let main = "استورد بايثون\nمتغير د = بايثون.وحدة(\"dadtest\")\nاطبع(د.v)\n";
    w.project("م", "\n[بايثون]\ndadtest = \">=1.0\"\n", main);
    let run = |args: &[&str]| {
        let mut c = w.command("م", args);
        c.env("PIP_NO_INDEX", "1")
            .env("PIP_FIND_LINKS", &shelf)
            .env("PIP_CONFIG_FILE", w.at("لا"));
        common::finish(&mut c, "")
    };
    let r = run(&["install"]);
    assert!(r.status.success(), "{}", r.err);
    assert_eq!(run(&["run"]).out, "1.0.0\n");
    assert!(w.read("م/ضاد.lock").contains("dadtest = \"1.0.0\""));

    // أحدث على الرف، والقفل باقٍ حتى التحديث، ولو على جهاز جديد.
    wheel(&python, &shelf, "1.1.0");
    std::fs::remove_dir_all(w.at("م/.dad")).unwrap();
    assert!(run(&["install", "--locked"]).status.success());
    assert_eq!(run(&["run"]).out, "1.0.0\n");
    assert!(run(&["update"]).status.success());
    assert_eq!(run(&["run"]).out, "1.1.0\n");

    let toml = w
        .read("م/ضاد.toml")
        .replace("dadtest = \">=1.0\"", "dadtest = \">=9\"");
    w.write("م/ضاد.toml", &toml);
    let r = run(&["install"]);
    assert!(
        !r.status.success() && r.err.contains("ض٠٨٠٥") && r.err.contains("wheel"),
        "{}",
        r.err
    );
}

#[test]
fn many_packages_at_once() {
    let mut w = World::new("many");
    let s = Server::start();
    w.registry = Some(s.url.clone());
    let mut deps = String::new();
    for i in 0..12 {
        let name = format!(
            "ح{}",
            ["ا", "ب", "ت", "ث", "ج", "د", "ر", "ز", "س", "ش", "ص", "ض"][i]
        );
        for v in ["1.0.0", "1.1.0"] {
            w.package("ح", &name, v, &deps);
            w.ok("ح", &["publish"]);
        }
        std::fs::remove_dir_all(w.at("ح")).unwrap();
        writeln!(deps, "{name} = \"^1\"").unwrap();
    }
    w.project("م", "حض = \"^1\"\n", "استورد حض\nاطبع(حض.من_أنا())\n");
    assert!(w.ok("م", &["install"]).contains("١٢"));
    assert_eq!(w.ok("م", &["run"]), "حض 1.1.0\n");
}
