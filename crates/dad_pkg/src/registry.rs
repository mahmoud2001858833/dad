//! عميل المستودع العام. البروتوكول في docs/notes/registry.md: ملفات ثابتة يقدمها أي خادم.
//!
//! لا يوجد مستودع عام بعد، ولا عنوان افتراضي هنا: العنوان من `DAD_REGISTRY`.

use crate::tree::{too_big, MOST_BYTES};
use crate::{clean, error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_project::{check_name, name_key, requirement, version, Version, VersionReq};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use ureq::Agent;

const MOST_IN_INDEX: u64 = 8 << 20;

/// إصدار واحد كما يصفه الفهرس.
#[derive(Debug, Clone)]
pub struct Offer {
    pub version: Version,
    pub hash: String,
    pub deps: Vec<(String, VersionReq)>,
    /// سُحب بعد نشره: لا يُختار، ومن قفله يبقى معه.
    pub yanked: bool,
    pub dad: Option<VersionReq>,
}

#[derive(Debug)]
pub struct Listing {
    pub name: String,
    pub offers: Vec<Offer>,
}

pub struct Registry {
    pub base: String,
    agent: Agent,
    seen: RefCell<HashMap<String, Rc<Listing>>>,
}

/// الأسماء العربية في العنوان بالبايتات.
fn escaped(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    text.bytes()
        .map(|b| match plain(b) {
            true => char::from(b).to_string(),
            false => format!("%{b:02X}"),
        })
        .collect()
}

/// بلا تشفير على هذا الجهاز وحده.
fn local(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = match host.strip_prefix("[::1]") {
        Some(_) => return !host.contains('@'),
        None => host.split(':').next().unwrap_or(""),
    };
    ["127.0.0.1", "localhost"].contains(&host)
}

impl Registry {
    /// المستودع الذي حدده المستخدم.
    pub fn chosen() -> Res<Registry> {
        let set = dad_host::env::var("DAD_REGISTRY").filter(|v| !v.trim().is_empty());
        let Some(url) = set else {
            return Err(Box::new(
                error(ErrorCode::FETCH_FAILED, "لا يوجد مستودع عام لحزم ضاد بعد")
                    .help("خذ الحزمة من مجلد: dad add --path ../أدوات")
                    .help("أو من git: dad add --git https://…")
                    .help("إن كان لديكم مستودع خاص، فضع عنوانه في متغير البيئة DAD_REGISTRY"),
            ));
        };
        Registry::at(&url)
    }

    pub fn at(url: &str) -> Res<Registry> {
        let base = url.trim().trim_end_matches('/').to_owned();
        let secret = base
            .split_once("://")
            .is_some_and(|(_, r)| r.split('/').next().unwrap_or("").contains('@'));
        if secret || !(base.starts_with("https://") || local(&base)) {
            return Err(Box::new(
                error(
                    ErrorCode::FETCH_FAILED,
                    format!("عنوان المستودع لا يُقبل: «{}»", clean(&base)),
                )
                .help("يبدأ بـ https://، وليس فيه اسم مستخدم ولا كلمة سر"),
            ));
        }
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .https_only(!local(&base))
            .max_redirects(5)
            .timeout_global(Some(Duration::from_secs(60)))
            .user_agent(concat!("dad/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Ok(Registry {
            base,
            agent,
            seen: RefCell::default(),
        })
    }

    fn trouble(&self, why: impl std::fmt::Display) -> Diagnostic {
        error(
            ErrorCode::FETCH_FAILED,
            format!("تعذر الوصول إلى المستودع «{}»", self.base),
        )
        .note(format!("السبب: {}", clean(&why.to_string())))
        .help("تأكد من اتصالك. وما ثُبّت من قبل يعمل بلا اتصال")
    }

    /// `None` إن لم يوجد.
    fn get(&self, path: &str, most: u64) -> Res<Option<Vec<u8>>> {
        let url = format!("{}/{path}", self.base);
        let mut got = self
            .agent
            .get(&url)
            .call()
            .map_err(|e| Box::new(self.trouble(e)))?;
        match got.status().as_u16() {
            200 => {}
            404 | 410 => return Ok(None),
            n => return Err(Box::new(self.trouble(format!("رد الخادم بالرمز {n}")))),
        }
        let body = got.body_mut().with_config().limit(most).read_to_vec();
        body.map(Some).map_err(|e| {
            Box::new(match e {
                ureq::Error::BodyExceedsLimit(_) => too_big(),
                e => self.trouble(e),
            })
        })
    }

    fn garbled(&self, what: &str) -> Box<Diagnostic> {
        Box::new(self.trouble(format!("رد غير مفهوم: {what}")))
    }

    pub fn listing(&self, name: &str) -> Res<Rc<Listing>> {
        let key = name_key(name);
        if let Some(l) = self.seen.borrow().get(&key) {
            return Ok(l.clone());
        }
        let path = format!("index/{}.json", escaped(&key));
        let Some(bytes) = self.get(&path, MOST_IN_INDEX)? else {
            return Err(Box::new(
                error(
                    ErrorCode::PACKAGE_NOT_FOUND,
                    format!("لا توجد في المستودع حزمة باسم «{name}»"),
                )
                .note(format!("المستودع: {}", self.base))
                .help(format!("ابحث عنها: dad search {name}")),
            ));
        };
        let made = Rc::new(listing(&bytes, &key).map_err(|why| self.garbled(why))?);
        self.seen.borrow_mut().insert(key, made.clone());
        Ok(made)
    }

    pub fn download(&self, name: &str, version: &Version) -> Res<Vec<u8>> {
        let path = format!(
            "packages/{}/{}.zip",
            escaped(&name_key(name)),
            escaped(&version.to_string())
        );
        self.get(&path, MOST_BYTES as u64)?.ok_or_else(|| {
            Box::new(
                error(
                    ErrorCode::PACKAGE_NOT_FOUND,
                    format!("«{name} {version}» ليست في المستودع"),
                )
                .note(format!("المستودع: {}", self.base))
                .help("ربما تغيّر المستودع. جرّب: dad update"),
            )
        })
    }

    /// كل الحزم: الاسم، وآخر إصدار، والوصف. البحث نفسه على الجهاز، فيكفي المستودعَ ملف ثابت.
    pub fn names(&self) -> Res<Vec<(String, String, String)>> {
        let bytes = self.get("names.json", MOST_IN_INDEX)?.unwrap_or_default();
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| self.garbled("names.json"))?;
        let all = v["packages"]
            .as_array()
            .ok_or_else(|| self.garbled("names.json"))?;
        let text = |v: &Value| clean(v.as_str().unwrap_or(""));
        let all = all.iter().map(|p| {
            (
                text(&p["name"]),
                text(&p["version"]),
                text(&p["description"]),
            )
        });
        Ok(all.filter(|(n, _, _)| check_name(n).is_ok()).collect())
    }

    pub fn publish(&self, name: &str, version: &Version, zip: &[u8]) -> Res<()> {
        let url = format!(
            "{}/api/packages/{}/{}",
            self.base,
            escaped(&name_key(name)),
            escaped(&version.to_string())
        );
        let mut r = self
            .agent
            .put(&url)
            .header("content-type", "application/zip");
        // السر من البيئة وحدها: لا نحفظه ولا نطبعه. ولا يخرج إلا مشفراً أو إلى هذا الجهاز.
        if let Some(token) = dad_host::env::var("DAD_REGISTRY_TOKEN").filter(|t| !t.is_empty()) {
            r = r.header("authorization", format!("Bearer {token}"));
        }
        // إعادة التوجيه قد تحمل السر إلى مكان آخر.
        let r = r.config().max_redirects(0).build();
        let mut got = r.send(zip).map_err(|e| Box::new(self.trouble(e)))?;
        let status = got.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(());
        }
        let body = got.body_mut().with_config().limit(1 << 16).read_to_vec();
        let said = body
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["error"].as_str().map(clean));
        let d = error(
            ErrorCode::FETCH_FAILED,
            format!("المستودع لم يقبل «{name} {version}»"),
        );
        let d = match said {
            Some(why) => d.note(format!("قال المستودع: {why}")),
            None => d.note(format!("رد الخادم بالرمز {status}")),
        };
        Err(Box::new(match status {
            401 | 403 => d.help("النشر يحتاج رمزاً من المستودع في متغير البيئة DAD_REGISTRY_TOKEN"),
            409 => d.help("الإصدار المنشور لا يُستبدل. ارفع رقم الإصدار في ضاد.toml"),
            _ => d,
        }))
    }
}

/// `key` ما طلبناه: ملف باسم غيره لا يُقبل.
pub fn listing(bytes: &[u8], key: &str) -> Result<Listing, &'static str> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "ليس JSON")?;
    let name = v["name"].as_str().ok_or("بلا اسم")?;
    if check_name(name).is_err() || name_key(name) != key {
        return Err("اسم غير الذي طلبناه");
    }
    let wants = |v: &Value| v.as_str().and_then(|s| requirement(s).ok());
    let mut offers = vec![];
    for x in v["versions"].as_array().ok_or("بلا إصدارات")? {
        let version = x["version"]
            .as_str()
            .and_then(|s| version(s).ok())
            .ok_or("إصدار غير مفهوم")?;
        let mut deps = vec![];
        if let Some(all) = x["deps"].as_object() {
            for (name, req) in all {
                let req = wants(req).ok_or("شرط غير مفهوم")?;
                check_name(name).map_err(|_| "اسم لا يُقبل")?;
                deps.push((name.clone(), req));
            }
        }
        let dad = match &x["dad"] {
            Value::Null => None,
            v => Some(wants(v).ok_or("شرط غير مفهوم")?),
        };
        offers.push(Offer {
            version,
            hash: x["hash"].as_str().ok_or("بلا بصمة")?.to_owned(),
            deps,
            yanked: x["yanked"].as_bool().unwrap_or(false),
            dad,
        });
    }
    offers.sort_by(|a, b| a.version.cmp(&b.version));
    if offers.windows(2).any(|w| w[0].version == w[1].version) {
        return Err("إصدار مكرر");
    }
    Ok(Listing {
        name: name.to_owned(),
        offers,
    })
}

#[cfg(test)]
#[path = "../../dad_cli/tests/common/mutate.rs"]
mod mutate;

#[cfg(test)]
mod tests {
    use super::*;

    /// رد فاسد من المستودع: يُقبل بأسماء وإصدارات صالحة، أو يُرفض.
    #[test]
    fn damaged_listings() {
        let good = [
            r#"{"name":"أ","versions":[{"version":"1.0.0","hash":"x","deps":{"ب":"^1"}},{"version":"2.0.0-a.1","hash":"y","yanked":true,"dad":">=0.1"}]}"#,
        ];
        const PARTS: &[&str] = &[
            "\"", "{", "}", "[", "]", ":", ",", "null", "../", "-1", "\\u0000", "1.0.0", "*",
        ];
        for seed in 1..=3_000 {
            let input = super::mutate::text(
                &mut super::mutate::Dice(seed),
                &good.map(str::to_owned),
                PARTS,
            );
            if let Ok(l) = listing(input.as_bytes(), "ا") {
                let deps = l.offers.iter().flat_map(|o| &o.deps);
                assert!(
                    deps.clone().all(|(name, _)| check_name(name).is_ok()),
                    "{input}"
                );
                assert!(
                    l.offers.windows(2).all(|w| w[0].version < w[1].version),
                    "{input}"
                );
            }
        }
    }

    #[test]
    fn addresses() {
        for ok in [
            "https://a/b",
            "http://127.0.0.1:80",
            "http://localhost/",
            "http://[::1]:9",
        ] {
            assert!(Registry::at(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://a",
            "http://localhost.evil.com",
            "http://localhost@evil.com",
            "http://127.0.0.1:1@evil.com",
            "http://[::1]@evil.com",
            "https://u:p@a",
            "ftp://a",
            "",
        ] {
            assert!(Registry::at(bad).is_err(), "{bad}");
        }
        assert_eq!(escaped("نص/.."), "%D9%86%D8%B5%2F..");
    }

    #[test]
    fn odd_listings() {
        let good = r#"{"name":"أ","versions":[{"version":"1.0.0","hash":"x","deps":{"ب":"^1"}}]}"#;
        assert_eq!(
            listing(good.as_bytes(), "ا").unwrap().offers[0].deps.len(),
            1
        );
        for (from, to) in [
            ("\"أ\"", "\"ب\""),
            ("1.0.0", "x"),
            ("^1", "%%"),
            ("\"ب\"", "\"../ب\""),
            ("\"hash\"", "\"h\""),
            ("{\"name", "[\"name"),
        ] {
            let bad = good.replacen(from, to, 1);
            assert!(listing(bad.as_bytes(), "ا").is_err(), "{bad}");
        }
    }
}
