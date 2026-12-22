//! برامج عشوائية تعمل بالمحركين، ويجب أن يتطابق الناتج ورسالة الخطأ حرفاً بحرف.
//!
//! DAD_FUZZ عدد البرامج، وDAD_SEED بذرة أول برنامج. رسالة الفشل تذكر البذرة والبرنامج كله.

use dad_diagnostics::{render_all, Diagnostic, SimpleRenderer};
use dad_loader::{Loader, Shared};
use dad_runtime::{Engine, Runtime, Stop, NATIVE_MODULES};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

/// مولّد أعداد يعطي التسلسل نفسه للبذرة نفسها.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[self.below(all.len())]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Text,
    List,
    Bool,
}
use Kind::*;

const KINDS: [Kind; 4] = [Int, Text, List, Bool];
const ERRORS: [&str; 7] = [
    "خطأ",
    "خطأ_قيمة",
    "خطأ_نوع",
    "خطأ_فهرس",
    "خطأ_قسمة_على_صفر",
    "(خطأ_نوع، خطأ_بحث)",
    "خطأ_اسم",
];

struct Func {
    name: String,
    params: Vec<Kind>,
    /// اسم آخر معامل.
    last: String,
    /// آخر معامل له قيمة افتراضية.
    default: bool,
    result: Kind,
}

/// يكتب برنامجاً صحيح النحو، أغلب عملياته صحيحة الأنواع وبعضها لا.
struct Writer {
    dice: Dice,
    out: String,
    indent: usize,
    vars: Vec<(String, Kind)>,
    funcs: Vec<Func>,
    names: usize,
    loops: usize,
    /// داخل أي دالة نحن؟ ناتجها، وأول متغير لها.
    result: Option<(Kind, usize)>,
    /// كم سطراً بقي؟
    budget: usize,
}

impl Writer {
    fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "{}{text}", "    ".repeat(self.indent));
    }

    fn fresh(&mut self, prefix: &str) -> String {
        self.names += 1;
        format!("{prefix}{}", self.names)
    }

    fn var(&mut self, kind: Kind) -> Option<String> {
        let all: Vec<&String> = self
            .vars
            .iter()
            .filter(|v| v.1 == kind)
            .map(|v| &v.0)
            .collect();
        match all.len() {
            0 => None,
            n => Some(all[self.dice.below(n)].clone()),
        }
    }

    fn expr(&mut self, kind: Kind, depth: usize) -> String {
        // نوع آخر أحياناً، لنختبر رسائل الأخطاء.
        let kind = match self.dice.chance(2) {
            true => KINDS[self.dice.below(4)],
            false => kind,
        };
        if self.dice.chance(35) {
            if let Some(v) = self.var(kind) {
                return v;
            }
        }
        if depth == 0 {
            return self.leaf(kind);
        }
        let d = depth - 1;
        if self.dice.chance(8) {
            if let Some(call) = self.call(kind, d) {
                return call;
            }
        }
        if self.dice.chance(5) {
            let (a, c, b) = (self.expr(kind, d), self.expr(Bool, d), self.expr(kind, d));
            return format!("({a} إذا {c} وإلا {b})");
        }
        match kind {
            Int => match self.dice.below(12) {
                0..=4 => {
                    let op = self.dice.pick(&["+", "-", "+", "//", "%", "-"]);
                    format!("({} {op} {})", self.expr(Int, d), self.expr(Int, d))
                }
                // الضرب في ثابت صغير، حتى لا تكبر الأعداد داخل الحلقات بلا حد.
                5 => format!("({} * {})", self.expr(Int, d), self.leaf(Int)),
                6 => format!("-{}", self.expr(Int, 0)),
                7 => format!("طول({})", self.expr(List, d)),
                8 => format!("طول({})", self.expr(Text, d)),
                9 => format!("{}[{}]", self.expr(List, d), self.expr(Int, d)),
                10 => format!("مجموع({})", self.expr(List, d)),
                _ => format!("({} / {})", self.expr(Int, d), self.expr(Int, d)),
            },
            Text => match self.dice.below(6) {
                0 | 1 => format!("({} + {})", self.expr(Text, d), self.leaf(Text)),
                2 => format!("نص({})", self.any(d)),
                3 => format!("\"<{{{}}}>\"", {
                    let k = [Int, Bool][self.dice.below(2)];
                    self.expr(k, 0)
                }),
                4 => format!(
                    "{}[{}:{}]",
                    self.expr(Text, d),
                    self.expr(Int, 0),
                    self.expr(Int, 0)
                ),
                _ => self.leaf(Text),
            },
            List => match self.dice.below(7) {
                0 | 1 => {
                    let n = self.dice.below(4);
                    let items: Vec<String> = (0..n).map(|_| self.expr(Int, d)).collect();
                    format!("[{}]", items.join("، "))
                }
                2 => format!("({} + {})", self.expr(List, d), self.leaf(List)),
                3 => {
                    let step = self.dice.pick(&["", ":-١", ":٢", ":٠"]);
                    let (a, b) = (self.expr(Int, 0), self.expr(Int, 0));
                    format!("{}[{a}:{b}{step}]", self.expr(List, d))
                }
                4 => self.comprehension(d),
                5 => format!("رتب({})", self.expr(List, d)),
                _ => self.leaf(List),
            },
            Bool => match self.dice.below(7) {
                0..=2 => {
                    let k = KINDS[self.dice.below(3)];
                    let op = self.dice.pick(&["==", "!=", "<", ">", "<=", ">="]);
                    format!("({} {op} {})", self.expr(k, d), self.expr(k, d))
                }
                3 => format!(
                    "({} < {} <= {})",
                    self.expr(Int, d),
                    self.expr(Int, d),
                    self.expr(Int, d)
                ),
                4 => {
                    let op = self.dice.pick(&["و", "أو"]);
                    format!("({} {op} {})", self.expr(Bool, d), self.expr(Bool, d))
                }
                5 => format!("(ليس {})", self.expr(Bool, d)),
                _ => format!("({} في {})", self.expr(Int, d), self.expr(List, d)),
            },
        }
    }

    fn any(&mut self, depth: usize) -> String {
        let kind = KINDS[self.dice.below(4)];
        self.expr(kind, depth)
    }

    fn leaf(&mut self, kind: Kind) -> String {
        match kind {
            Int => match self.dice.below(12) {
                0 => "٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧".to_owned(),
                1 => "٢٫٥".to_owned(),
                _ => dad_span::eastern(self.dice.below(8)),
            },
            Text => self
                .dice
                .pick(&["\"\"", "\"ا\"", "\"باب\"", "\"نص طويل\""])
                .to_owned(),
            List => self
                .dice
                .pick(&["[]", "[١]", "[٣، ١، ٢]", "[٠، ٥]"])
                .to_owned(),
            Bool => self.dice.pick(&["صح", "خطأ"]).to_owned(),
        }
    }

    fn comprehension(&mut self, depth: usize) -> String {
        let over = self.expr(List, 0);
        let name = self.fresh("ع");
        self.vars.push((name.clone(), Int));
        let mut out = format!("[{} لكل {name} في {over}", self.expr(Int, depth));
        if self.dice.chance(40) {
            let _ = write!(out, " إذا {}", self.expr(Bool, depth));
        }
        self.vars.pop();
        out + "]"
    }

    fn call(&mut self, kind: Kind, depth: usize) -> Option<String> {
        let fits: Vec<usize> = (0..self.funcs.len())
            .filter(|i| self.funcs[*i].result == kind)
            .collect();
        if fits.is_empty() {
            return None;
        }
        let f = &self.funcs[fits[self.dice.below(fits.len())]];
        let (name, mut params) = (f.name.clone(), f.params.clone());
        let (last, default) = (f.last.clone(), f.default);
        if (default && self.dice.chance(50)) || self.dice.chance(2) {
            params.pop();
        }
        let named = default && params.len() == 2 && self.dice.chance(30);
        let mut args: Vec<String> = params.iter().map(|k| self.expr(*k, depth)).collect();
        if named {
            args[1] = format!("{last}={}", args[1]);
        } else if self.dice.chance(5) {
            return Some(format!("{name}(*[{}])", args.join("، ")));
        }
        Some(format!("{name}({})", args.join("، ")))
    }

    fn block(&mut self, fill: impl FnOnce(&mut Self)) {
        let (vars, funcs) = (self.vars.len(), self.funcs.len());
        self.indent += 1;
        fill(self);
        for _ in 0..1 + self.dice.below(3) {
            self.statement();
        }
        self.indent -= 1;
        self.vars.truncate(vars);
        self.funcs.truncate(funcs);
    }

    fn statement(&mut self) {
        if self.budget == 0 {
            let v = self.any(0);
            return self.line(&format!("اطبع({v})"));
        }
        self.budget -= 1;
        match self.dice.below(24) {
            0..=4 => {
                let kind = KINDS[self.dice.below(4)];
                let v = self.expr(kind, 3);
                let name = self.fresh("س");
                self.line(&format!("متغير {name} = {v}"));
                self.vars.push((name, kind));
            }
            5..=7 => {
                let (a, b) = (self.any(2), self.any(2));
                self.line(&format!("اطبع({a}، {b})"));
            }
            8..=10 => self.assign(),
            11 | 12 => {
                let c = self.expr(Bool, 2);
                self.line(&format!("إذا {c}"));
                self.block(|_| {});
                if self.dice.chance(50) {
                    self.line("وإلا");
                    self.block(|_| {});
                }
                self.line("انتهى");
            }
            13..=15 if self.loops < 2 => self.repeat(),
            16 | 17 if self.indent < 4 => self.function(),
            18 | 19 => self.attempt(),
            20 if self.dice.chance(15) => self.line("نظام.اجمع()"),
            20 => self.with(),
            21 if self.loops > 0 => {
                let word = self.dice.pick(&["توقف", "تابع"]);
                let c = self.expr(Bool, 1);
                self.line(&format!("إذا {c}"));
                self.line(&format!("    {word}"));
                self.line("انتهى");
            }
            22 => {
                let what = self.dice.pick(&ERRORS[..5]);
                let (c, text) = (self.expr(Bool, 1), self.expr(Text, 1));
                self.line(&format!("إذا {c}"));
                self.line(&format!("    ارفع {what}({text})"));
                self.line("انتهى");
            }
            23 => {
                if let Some((kind, _)) = self.result {
                    let (c, v) = (self.expr(Bool, 1), self.expr(kind, 2));
                    self.line(&format!("إذا {c}"));
                    self.line(&format!("    أرجع {v}"));
                    self.line("انتهى");
                }
            }
            _ => {
                let v = self.any(3);
                self.line(&format!("اطبع({v})"));
            }
        }
    }

    fn assign(&mut self) {
        let kind = KINDS[self.dice.below(4)];
        // ما قبل الدالة الحالية يحتاج «خارجي» أو «عام»، فلا نغيّره إلا بعد إعلانه.
        let first = self.result.map_or(0, |r| r.1);
        let own: Vec<String> = self.vars[first..]
            .iter()
            .filter(|v| v.1 == kind)
            .map(|v| v.0.clone())
            .collect();
        if own.is_empty() {
            return;
        }
        let name = &own[self.dice.below(own.len())];
        let v = self.expr(kind, 2);
        match (kind, self.dice.below(4)) {
            (Int, 0) => self.line(&format!("{name} += {v}")),
            (List, 0) => {
                let v = self.leaf(List);
                self.line(&format!("{name} += {v}"));
            }
            (List, 1) => {
                let (i, v) = (self.expr(Int, 1), self.expr(Int, 2));
                self.line(&format!("{name}[{i}] = {v}"));
            }
            (List, 2) => {
                let v = self.expr(Int, 2);
                self.line(&format!("{name}.أضف({v})"));
            }
            _ => self.line(&format!("{name} = {v}")),
        }
    }

    fn repeat(&mut self) {
        self.loops += 1;
        if self.dice.chance(70) {
            let over = match self.dice.chance(60) {
                true => format!("مدى({})", self.leaf(Int)),
                false => self.expr(List, 1),
            }
            .replace("٩٢٢٣٣٧٢٠٣٦٨٥٤٧٧٥٨٠٧", "٤");
            let name = self.fresh("ل");
            self.line(&format!("لكل {name} في {over}"));
            // ينمو ما نمر عليه لو سمحنا بتغييره بلا قيد، لكن اللغة تمنع ذلك.
            self.block(|w| w.vars.push((name, Int)));
        } else {
            let name = self.fresh("ط");
            self.line(&format!("متغير {name} = ٠"));
            self.line(&format!("طالما {name} < ٤"));
            self.block(|w| w.line(&format!("{name} += ١")));
        }
        self.line("انتهى");
        self.loops -= 1;
    }

    fn function(&mut self) {
        let name = self.fresh("د");
        let params: Vec<Kind> = (0..self.dice.below(3))
            .map(|_| KINDS[self.dice.below(4)])
            .collect();
        let default = !params.is_empty() && self.dice.chance(40);
        let result = KINDS[self.dice.below(4)];
        let mut shown: Vec<String> = params.iter().map(|_| self.fresh("م")).collect();
        let last_name = shown.last().cloned().unwrap_or_default();
        let all: Vec<(String, Kind)> = shown.iter().cloned().zip(params.clone()).collect();
        if let (true, Some(last), Some(kind)) = (default, shown.last_mut(), params.last()) {
            let v = self.expr(*kind, 1);
            let _ = write!(last, " = {v}");
        }
        self.line(&format!("دالة {name}({})", shown.join("، ")));
        let first = self.vars.len();
        // «خارجي» لمتغير دالة محيطة، و«عام» لمتغير الوحدة.
        let outer = self.result.map_or(first, |r| r.1);
        // ما أعلنته الدالة المحيطة «عام» مكرر في القائمة، وليس من متغيراتها.
        let own = self.vars[outer.min(first)..]
            .iter()
            .find(|v| self.vars[..outer.min(first)].iter().all(|o| o.0 != v.0));
        let (word, from) = match own {
            Some(v) if self.result.is_some() => ("خارجي", Some(v.clone())),
            _ if self.result.is_none() && self.indent == 0 => ("عام", self.vars.first().cloned()),
            _ => ("", None),
        };
        let saved = (self.result, self.loops);
        (self.result, self.loops) = (Some((result, first)), 0);
        self.block(|w| {
            if let (Some(v), true) = (from, w.dice.chance(60)) {
                w.line(&format!("{word} {}", v.0));
                w.vars.push(v);
            }
            w.vars.extend(all);
        });
        self.indent += 1;
        let v = self.expr(result, 2);
        self.line(&format!("أرجع {v}"));
        self.indent -= 1;
        (self.result, self.loops) = saved;
        self.line("انتهى");
        self.funcs.push(Func {
            name,
            params,
            last: last_name,
            default,
            result,
        });
    }

    fn with(&mut self) {
        let (v, swallow) = (self.expr(Int, 2), self.expr(Bool, 1));
        let name = self.fresh("و");
        self.line(&format!("مع مورد({v}، {swallow}) باسم {name}"));
        self.block(|w| w.vars.push((name, Int)));
        self.line("انتهى");
    }

    fn attempt(&mut self) {
        self.line("حاول");
        self.block(|_| {});
        let catch = self.dice.chance(80);
        if catch {
            let what = self.dice.pick(&ERRORS);
            let name = self.fresh("خ");
            self.line(&format!("التقط {what} باسم {name}"));
            self.block(|w| {
                w.line(&format!("اطبع({name}، نوع({name})، {name}.السياق)"));
                if w.dice.chance(15) {
                    w.line("ارفع");
                }
            });
        }
        if !catch || self.dice.chance(40) {
            self.line("أخيراً");
            self.block(|_| {});
        }
        self.line("انتهى");
    }
}

/// مورد يعرض ما يحدث له. الشيفرة نفسها في كل برنامج.
const HEADER: &str = r#"استورد نظام
صنف مورد
    دالة بناء(ذات، قيمة، يبتلع)
        ذات.قيمة = قيمة
        ذات.يبتلع = يبتلع
    انتهى
    دالة دخول(ذات)
        أرجع ذات.قيمة
    انتهى
    دالة خروج(ذات، النوع، الخطأ، الأثر)
        اطبع("خروج"، النوع، الخطأ، الأثر)
        إذا ذات.قيمة == ٣
            ارفع خطأ_نظام("من خروج")
        انتهى
        أرجع ذات.يبتلع
    انتهى
انتهى
"#;

fn program(seed: u64) -> String {
    let mut w = Writer {
        dice: Dice(seed),
        out: HEADER.to_owned(),
        indent: 0,
        vars: vec![],
        funcs: vec![],
        names: 0,
        loops: 0,
        result: None,
        budget: 40,
    };
    for _ in 0..12 {
        w.statement();
    }
    for (name, _) in w.vars.clone() {
        w.line(&format!("اطبع({name})"));
    }
    w.out
}

/// ما يطبعه البرنامج، ثم رسالة خطئه. None إن رفضه الفحص قبل التشغيل.
fn run(src: &str, engine: &'static dyn Engine) -> Option<String> {
    #[derive(Clone, Default)]
    struct Out(Rc<RefCell<Vec<u8>>>);
    impl std::io::Write for Out {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let out = Out::default();
    let mut rt = Runtime::new(
        Box::new(out.clone()),
        Box::new(|_| Ok(0)),
        Default::default(),
        vec![],
        engine,
    );
    rt.max_calls = 100;
    let mut loader = Loader::new(rt.builtin_ids(), NATIVE_MODULES);
    let file = rt.sm.add("برنامج", src);
    let mut shared = Shared {
        sm: &mut rt.sm,
        names: &mut rt.names,
    };
    let loaded = loader.load(&mut shared, file, None);
    if loaded.diags.iter().any(Diagnostic::is_error) {
        if std::env::var_os("DAD_FUZZ_SHOW").is_some() {
            eprintln!(
                "{}",
                render_all(&loaded.diags, &rt.sm, &SimpleRenderer, false)
            );
        }
        return None;
    }
    rt.take_modules(&loader.modules);
    let message = match rt.run(loaded.id) {
        Ok(()) => String::new(),
        Err(Stop::Error(d)) => {
            // السلسلة والسياق لا يظهران في الشكل المختصر.
            render_all(&[*d.clone()], &rt.sm, &SimpleRenderer, false) + &format!("{d:?}")
        }
        Err(_) => "توقف".to_owned(),
    };
    let printed = String::from_utf8_lossy(&out.0.borrow()).into_owned();
    Some(printed + "\n--- الخطأ ---\n" + &message)
}

/// يطبع البرنامج إن انهار المترجم أو أحد المحركين.
struct Running(u64, String);

impl Drop for Running {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("البذرة {}\n{}", self.0, self.1);
        }
    }
}

fn number(name: &str, default: u64) -> u64 {
    let v = std::env::var(name).ok();
    v.and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
fn random_programs_agree() {
    // نسخة الفحص بطيئة، والعدد الكامل في نسخة الإصدار.
    let usual = if cfg!(debug_assertions) {
        1_500
    } else {
        10_000
    };
    let (count, first) = (number("DAD_FUZZ", usual), number("DAD_SEED", 1));
    let work = move || {
        let (mut ran, mut failed) = (0, 0);
        for seed in first..first + count {
            let src = program(seed);
            let now = Running(seed, src);
            let tree = run(&now.1, &dad_interp::TreeEngine);
            let vm = run(&now.1, &dad_vm::VmEngine);
            assert!(
                tree == vm,
                "=== الشجري ===\n{}\n=== الآلة ===\n{}",
                tree.unwrap_or_default(),
                vm.unwrap_or_default()
            );
            ran += u64::from(tree.is_some());
            failed += u64::from(tree.is_some_and(|t| !t.ends_with("---\n")));
        }
        println!("عمل {ran} من {count} برنامج، وانتهى {failed} منها بخطأ");
        assert!(
            ran * 10 >= count * 9,
            "أغلب البرامج مرفوضة: {ran} من {count}"
        );
    };
    let worker = std::thread::Builder::new()
        .stack_size(dad_runtime::STACK_SIZE)
        .spawn(work);
    if let Err(e) = worker.expect("تعذر إنشاء خيط").join() {
        std::panic::resume_unwind(e);
    }
}
