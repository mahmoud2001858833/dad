//! التحليل التزايدي: ما الذي يُعاد حسابه بعد كل تعديل.

use dad_ast::ModuleId;
use dad_lsp::db::{Counts, Db};
use std::path::{Path, PathBuf};

const BASE: &str = "دالة ضاعف(س: صحيح) -> صحيح\n    أرجع س * ٢\nانتهى\nصنف قط\n    دالة بناء(ذات)\n        ذات.عمر = ١\n    انتهى\nانتهى\n";
const MIDDLE: &str = "من أساس استورد ضاعف، قط\nدالة ثلاثة(س: صحيح) -> صحيح\n    أرجع ضاعف(س) + س\nانتهى\nدالة جديد() -> قط\n    أرجع قط()\nانتهى\n";
const TOP: &str = "من وسط استورد ثلاثة، جديد\nاطبع(ثلاثة(٢)، جديد().عمر)\n";

struct Project {
    db: Db,
    dir: PathBuf,
    /// أساس، ثم وسط يستورده، ثم أعلى يستورد وسط، ثم وحيد.
    ids: Vec<ModuleId>,
}

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("dad-inc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("مجلد");
        let files = [
            ("أساس", BASE),
            ("وسط", MIDDLE),
            ("أعلى", TOP),
            ("وحيد", "اطبع(١)\n"),
        ];
        let mut db = Db::new();
        for (f, src) in files {
            std::fs::write(dir.join(format!("{f}.dad")), src).expect("ملف");
        }
        let ids = files.map(|(f, src)| {
            let path = dir.join(format!("{f}.dad"));
            db.set(Some(&path), None, src.to_owned())
        });
        let mut p = Project {
            db,
            dir,
            ids: ids.to_vec(),
        };
        assert_eq!(p.problems(), [0, 0, 0, 0]);
        p
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.dad"))
    }

    fn problems(&mut self) -> Vec<usize> {
        let ids = self.ids.clone();
        ids.iter()
            .map(|id| self.db.diagnostics(*id).len())
            .collect()
    }

    /// يغير ملفاً، ويرجع عدد الأخطاء في كل ملف وما أُعيد حسابه.
    fn edit(&mut self, name: &str, text: &str) -> (Vec<usize>, Counts) {
        let path = self.path(name);
        self.db.counts = Counts::default();
        self.db.set(Some(&path), None, text.to_owned());
        (self.problems(), self.db.counts)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn counts(analyzed: usize, typed: usize) -> Counts {
    Counts { analyzed, typed }
}

#[test]
fn a_function_body_touches_one_file() {
    let mut p = Project::new("body");
    let new = BASE.replace("س * ٢", "س + س");
    assert_eq!(p.edit("أساس", &new), (vec![0; 4], counts(1, 1)));
    // أسطر زائدة تزيح كل شيء، ولا تغير ما يراه غيره.
    let new = format!("# تعليق\n\n{BASE}");
    assert_eq!(p.edit("أساس", &new), (vec![0; 4], counts(1, 1)));
    // النص نفسه لا يعيد شيئاً.
    assert_eq!(p.edit("أساس", &new), (vec![0; 4], counts(0, 0)));
}

#[test]
fn a_signature_rechecks_types_but_not_names() {
    let mut p = Project::new("signature");
    let new = BASE
        .replace("ضاعف(س: صحيح)", "ضاعف(س: نص)")
        .replace("أرجع س * ٢", "أرجع طول(س)");
    // وسط يعطيها عدداً، فصار فيه خطأ. وأعلى يصل إليها عبر وسط.
    assert_eq!(p.edit("أساس", &new), (vec![0, 1, 0, 0], counts(1, 3)));
    assert_eq!(p.edit("أساس", BASE), (vec![0; 4], counts(1, 3)));
}

/// ناتج دالة بلا تلميح يُستنتج من جسمها، فتعديل الجسم قد يغير ما يراه من يستوردها، ولو عبر ملف.
#[test]
fn a_new_result_type_rechecks_its_users() {
    let mut p = Project::new("result");
    let base = "دالة رقم()\n    أرجع ١\nانتهى\n";
    p.edit("أساس", base);
    p.edit(
        "وسط",
        "استورد أساس\nدالة نقل()\n    أرجع أساس.رقم()\nانتهى\n",
    );
    let (found, _) = p.edit("أعلى", "استورد وسط\nاطبع(وسط.نقل() + ١)\n");
    assert_eq!(found, [0; 4]);
    // الجسم تغير والناتج صحيح كما كان.
    let same = base.replace('١', "٢ + ٣");
    assert_eq!(p.edit("أساس", &same), (vec![0; 4], counts(1, 1)));
    let text = base.replace('١', "\"نص\"");
    assert_eq!(p.edit("أساس", &text), (vec![0, 0, 1, 0], counts(1, 3)));
    assert_eq!(p.edit("أساس", base), (vec![0; 4], counts(1, 3)));
    // ناقص: قد يكون سطر «أرجع» هو ما لم يُكتب بعد.
    let (found, _) = p.edit("أساس", "دالة رقم()\n    أرجع (\n");
    assert_eq!(found[1..], [0, 0, 0]);
}

#[test]
fn a_field_two_files_away_is_seen() {
    let mut p = Project::new("field");
    let (found, _) = p.edit("أساس", &BASE.replace("ذات.عمر", "ذات.سن"));
    assert_eq!(found, [0, 0, 1, 0]);
}

#[test]
fn a_new_name_rebinds_direct_importers() {
    let mut p = Project::new("names");
    let new = BASE.replace("ضاعف", "كرر");
    let (found, done) = p.edit("أساس", &new);
    assert_eq!(found, [0, 1, 0, 0]);
    assert_eq!(done.analyzed, 2);
    // ملف مكسور لا يرمي أخطاءه على من يستورده.
    let (found, _) = p.edit("أساس", &format!("{BASE}إذا (\n"));
    assert!(found[0] > 0);
    assert_eq!(found[1..], [0, 0, 0]);
    assert_eq!(p.edit("أساس", BASE).0, [0; 4]);
}

#[test]
fn circles_come_and_go() {
    let mut p = Project::new("circle");
    let (found, _) = p.edit("أساس", &format!("استورد أعلى\n{BASE}"));
    assert!(found[0] > 0, "{found:?}");
    assert_eq!(p.edit("أساس", BASE).0, [0; 4]);
    // الدائرة نفسها، ونفكها من ملف آخر.
    let (found, _) = p.edit("أساس", &format!("استورد أعلى\nاطبع(أعلى)\n{BASE}"));
    assert_eq!(found[0], 1);
    let (found, _) = p.edit("أعلى", "اطبع(١)\n");
    assert_eq!(found[..3], [0, 0, 0]);
}

#[test]
fn deleting_and_restoring_a_file() {
    let mut p = Project::new("delete");
    let path = p.path("أساس");
    std::fs::remove_file(&path).expect("حذف");
    p.db.forget(&path);
    let ids = p.ids.clone();
    assert!(!p.db.diagnostics(ids[1]).is_empty());
    std::fs::write(&path, BASE).expect("كتابة");
    p.db.files_changed();
    assert_eq!(p.db.diagnostics(ids[1]), []);
    assert_eq!(p.db.diagnostics(ids[2]), []);
}

#[test]
fn trying_a_text_leaves_no_trace() {
    let mut p = Project::new("suppose");
    let id = p.ids[1];
    let before = p.db.index(id).occs.len();
    let inside = p.db.suppose(vec![(id, "اطبع(مجهول)\n".into())], |db| {
        db.errors(id)
    });
    assert_eq!(inside, 1);
    assert_eq!(p.db.text(id), MIDDLE);
    assert_eq!(p.problems(), [0; 4]);
    assert_eq!(p.db.index(id).occs.len(), before);
}

/// تعديلات كثيرة، ثم نقارن بتحليل جديد من الصفر: يجب أن يتفقا.
#[test]
fn ends_where_a_fresh_start_ends() {
    let mut p = Project::new("fresh");
    let texts = [
        ("أساس", BASE.replace("عمر", "سن")),
        ("وسط", MIDDLE.replace("ثلاثة", "أربعة")),
        ("أعلى", format!("استورد وحيد\n{TOP}")),
        ("وحيد", "استورد أعلى\nمتغير ثلاثة = ٣\n".into()),
        ("أساس", "إذا (".into()),
        ("وسط", format!("{MIDDLE}\nمتغير وحيد = ضاعف(\"نص\")\n")),
        (
            "أساس",
            BASE.replace("-> صحيح", "-> نص").replace("س * ٢", "نص(س)"),
        ),
        ("وحيد", "اطبع(١)\n".into()),
        ("أعلى", TOP.into()),
        ("وسط", MIDDLE.into()),
        ("أساس", BASE.into()),
    ];
    for (name, text) in texts {
        let (found, _) = p.edit(name, &text);
        let mut fresh = Db::new();
        let files = ["أساس", "وسط", "أعلى", "وحيد"];
        for (f, id) in files.iter().zip(&p.ids) {
            let real = dad_loader::real(&p.path(f));
            let text = p.db.text(*id).to_owned();
            fresh.loader.unsaved.insert(real, text);
        }
        let ids: Vec<_> = files
            .iter()
            .zip(&p.ids)
            .map(|(f, id)| {
                let path: &Path = &p.path(f);
                fresh.set(Some(path), None, p.db.text(*id).to_owned())
            })
            .collect();
        let wanted: Vec<_> = ids.iter().map(|id| fresh.diagnostics(*id)).collect();
        for ((a, w), id) in found.iter().zip(&wanted).zip(&p.ids) {
            // في الدائرة يقع الخطأ على من أغلقها، وهذا يختلف بترتيب التحميل.
            let circle = |all: &[dad_diagnostics::Diagnostic]| {
                all.iter()
                    .any(|d| d.code == dad_diagnostics::ErrorCode::CIRCULAR_IMPORT)
            };
            let have = p.db.diagnostics(*id);
            if circle(&have) || circle(w) {
                continue;
            }
            let brief = |all: &[dad_diagnostics::Diagnostic]| {
                all.iter()
                    .map(|d| (d.code, d.message.clone()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(brief(&have), brief(w), "بعد تعديل {name}");
            assert_eq!(*a, w.len());
        }
    }
}
