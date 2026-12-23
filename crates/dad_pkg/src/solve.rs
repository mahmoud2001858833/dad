//! اختيار الإصدارات بخوارزمية PubGrub: إصدار واحد لكل حزمة في المشروع كله، أو شرح لماذا لا يوجد.
//!
//! إصداران لحزمة واحدة ممنوعان: صنف من أحدهما لا يساوي صنفاً من الآخر، ولا أحد يفهم الخطأ الناتج.

use crate::registry::Offer;
use crate::{error, Res};
use dad_diagnostics::{Diagnostic, ErrorCode};
use dad_project::{Version, VersionReq};
use pubgrub::{
    Dependencies, DependencyProvider, DerivationTree, External, PackageResolutionStatistics,
    PubGrubError, Ranges,
};
use semver::{Comparator, Op, Prerelease};
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::rc::Rc;

type Range = Ranges<Version>;

/// أكثر الخطوات قبل أن نقول إن المسألة أعقد من اللازم.
const MOST_STEPS: usize = 200_000;
const ROOT: &str = "";

/// حزمة يمكن اختيارها: اسمها كما يُعرض، وإصداراتها من الأقدم.
#[derive(Debug, Clone)]
pub struct Known {
    pub name: String,
    pub offers: Vec<Offer>,
    /// من مجلد أو git: ما فيه هو ما سنأخذه، فالرقم لا يُختار.
    pub fixed: bool,
}

pub struct Question<'a> {
    /// مفتاح الحزمة ← ما نعرفه عنها. يُسأل مرة لكل حزمة.
    pub look: &'a dyn Fn(&str) -> Res<Known>,
    /// ما يطلبه المشروع نفسه: المفتاح، والشرط.
    pub wants: Vec<(String, VersionReq)>,
    /// ما في القفل الآن، ونبقيه ما أمكن.
    pub keep: BTreeMap<String, Version>,
    pub key: fn(&str) -> String,
    pub dad: Version,
}

pub enum Failure {
    /// خطأ في الوصول إلى حزمة، لا في الإصدارات.
    Other(Box<Diagnostic>),
    Conflict(Conflict),
}

pub struct Conflict {
    /// جمل بالترتيب: من يحتاج ماذا.
    pub reasons: Vec<String>,
    /// أول اعتمادية للمشروع لها يد في التعارض.
    pub culprit: Option<String>,
    pub help: Option<String>,
}

#[derive(Debug)]
struct Failed(Box<Diagnostic>);

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.message)
    }
}

impl std::error::Error for Failed {}

struct Provider<'a> {
    q: &'a Question<'a>,
    seen: RefCell<BTreeMap<String, Rc<Known>>>,
    steps: Cell<usize>,
}

/// أصغر من كل إصدار تجريبي للرقم نفسه.
fn floor(major: u64, minor: u64, patch: u64) -> Version {
    let mut v = Version::new(major, minor, patch);
    v.pre = Prerelease::new("0").unwrap_or(Prerelease::EMPTY);
    v
}

fn one(c: &Comparator) -> Range {
    let (a, b, p) = (c.major, c.minor.unwrap_or(0), c.patch.unwrap_or(0));
    let mut from = Version::new(a, b, p);
    from.pre = c.pre.clone();
    // أول ما بعد كل ما يبدأ بما كُتب: «1.2» بعدها 1.3.0.
    let after = match (c.minor, c.patch) {
        (None, _) => floor(a.saturating_add(1), 0, 0),
        (_, None) => floor(a, b.saturating_add(1), 0),
        _ => floor(a, b, p.saturating_add(1)),
    };
    let whole = c.patch.is_some();
    match c.op {
        Op::Exact | Op::Wildcard if whole => Range::singleton(from),
        Op::Exact | Op::Wildcard => Range::between(from, after),
        Op::Greater if whole => Range::strictly_higher_than(from),
        Op::Greater => Range::higher_than(Version::new(after.major, after.minor, after.patch)),
        Op::GreaterEq => Range::higher_than(from),
        Op::Less if c.pre.is_empty() => Range::strictly_lower_than(floor(a, b, p)),
        Op::Less => Range::strictly_lower_than(from),
        Op::LessEq if whole => Range::lower_than(from),
        Op::LessEq => Range::strictly_lower_than(after),
        Op::Tilde => match c.minor {
            Some(_) => Range::between(from, floor(a, b.saturating_add(1), 0)),
            None => Range::between(from, after),
        },
        // ^: ما بعد أول رقم ليس صفراً يجوز أن يتغير.
        _ => Range::between(
            from,
            match (a, c.minor, c.patch) {
                (0, Some(0), Some(_)) => floor(0, 0, p.saturating_add(1)),
                (0, Some(_), _) => floor(0, b.saturating_add(1), 0),
                _ => floor(a.saturating_add(1), 0, 0),
            },
        ),
    }
}

pub fn range(req: &VersionReq) -> Range {
    req.comparators
        .iter()
        .fold(Range::full(), |r, c| r.intersection(&one(c)))
}

impl Provider<'_> {
    fn known(&self, key: &str) -> Result<Rc<Known>, Failed> {
        if let Some(k) = self.seen.borrow().get(key) {
            return Ok(k.clone());
        }
        let k = Rc::new((self.q.look)(key).map_err(Failed)?);
        self.seen.borrow_mut().insert(key.to_owned(), k.clone());
        Ok(k)
    }

    fn name(&self, key: &str) -> String {
        let seen = self.seen.borrow();
        seen.get(key)
            .map_or_else(|| key.to_owned(), |k| k.name.clone())
    }

    /// ما طلبه هذا الإصدار من تلك الحزمة، كما كُتب.
    fn text(&self, offer: &Offer, dep: &str) -> Option<String> {
        let found = offer.deps.iter().find(|(n, _)| (self.q.key)(n) == dep);
        found.map(|(_, r)| r.to_string())
    }
}

impl DependencyProvider for Provider<'_> {
    type P = String;
    type V = Version;
    type VS = Range;
    type Priority = (bool, Reverse<usize>);
    type M = String;
    type Err = Failed;

    fn prioritize(&self, p: &String, r: &Range, _: &PackageResolutionStatistics) -> Self::Priority {
        // الأقل خيارات أولاً، فيظهر التعارض باكراً.
        let count = self.known(p).map_or(0, |k| {
            k.offers.iter().filter(|o| r.contains(&o.version)).count()
        });
        (p == ROOT, Reverse(count))
    }

    fn choose_version(&self, p: &String, r: &Range) -> Result<Option<Version>, Failed> {
        if p == ROOT {
            return Ok(Some(Version::new(0, 0, 0)));
        }
        let known = self.known(p)?;
        let kept = self.q.keep.get(p);
        let fits: Vec<&Offer> = known
            .offers
            .iter()
            .filter(|o| r.contains(&o.version) && (!o.yanked || kept == Some(&o.version)))
            .collect();
        if let Some(v) = kept.filter(|v| fits.iter().any(|o| o.version == **v)) {
            return Ok(Some(v.clone()));
        }
        // التجريبي لا يُختار ما دام غيره موجوداً.
        let stable = fits.iter().rev().find(|o| o.version.pre.is_empty());
        Ok(stable.or(fits.last()).map(|o| o.version.clone()))
    }

    fn get_dependencies(
        &self,
        p: &String,
        v: &Version,
    ) -> Result<Dependencies<String, Range, String>, Failed> {
        let deps = if p == ROOT {
            self.q.wants.clone()
        } else {
            let known = self.known(p)?;
            let Some(offer) = known.offers.iter().find(|o| o.version == *v) else {
                return Ok(Dependencies::Unavailable("غير موجود".into()));
            };
            if let Some(dad) = offer
                .dad
                .as_ref()
                .filter(|r| !range(r).contains(&self.q.dad))
            {
                return Ok(Dependencies::Unavailable(format!("يحتاج ضاد {dad}")));
            }
            let deps = offer.deps.iter();
            deps.map(|(n, r)| ((self.q.key)(n), r.clone())).collect()
        };
        let mut out: BTreeMap<String, Range> = BTreeMap::new();
        for (key, req) in deps {
            let r = range(&req);
            let r = out.get(&key).map_or(r.clone(), |x| x.intersection(&r));
            out.insert(key, r);
        }
        Ok(Dependencies::Available(out.into_iter().collect()))
    }

    fn should_cancel(&self) -> Result<(), Failed> {
        self.steps.set(self.steps.get() + 1);
        if self.steps.get() < MOST_STEPS {
            return Ok(());
        }
        Err(Failed(Box::new(
            error(
                ErrorCode::VERSION_CONFLICT,
                "اعتماديات المشروع متشابكة أكثر من أن نجد لها حلاً",
            )
            .help("حدد إصدارات أدق لبعضها في ضاد.toml"),
        )))
    }
}

/// المفتاح ← الإصدار، بلا المشروع نفسه.
pub fn solve(q: &Question<'_>) -> Result<BTreeMap<String, Version>, Failure> {
    let made = attempt(q);
    let Err(Failure::Conflict(mut c)) = made else {
        return made;
    };
    c.help = advice(q);
    Err(Failure::Conflict(c))
}

fn attempt(q: &Question<'_>) -> Result<BTreeMap<String, Version>, Failure> {
    let provider = Provider {
        q,
        seen: RefCell::default(),
        steps: Cell::new(0),
    };
    match pubgrub::resolve(&provider, ROOT.to_owned(), Version::new(0, 0, 0)) {
        Ok(all) => Ok(all.into_iter().filter(|(k, _)| k != ROOT).collect()),
        Err(PubGrubError::NoSolution(e)) => Err(Failure::Conflict(explain(&provider, &e))),
        Err(
            PubGrubError::ErrorRetrievingDependencies { source, .. }
            | PubGrubError::ErrorChoosingVersion { source, .. }
            | PubGrubError::ErrorInShouldCancel(source),
        ) => Err(Failure::Other(source.0)),
    }
}

/// نجرب أن نترك شرطاً واحداً من شروط المشروع. إن وُجد حل فهو نصيحة صادقة لأننا جربناها.
fn advice(q: &Question<'_>) -> Option<String> {
    for i in 0..q.wants.len() {
        let mut wants = q.wants.clone();
        let old = std::mem::replace(&mut wants[i].1, VersionReq::STAR);
        if old == VersionReq::STAR {
            continue;
        }
        let looser = Question {
            wants,
            keep: BTreeMap::new(),
            look: q.look,
            key: q.key,
            dad: q.dad.clone(),
        };
        if let Ok(all) = attempt(&looser) {
            let key = &q.wants[i].0;
            let v = all.get(key)?;
            let name = (q.look)(key).ok()?.name;
            return Some(format!(
                "جرّب «{name}» بالشرط \"^{v}\" بدل \"{old}\"، فإصدارها {v} يناسب البقية"
            ));
        }
    }
    None
}

/// أوراق الشجرة هي الحقائق: من يحتاج ماذا، وما لا يوجد. نذكر كل حقيقة مرة، من المشروع نزولاً.
fn explain(p: &Provider<'_>, e: &DerivationTree<String, Range, String>) -> Conflict {
    let mut leaves = vec![];
    let mut open = vec![e];
    while let Some(t) = open.pop() {
        match t {
            DerivationTree::External(x) => leaves.push(x),
            DerivationTree::Derived(d) => open.extend([&*d.cause2, &*d.cause1]),
        }
    }
    let (mut own, mut others, mut ends) = (vec![], vec![], vec![]);
    // «الموجود من س» تفيد حين لا يصلح منها شيء، لا حين نذكر ما يطلبه إصدارها المناسب.
    let told: Vec<&String> = leaves
        .iter()
        .filter_map(|x| match x {
            External::FromDependencyOf(from, ..) => Some(from),
            _ => None,
        })
        .collect();
    let mut culprit = None;
    let say = |to: &mut Vec<String>, line: String| {
        if !to.contains(&line) {
            to.push(line);
        }
    };
    for x in &leaves {
        match x {
            External::FromDependencyOf(from, _, dep, _) if from == ROOT => {
                let req = p.q.wants.iter().find(|(k, _)| k == dep);
                let req = req.map_or(String::new(), |(_, r)| r.to_string());
                culprit.get_or_insert(dep.clone());
                say(
                    &mut own,
                    format!("مشروعك يحتاج «{}» بالشرط {req}", p.name(dep)),
                );
            }
            External::FromDependencyOf(from, versions, dep, _) => {
                let Ok(known) = p.known(from) else { continue };
                let who: Vec<&Offer> = known
                    .offers
                    .iter()
                    .filter(|o| versions.contains(&o.version))
                    .collect();
                // إصدارات متتالية تطلب الشيء نفسه جملة واحدة.
                let mut i = 0;
                while i < who.len() {
                    let text = p.text(who[i], dep);
                    let run = who[i..]
                        .iter()
                        .take_while(|o| p.text(o, dep) == text)
                        .count();
                    if let Some(text) = text {
                        let which = match run {
                            1 => who[i].version.to_string(),
                            _ => format!("من {} إلى {}", who[i].version, who[i + run - 1].version),
                        };
                        say(
                            &mut others,
                            format!(
                                "«{}» {which} يحتاج «{}» بالشرط {text}",
                                known.name,
                                p.name(dep)
                            ),
                        );
                    }
                    i += run;
                }
            }
            External::NoVersions(name, _) if !told.contains(&name) => {
                let Ok(known) = p.known(name) else { continue };
                let open = known.offers.iter().filter(|o| !o.yanked);
                let all: Vec<String> = open.rev().take(6).map(|o| o.version.to_string()).collect();
                let line = match (known.fixed, all.is_empty()) {
                    (true, _) => format!("الموجود من «{}» هو {}", known.name, all.join("")),
                    (_, true) => format!("«{}» ليس لها إصدار منشور", known.name),
                    _ => format!("الموجود من «{}»: {}", known.name, all.join("، ")),
                };
                say(&mut ends, line);
            }
            External::Custom(name, versions, why) => {
                let Ok(known) = p.known(name) else { continue };
                let which = known.offers.iter().find(|o| versions.contains(&o.version));
                let which = which.map_or(String::new(), |o| o.version.to_string());
                say(
                    &mut others,
                    format!("«{}» {which} {why}، وهذه ضاد {}", known.name, p.q.dad),
                );
            }
            External::NoVersions(..) | External::NotRoot(..) => {}
        }
    }
    let reasons = own.into_iter().chain(others).chain(ends).collect();
    Conflict {
        reasons,
        culprit,
        help: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dad_project::{name_key, requirement};

    /// «ب 1.0.0: ن ^1; ج *» سطر لكل إصدار.
    fn ask(world: &str, wants: &[(&str, &str)], keep: &[(&str, &str)]) -> Result<String, Conflict> {
        let mut all: BTreeMap<String, Known> = BTreeMap::new();
        for line in world.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (head, deps) = line.split_once(':').unwrap_or((line, ""));
            let mut head = head.split(' ');
            let (name, v) = (head.next().unwrap(), head.next().unwrap());
            let flags: Vec<_> = head.collect();
            let deps = deps.split(';').map(str::trim).filter(|d| !d.is_empty());
            let known = all.entry(name_key(name)).or_insert_with(|| Known {
                name: name.into(),
                offers: vec![],
                fixed: flags.contains(&"ثابت"),
            });
            known.offers.push(Offer {
                version: Version::parse(v).unwrap(),
                hash: String::new(),
                deps: deps
                    .map(|d| d.split_once(' ').unwrap())
                    .map(|(n, r)| (n.into(), requirement(r).unwrap()))
                    .collect(),
                yanked: flags.contains(&"مسحوب"),
                dad: flags.contains(&"جديد").then(|| requirement(">=9").unwrap()),
            });
        }
        let look = |key: &str| {
            all.get(key)
                .cloned()
                .ok_or_else(|| Box::new(error(ErrorCode::PACKAGE_NOT_FOUND, format!("لا {key}"))))
        };
        let q = Question {
            look: &look,
            wants: wants
                .iter()
                .map(|(n, r)| (name_key(n), requirement(r).unwrap()))
                .collect(),
            keep: keep
                .iter()
                .map(|(n, v)| (name_key(n), Version::parse(v).unwrap()))
                .collect(),
            key: name_key,
            dad: Version::new(0, 1, 0),
        };
        match solve(&q) {
            Ok(all) => Ok(all.iter().map(|(k, v)| format!("{k}={v} ")).collect()),
            Err(Failure::Conflict(c)) => Err(c),
            Err(Failure::Other(d)) => panic!("{}", d.message),
        }
    }

    #[track_caller]
    fn gives(world: &str, wants: &[(&str, &str)], keep: &[(&str, &str)], expected: &str) {
        match ask(world, wants, keep) {
            Ok(got) => assert_eq!(got.trim(), expected),
            Err(c) => panic!("{}", c.reasons.join("\n")),
        }
    }

    const MANY: &str = "ن 1.0.0\nن 1.4.0\nن 2.0.0\nن 2.3.0\nن 3.0.0-beta.1";

    #[test]
    fn newest_that_fits() {
        gives(MANY, &[("ن", "^1")], &[], "ن=1.4.0");
        gives(MANY, &[("ن", "*")], &[], "ن=2.3.0");
        gives(MANY, &[("ن", ">=1, <2.3")], &[], "ن=2.0.0");
        gives(MANY, &[("ن", ">=3.0.0-alpha")], &[], "ن=3.0.0-beta.1");
        gives(MANY, &[], &[], "");
    }

    #[test]
    fn the_lock_is_kept_when_it_still_fits() {
        gives(MANY, &[("ن", "^2")], &[("ن", "2.0.0")], "ن=2.0.0");
        gives(MANY, &[("ن", "^2")], &[("ن", "1.0.0")], "ن=2.3.0");
        let pulled = "ن 1.0.0\nن 1.1.0 مسحوب";
        gives(pulled, &[("ن", "^1")], &[], "ن=1.0.0");
        gives(pulled, &[("ن", "^1")], &[("ن", "1.1.0")], "ن=1.1.0");
    }

    #[test]
    fn older_version_solves_a_conflict() {
        let world = "أ 1.0.0: ن ^1\nأ 1.1.0: ن ^2\nب 1.0.0: ن ^1\nن 1.0.0\nن 2.0.0";
        gives(
            world,
            &[("أ", "^1"), ("ب", "^1")],
            &[],
            "ا=1.0.0 ب=1.0.0 ن=1.0.0",
        );
        // حزمتان تحتاج كل منهما الأخرى.
        let ring = "أ 1.0.0: ب ^1\nب 1.0.0: أ ^1";
        gives(ring, &[("أ", "*")], &[], "ا=1.0.0 ب=1.0.0");
        // اسمان متشابهان حزمة واحدة.
        gives(
            "مكتبة 1.0.0\nأ 1.0.0: مكتبه ^1",
            &[("أ", "*"), ("مكتبة", "*")],
            &[],
            "ا=1.0.0 مكتبه=1.0.0",
        );
        gives("أ 1.0.0\nأ 1.1.0 جديد", &[("أ", "*")], &[], "ا=1.0.0");
    }

    #[test]
    fn conflicts_are_explained() {
        let world = "تحليل 1.0.0: نصوص_عربية ^2.0\nعروض 1.5.0: نصوص_عربية ^1.0\nعروض 2.0.0: نصوص_عربية ^2.0\nنصوص_عربية 1.0.0\nنصوص_عربية 2.0.0";
        let c = ask(world, &[("تحليل", "^1"), ("عروض", "^1")], &[]).unwrap_err();
        assert_eq!(
            c.reasons,
            [
                "مشروعك يحتاج «تحليل» بالشرط ^1",
                "مشروعك يحتاج «عروض» بالشرط ^1",
                "«تحليل» 1.0.0 يحتاج «نصوص_عربية» بالشرط ^2.0",
                "«عروض» 1.5.0 يحتاج «نصوص_عربية» بالشرط ^1.0",
            ],
        );
        let help = c.help.unwrap();
        assert!(help.contains("«عروض» بالشرط \"^2.0.0\""), "{help}");

        let c = ask(MANY, &[("ن", "^7")], &[]).unwrap_err();
        assert_eq!(
            c.reasons[1],
            "الموجود من «ن»: 3.0.0-beta.1، 2.3.0، 2.0.0، 1.4.0، 1.0.0"
        );
        assert!(c.help.unwrap().contains("^2.3.0"));

        let fixed = "أ 0.3.0 ثابت\nب 1.0.0: أ ^1";
        let c = ask(fixed, &[("أ", "*"), ("ب", "*")], &[]).unwrap_err();
        assert!(
            c.reasons.contains(&"الموجود من «أ» هو 0.3.0".to_owned()),
            "{:?}",
            c.reasons
        );

        let c = ask("أ 1.0.0 جديد", &[("أ", "*")], &[]).unwrap_err();
        assert!(
            c.reasons[1].contains("يحتاج ضاد >=9، وهذه ضاد 0.1.0"),
            "{:?}",
            c.reasons
        );
    }

    /// نطاقاتنا تعطي ما تعطيه مكتبة semver، لكل إصدار غير تجريبي.
    #[test]
    fn ranges_agree_with_semver() {
        let ops = ["", "^", "~", "=", ">", ">=", "<", "<="];
        let numbers = [
            "0", "1", "0.0", "0.2", "1.0", "2.1", "0.0.0", "0.0.2", "0.2.1", "1.0.0", "2.1.3",
        ];
        let mut reqs: Vec<String> = ops
            .iter()
            .flat_map(|o| numbers.iter().map(move |n| format!("{o}{n}")))
            .collect();
        reqs.extend(["*", "1.*", "1.2.*", ">=1.0, <2.1", ">0.1, ^0.2"].map(str::to_owned));
        let mut checked = 0;
        for text in &reqs {
            let req = requirement(text).unwrap();
            let r = range(&req);
            for n in 0..64 {
                let v = Version::new(n / 16, n / 4 % 4, n % 4);
                assert_eq!(r.contains(&v), req.matches(&v), "{text} {v}");
                checked += 1;
            }
            assert!(!range(&requirement("^1").unwrap())
                .contains(&Version::parse("2.0.0-beta").unwrap()));
        }
        assert!(checked > 5000);
    }
}
