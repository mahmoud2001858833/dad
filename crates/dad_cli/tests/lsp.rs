//! اختبارات تكامل لخادم اللغة: نشغّل `dad lsp` كما يشغّله المحرر، ونكلمه برسائل JSON-RPC.

mod common;

use common::{Timed, LIMIT};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// محرر صغير.
struct Editor {
    child: Timed,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next: i64,
    dir: PathBuf,
    hello: Value,
    /// إشعارات وصلت ونحن ننتظر رداً.
    waiting: Vec<Value>,
}

fn encoded(p: &Path) -> String {
    let mut out = "file://".to_owned();
    let mut path = p.to_str().expect("مسار UTF-8").to_owned();
    // كما تكتبه المحررات على ويندوز: file:///C%3A/مجلد
    if cfg!(windows) {
        path = format!("/{}", path.replace('\\', "/"));
    }
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

impl Editor {
    /// مجلد مؤقت فيه هذه الملفات، وخادم يعمل عليه.
    fn open(name: &str, files: &[(&str, &str)]) -> Editor {
        Self::with(name, files, &["utf-16"])
    }

    fn with(name: &str, files: &[(&str, &str)], encodings: &[&str]) -> Editor {
        let dir = std::env::temp_dir().join(format!("dad-lsp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("مجلد مؤقت");
        let dir = common::real(dir);
        for (file, src) in files {
            std::fs::write(dir.join(file), src).expect("ملف مؤقت");
        }
        let log = std::fs::File::create(dir.join("stderr.log")).expect("سجل");
        let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
        command
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log);
        // رسالة لا تصل أبداً: يُقتل الخادم، فتفشل القراءة بدل أن تعلق.
        // المهلة للمحرر كله، وبعضها يمر على ثُمن ملفات المستودع. هي لمن علق، لا لمن طال عمله.
        let (child, pipes) = Timed::spawn(&mut command, LIMIT * 8);
        let input = pipes.input;
        let output = BufReader::new(pipes.out.expect("stdout"));
        let mut e = Editor {
            child,
            input,
            output,
            next: 0,
            dir,
            hello: Value::Null,
            waiting: vec![],
        };
        let params = json!({
            "processId": null,
            "rootUri": encoded(&e.dir),
            "capabilities": {
                "general": { "positionEncodings": encodings },
                "textDocument": {
                    "completion": { "completionItem": { "snippetSupport": true } },
                    "publishDiagnostics": { "relatedInformation": true },
                },
            },
        });
        e.hello = e.ask("initialize", params);
        e.tell("initialized", json!({}));
        e
    }

    fn send(&mut self, v: &Value) {
        let body = v.to_string();
        let to = self.input.as_mut().expect("مفتوح");
        write!(to, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("كتابة");
        to.flush().expect("كتابة");
    }

    fn read(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            let count = self.output.read_line(&mut line).expect("قراءة");
            assert!(count > 0, "أغلق الخادم الاتصال، تأخر: {}", self.child.late());
            if let Some(n) = line.strip_prefix("Content-Length: ") {
                length = n.trim().parse().expect("طول");
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).expect("قراءة");
        serde_json::from_slice(&body).expect("JSON")
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// الرد كاملاً، وفيه result أو error.
    fn answer(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let m = self.read();
            if m.get("method").is_none() && m["id"] == id {
                return m;
            }
            self.waiting.push(m);
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let a = self.answer(method, params);
        assert!(a.get("error").is_none(), "{method}: {a}");
        a["result"].clone()
    }

    fn uri(&self, file: &str) -> String {
        encoded(&self.dir.join(file))
    }

    fn write(&mut self, file: &str, text: &str) {
        let uri = self.uri(file);
        let doc = json!({ "uri": uri, "languageId": "dad", "version": 1, "text": text });
        self.tell("textDocument/didOpen", json!({ "textDocument": doc }));
    }

    fn change(&mut self, file: &str, changes: Value) {
        let doc = json!({ "uri": self.uri(file), "version": 2 });
        self.tell(
            "textDocument/didChange",
            json!({ "textDocument": doc, "contentChanges": changes }),
        );
    }

    /// أخطاء الملف حين تصل.
    fn problems(&mut self, file: &str) -> Vec<Value> {
        let uri = self.uri(file);
        let is = |m: &Value| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == *uri
        };
        loop {
            let m = match self.waiting.iter().position(is) {
                Some(i) => self.waiting.remove(i),
                None => self.read(),
            };
            if is(&m) {
                return m["params"]["diagnostics"]
                    .as_array()
                    .cloned()
                    .expect("قائمة");
            }
            self.waiting.push(m);
        }
    }

    fn at(&self, file: &str, line: usize, character: usize) -> Value {
        json!({
            "textDocument": { "uri": self.uri(file) },
            "position": { "line": line, "character": character },
        })
    }

    /// يفتح ملفاً فيه علامة ‸ مكان المؤشر، ويرجع الطلب عند مكانها.
    fn cursor(&mut self, file: &str, marked: &str) -> Value {
        let at = marked.find('‸').expect("ينقص ‸");
        let before = &marked[..at];
        let line = before.matches('\n').count();
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let col = before[start..].encode_utf16().count();
        self.write(file, &marked.replace('‸', ""));
        self.at(file, line, col)
    }

    fn complete(&mut self, file: &str, marked: &str) -> Vec<Value> {
        let at = self.cursor(file, marked);
        let found = self.ask("textDocument/completion", at);
        found["items"].as_array().cloned().unwrap_or_default()
    }

    fn close(mut self) {
        self.answer("shutdown", Value::Null);
        // المحرر يرسل أحياناً ما كان في طريقه قبل أن يصله ردنا.
        self.tell("$/cancelRequest", json!({ "id": 1 }));
        self.tell("exit", Value::Null);
        self.input = None;
        let status = self.child.wait();
        assert!(status.success(), "{status}");
        // الخادم ينجو من الانهيار الداخلي، لكنه يبقى خللاً. وانهيار الإشعار لا رد له.
        let log = std::fs::read_to_string(self.dir.join("stderr.log")).expect("سجل");
        assert!(log.is_empty(), "{log}");
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn labels(all: &[Value]) -> Vec<&str> {
    all.iter().filter_map(|i| i["label"].as_str()).collect()
}

fn range(l1: usize, c1: usize, l2: usize, c2: usize) -> Value {
    json!({
        "start": { "line": l1, "character": c1 },
        "end": { "line": l2, "character": c2 },
    })
}

/// يطبق تعديلات بمواقع UTF-16.
fn apply(text: &str, edits: &Value) -> String {
    let offset = |p: &Value| {
        let line = p["line"].as_u64().expect("سطر") as usize;
        let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        let mut left = p["character"].as_u64().expect("عمود") as usize;
        let mut at = start;
        for c in text[start..].chars() {
            if left == 0 {
                break;
            }
            left -= c.len_utf16();
            at += c.len_utf8();
        }
        at
    };
    let mut all: Vec<_> = edits
        .as_array()
        .expect("تعديلات")
        .iter()
        .map(|e| {
            let r = &e["range"];
            let new = e["newText"].as_str().expect("نص");
            (offset(&r["start"]), offset(&r["end"]), new)
        })
        .collect();
    all.sort_unstable();
    let mut out = text.to_owned();
    for (a, b, new) in all.into_iter().rev() {
        out.replace_range(a..b, new);
    }
    out
}

#[test]
fn problems_land_on_the_right_letters() {
    // الرمز التعبيري وحدتان في UTF-16، وأربع في UTF-8.
    let src = "اطبع(\"😀\"، المجموع)\n";
    let mut e = Editor::open("positions", &[]);
    assert_eq!(e.hello["capabilities"]["positionEncoding"], "utf-16");
    e.write("أ.dad", src);
    let all = e.problems("أ.dad");
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["range"], range(0, 11, 0, 18));
    assert_eq!(all[0]["severity"], 1);
    assert_eq!(all[0]["source"], "ضاد");
    e.close();

    let mut e = Editor::with("positions8", &[], &["utf-16", "utf-8"]);
    assert_eq!(e.hello["capabilities"]["positionEncoding"], "utf-8");
    e.write("أ.dad", src);
    let start = src.find("المجموع").expect("موجود");
    let all = e.problems("أ.dad");
    assert_eq!(all[0]["range"], range(0, start, 0, start + "المجموع".len()));
    e.close();
}

#[test]
fn editing_fixes_and_breaks() {
    let mut e = Editor::open("editing", &[]);
    e.write("أ.dad", "متغير س = ١\nاطبع(ص)\n");
    assert_eq!(e.problems("أ.dad").len(), 1);
    // نبدل «ص» وحدها.
    e.change(
        "أ.dad",
        json!([{ "range": range(1, 5, 1, 6), "text": "س" }]),
    );
    assert_eq!(e.problems("أ.dad").len(), 0);
    // تعديلان في رسالة واحدة: الثاني على نص الأول.
    let changes = json!([
        { "range": range(0, 0, 0, 0), "text": "# سطر\n" },
        { "range": range(2, 5, 2, 6), "text": "ع" },
    ]);
    e.change("أ.dad", changes);
    let all = e.problems("أ.dad");
    assert_eq!(all[0]["range"], range(2, 5, 2, 6));
    // النص كله.
    e.change("أ.dad", json!([{ "text": "اطبع(١)\n" }]));
    assert_eq!(e.problems("أ.dad").len(), 0);
    e.close();
}

#[test]
fn other_places_come_as_related_information() {
    let mut e = Editor::open("related", &[]);
    e.write("أ.dad", "متغير س = ١\nمتغير س = ٢\nاطبع(س)\n");
    let all = e.problems("أ.dad");
    let related = &all[0]["relatedInformation"][0];
    assert_eq!(related["location"]["uri"], e.uri("أ.dad"));
    assert_eq!(related["location"]["range"], range(0, 6, 0, 7));
    e.close();
}

#[test]
fn advice_and_types_are_warnings() {
    let mut e = Editor::open("advice", &[]);
    e.write("أ.dad", "استورد رياضيات\nمتغير س: صحيح = \"نص\"\nاطبع(س)\n");
    let all = e.problems("أ.dad");
    let codes: Vec<_> = all.iter().filter_map(|d| d["code"].as_str()).collect();
    assert_eq!(codes, ["ق٠٠٢", "ض٠٧٠١"], "{all:?}");
    assert!(all.iter().all(|d| d["severity"] == 2));
    assert_eq!(all[0]["tags"], json!([1]));
    e.close();
}

#[test]
fn an_edit_reaches_the_files_that_import_it() {
    let files = [("أدوات.dad", "دالة ضاعف(س)\n    أرجع س * ٢\nانتهى\n")];
    let mut e = Editor::open("imports", &files);
    e.write("أ.dad", "من أدوات استورد ضاعف\nاطبع(ضاعف(٢))\n");
    assert_eq!(e.problems("أ.dad").len(), 0);
    // لم يُحفظ على القرص، ومع ذلك يراه الملف الآخر.
    e.write("أدوات.dad", "دالة ضاعفها(س)\n    أرجع س * ٢\nانتهى\n");
    let all = e.problems("أ.dad");
    assert_eq!(all[0]["code"], "ض٠٦٠٤", "{all:?}");
    // أُغلق بلا حفظ، فيعود ما على القرص.
    let doc = json!({ "textDocument": { "uri": e.uri("أدوات.dad") } });
    e.tell("textDocument/didClose", doc);
    assert_eq!(e.problems("أ.dad").len(), 0);
    e.close();
}

#[test]
fn files_appear_and_disappear_on_disk() {
    let mut e = Editor::open("disk", &[]);
    e.write("أ.dad", "من جديدة استورد س\nاطبع(س)\n");
    assert_eq!(e.problems("أ.dad").len(), 1);
    let path = e.dir.join("جديدة.dad");
    let event =
        |e: &Editor, kind: i32| json!({ "changes": [{ "uri": e.uri("جديدة.dad"), "type": kind }] });
    std::fs::write(&path, "متغير س = ١\n").expect("كتابة");
    let created = event(&e, 1);
    e.tell("workspace/didChangeWatchedFiles", created);
    assert_eq!(e.problems("أ.dad").len(), 0);
    std::fs::remove_file(&path).expect("حذف");
    let deleted = event(&e, 3);
    e.tell("workspace/didChangeWatchedFiles", deleted);
    assert_eq!(e.problems("أ.dad").len(), 1);
    e.close();
}

#[test]
fn formats_only_what_changed() {
    let src = "متغير س=1\nإذا س==1\nاطبع(\"😀\",س)\nانتهى\n";
    let mut e = Editor::open("format", &[]);
    e.write("أ.dad", src);
    let options = json!({ "tabSize": 4, "insertSpaces": true });
    let params = json!({ "textDocument": { "uri": e.uri("أ.dad") }, "options": options });
    let edits = e.ask("textDocument/formatting", params.clone());
    let new = apply(src, &edits);
    assert_eq!(new, "متغير س = ١\nإذا س == ١\n    اطبع(\"😀\"، س)\nانتهى\n");
    // الناتج منسّق، والملف المكسور يُترك.
    for text in [new.as_str(), "إذا (\n"] {
        e.change("أ.dad", json!([{ "text": text }]));
        assert_eq!(e.ask("textDocument/formatting", params.clone()), json!([]));
    }
    e.close();
}

#[test]
fn completes_names_words_and_blocks() {
    let mut e = Editor::open("complete", &[]);
    // «أطب» بهمزة، و«اطب» بلا همزة، وكلمة Python.
    for typed in ["أطب", "اطب", "اطَب", "print", "pri"] {
        let all = e.complete("أ.dad", &format!("{typed}‸"));
        assert_eq!(labels(&all).first(), Some(&"اطبع"), "{typed}");
        assert_eq!(all[0]["filterText"], typed);
        assert_eq!(all[0]["textEdit"]["newText"], "اطبع($0)");
    }
    let all = e.complete("أ.dad", "print‸");
    let note = all[0]["documentation"]["value"].as_str().expect("ملاحظة");
    assert!(note.contains("print"), "{note}");

    // إذا مع انتهى، والمؤشر عند الشرط.
    let all = e.complete("أ.dad", "اذا‸");
    let block = all.iter().find(|i| i["kind"] == 15).expect("قالب");
    assert_eq!(block["textEdit"]["newText"], "إذا ${1:الشرط}\n\t$0\nانتهى");

    // المحلي أولاً، وما في دالة أخرى لا يظهر.
    let src =
        "متغير عدد_عام = ١\nدالة أ(عدد_أول)\n    اطبع(عد‸)\nانتهى\nدالة ب(عدد_ثان)\nتجاوز\nانتهى\n";
    let all = e.complete("أ.dad", src);
    let names = labels(&all);
    assert_eq!(names[..2], ["عدد_أول", "عدد_عام"], "{names:?}");
    assert!(!names.contains(&"عدد_ثان"));

    // داخل نص أو تعليق أو عند تسمية شيء جديد: لا شيء.
    for src in ["اطبع(\"اط‸\")", "# اط‸", "متغير اط‸"] {
        assert_eq!(e.complete("أ.dad", src).len(), 0, "{src}");
    }
    // وداخل {} في النص نعم.
    let all = e.complete("أ.dad", "متغير القيمة = ١\nاطبع(\"ن {الق‸}\")\n");
    assert_eq!(labels(&all)[0], "القيمة");
    e.close();
}

#[test]
fn completes_after_a_dot_by_type() {
    let mut e = Editor::open("dot", &[]);
    for src in [
        "متغير ق = [١، ٢]\nق.‸\n",
        "متغير ق = [١، ٢]\nاطبع(ق.‸",
        "متغير ق = [١، ٢]\nإذا ق.‸\n",
        "متغير ق = [١، ٢]\nاطبع(\"{ق.‸}\")\nاطبع(١)\n",
        "دالة د(ق: قائمة[نص])\n    ق.‸\nانتهى\n",
        "دالة د(ق: اختياري[قائمة[نص]])\n    ق؟.‸\nانتهى\n",
        "دالة د(ق: اختياري[قائمة[نص]])\n    اطبع(ق?.أض‸)\nانتهى\n",
    ] {
        let all = e.complete("أ.dad", src);
        let names = labels(&all);
        assert!(names.contains(&"أضف"), "{src}\n{names:?}");
        assert!(!names.contains(&"اطبع"), "{src}");
    }
    let class = "صنف قط\n    دالة بناء(ذات، الاسم)\n        ذات.الاسم = الاسم\n    انتهى\n    دالة صوت(ذات)\n        أرجع \"مياو\"\n    انتهى\nانتهى\n";
    let all = e.complete("أ.dad", &format!("{class}متغير س = قط(\"لولو\")\nس.‸\n"));
    let names = labels(&all);
    assert!(
        names.contains(&"صوت") && names.contains(&"الاسم"),
        "{names:?}"
    );
    e.close();
}

#[test]
fn completes_modules_and_what_is_in_them() {
    let files = [(
        "أدوات.dad",
        "## تضاعف.\nدالة ضاعف(س)\n    أرجع س * ٢\nانتهى\nمتغير _سر = ١\n",
    )];
    let mut e = Editor::open("modules", &files);
    let all = e.complete("أ.dad", "استورد ‸");
    let names = labels(&all);
    for wanted in ["أدوات", "رياضيات", "وقت"] {
        assert!(names.contains(&wanted), "{names:?}");
    }
    assert!(names.iter().all(|n| !n.starts_with('_')));
    let all = e.complete("أ.dad", "من أدوات استورد ‸\n");
    assert_eq!(labels(&all), ["ضاعف"]);
    assert_eq!(all[0]["detail"], "ضاعف(س)");
    assert_eq!(all[0]["textEdit"]["newText"], "ضاعف");
    let all = e.complete("أ.dad", "استورد رياضيات\nاطبع(رياضيات.جذ‸)\n");
    assert_eq!(labels(&all)[0], "جذر");
    e.close();
}

#[test]
fn hovers() {
    let mut e = Editor::open("hover", &[]);
    let mut hover = |src: &str| {
        let at = e.cursor("أ.dad", src);
        let h = e.ask("textDocument/hover", at);
        h["contents"]["value"].as_str().unwrap_or("").to_owned()
    };
    let func = "## تجمع عددين.\n## المعاملات:\n##   أ: الأول\n## ترجع: المجموع\nدالة اجمع(أ: صحيح، ب: صحيح)\n    أرجع أ + ب\nانتهى\n";
    let h = hover(&format!("{func}اطبع(اج‸مع(١، ٢))\n"));
    for part in [
        "دالة اجمع(أ: صحيح، ب: صحيح)",
        "تجمع عددين.",
        "`أ`: الأول",
        "**ترجع:** المجموع",
    ] {
        assert!(h.contains(part), "ينقص {part}:\n{h}");
    }
    assert!(hover("متغير ق‸ = [١، ٢]\n").contains("متغير ق: قائمة[صحيح]"));
    assert!(hover("اط‸بع(١)\n").contains("تطبع القيم"));
    assert!(hover("طال‸ما خطأ\nانتهى\n").contains("تكرر"));
    assert!(hover("استورد رياضيات\nاطبع(رياضيات.جذ‸ر(٤))\n").contains("جذر("));
    assert!(hover("متغير ق = []\nق.أض‸ف(١)\n").contains("النوع `قائمة`"));
    assert_eq!(hover("متغير س = ١‸٢\n"), "");
    e.close();
}

#[test]
fn goes_to_definitions() {
    let files = [(
        "أدوات.dad",
        "متغير س = ١\nدالة ضاعف(ن)\n    أرجع ن * ٢\nانتهى\n",
    )];
    let mut e = Editor::open("definition", &files);
    let at = e.cursor(
        "أ.dad",
        "من أدوات استورد ضاعف باسم مرتين\nاطبع(مر‸تين(٢))\n",
    );
    let place = e.ask("textDocument/definition", at);
    assert_eq!(place["uri"], e.uri("أدوات.dad"));
    assert_eq!(place["range"], range(1, 5, 1, 9));
    let at = e.cursor("أ.dad", "استورد أد‸وات\nاطبع(أدوات.س)\n");
    assert_eq!(
        e.ask("textDocument/definition", at)["uri"],
        e.uri("أدوات.dad")
    );
    // الأقرب: ما أعاد الفرع تعريفه.
    let src = "صنف أ\n    دالة د(ذات)\n        تجاوز\n    انتهى\nانتهى\nصنف ب يرث أ\n    دالة د(ذات)\n        تجاوز\n    انتهى\nانتهى\nب().د‸()\n";
    let at = e.cursor("أ.dad", src);
    assert_eq!(
        e.ask("textDocument/definition", at)["range"],
        range(6, 9, 6, 10)
    );
    // المكتبة القياسية بلا ملف يُفتح.
    let at = e.cursor("أ.dad", "اط‸بع(١)\n");
    assert_eq!(e.ask("textDocument/definition", at), Value::Null);
    e.close();
}

#[test]
fn helps_with_signatures() {
    let mut e = Editor::open("signature", &[]);
    let mut help = |src: &str| {
        let at = e.cursor("أ.dad", src);
        let h = e.ask("textDocument/signatureHelp", at);
        let label = h["signatures"][0]["label"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        (label, h["activeParameter"].as_u64())
    };
    let func = "دالة اجمع(أ: صحيح، ب = ٢) -> صحيح\n    أرجع أ\nانتهى\n";
    let label = "اجمع(أ: صحيح، ب = …) -> صحيح".to_owned();
    assert_eq!(help(&format!("{func}اجمع(‸")), (label.clone(), Some(0)));
    assert_eq!(
        help(&format!("{func}اجمع((١، ٢)، ‸)")),
        (label.clone(), Some(1))
    );
    assert_eq!(help(&format!("{func}اطبع(اجمع(ب=‸))\n")), (label, Some(1)));
    let (label, active) = help("استورد رياضيات\nرياضيات.جذر(‸");
    assert!(label.starts_with("جذر("), "{label}");
    assert_eq!(active, Some(0));
    assert_eq!(help("دالة د(‸").0, "");
    e.close();
}

const TOOLS: &str =
    "# أدوات\nدالة ضاعف(ن، مرات = ٢)\n    أرجع ن * مرات\nانتهى\n__يصدّر__ = [\"ضاعف\"]\n";

#[test]
fn finds_and_renames_everywhere() {
    let tools = TOOLS.replace("__يصدّر__ =", "متغير __يصدّر__ =");
    let other = "من أدوات استورد ضاعف\nاطبع(ضاعف(٣، مرات = ٤))\n";
    let files = [
        ("أدوات.dad", tools.as_str()),
        ("ب.dad", other),
        ("ج.dad", "متغير ضاعف = ١\nاطبع(ضاعف)\n"),
    ];
    let mut e = Editor::open("rename", &files);
    let main = "استورد أدوات\nاطبع(\"😀\"، أدوات.ضا‸عف(٢))\n";
    let at = e.cursor("أ.dad", main);
    let mut params = at.clone();
    params["context"] = json!({ "includeDeclaration": true });
    let all = e.ask("textDocument/references", params.clone());
    // التعريف، والاسم في __يصدّر__، والاستيراد، واستعماله، والاستعمال هنا.
    assert_eq!(all.as_array().map(Vec::len), Some(5), "{all:#}");
    params["context"] = json!({ "includeDeclaration": false });
    let all = e.ask("textDocument/references", params);
    assert_eq!(all.as_array().map(Vec::len), Some(4));

    let ready = e.ask("textDocument/prepareRename", at.clone());
    assert_eq!(ready["placeholder"], "ضاعف");
    let mut params = at;
    params["newName"] = json!("كرّر");
    let edit = e.ask("textDocument/rename", params);
    let changes = &edit["changes"];
    let main = main.replace('‸', "");
    assert_eq!(changes.as_object().map(|c| c.len()), Some(3), "{edit:#}");
    for (file, text) in [
        ("أ.dad", main.as_str()),
        ("ب.dad", other),
        ("أدوات.dad", &tools),
    ] {
        let new = apply(text, &changes[e.uri(file)]);
        assert_eq!(new, text.replace("ضاعف", "كرّر"), "{file}");
    }
    e.close();
}

#[test]
fn renames_parameters_and_members() {
    let mut e = Editor::open("members", &[]);
    let class = "صنف قط\n    دالة بناء(ذات، اسم)\n        ذات.اسم = اسم\n    انتهى\n    دالة صوت(ذات)\n        أرجع ذات.اسم\n    انتهى\nانتهى\nصنف هر يرث قط\n    دالة صوت(ذات)\n        أرجع الأصل().صوت()\n    انتهى\nانتهى\nمتغير ه = هر(اسم = \"لولو\")\n";
    let mut rename = |marked: &str, new: &str| {
        let mut p = e.cursor("أ.dad", marked);
        p["newName"] = json!(new);
        let edit = e.ask("textDocument/rename", p);
        apply(&marked.replace('‸', ""), &edit["changes"][e.uri("أ.dad")])
    };
    // دالة أعاد الفرع تعريفها: كلها معاً.
    let src = format!("{class}اطبع(ه.صو‸ت())\n");
    let plain = src.replace('‸', "");
    assert_eq!(rename(&src, "نداء"), plain.replace("صوت", "نداء"));
    // المعامل واسمه عند الاستدعاء، ولا يتغير الحقل المشابه.
    let src = class.replacen("ذات، اسم)", "ذات، اس‸م)", 1);
    let want = class
        .replace("ذات، اسم)", "ذات، لقب)")
        .replace("ذات.اسم = اسم", "ذات.اسم = لقب")
        .replace("هر(اسم =", "هر(لقب =");
    assert_eq!(rename(&src, "لقب"), want);
    e.close();
}

#[test]
fn refuses_unsafe_renames() {
    let files = [("مكسور.dad", "إذا (\nاطبع(غريب)\n")];
    let mut e = Editor::open("refuse", &files);
    let mut refused = |marked: &str, new: &str| {
        let mut p = e.cursor("أ.dad", marked);
        p["newName"] = json!(new);
        let a = e.answer("textDocument/rename", p);
        a["error"]["message"].as_str().unwrap_or("").to_owned()
    };
    let src = "متغير س‸ = ١\nمتغير ص = ٢\nاطبع(س، ص)\n";
    assert!(refused(src, "ص").contains("لشيء آخر"));
    assert!(refused(src, "إذا").contains("كلمة من اللغة"));
    assert!(refused(src, "٣س").contains("لا يصلح"));
    assert!(refused(src, "أ ب").contains("لا يصلح"));
    // يخفي معاملاً داخل دالة تستعمل الخارجي.
    let hidden = "متغير س‸ = ١\nدالة د(ن)\n    أرجع ن + س\nانتهى\nاطبع(د(١))\n";
    assert!(refused(hidden, "ن").contains("لشيء آخر"));
    assert!(refused("اط‸بع(١)\n", "قل").contains("ضاد نفسها"));
    assert!(refused("متغير غريب‸ = ١\nاطبع(غريب)\n", "عجيب").contains("خطأ نحوي"));
    e.close();
}

#[test]
fn renaming_says_what_it_skipped() {
    let mut e = Editor::open("skipped", &[]);
    let src = "صنف قط\n    دالة صو‸ت(ذات)\n        تجاوز\n    انتهى\nانتهى\nدالة د(شيء)\n    شيء.صوت()\nانتهى\nد(قط())\n";
    let mut p = e.cursor("أ.dad", src);
    p["newName"] = json!("نداء");
    e.ask("textDocument/rename", p);
    let told = e
        .waiting
        .iter()
        .find(|m| m["method"] == "window/showMessage");
    let told = told.expect("تنبيه")["params"]["message"].to_string();
    assert!(told.contains("السطر ٧"), "{told}");
    e.close();
}

#[test]
fn did_you_mean_is_one_click() {
    let src = "متغير المجموع = ١\nاطبع(المجمع)\n";
    let mut e = Editor::open("fix", &[]);
    e.write("أ.dad", src);
    let params = json!({
        "textDocument": { "uri": e.uri("أ.dad") },
        "range": range(1, 6, 1, 6),
        "context": { "diagnostics": [] },
    });
    let all = e.ask("textDocument/codeAction", params);
    assert_eq!(all[0]["kind"], "quickfix");
    let new = apply(src, &all[0]["edit"]["changes"][e.uri("أ.dad")]);
    assert_eq!(new, "متغير المجموع = ١\nاطبع(المجموع)\n");
    e.close();
}

#[test]
fn outlines_the_file() {
    let mut e = Editor::open("symbols", &[]);
    e.write("أ.dad", "ثابت ط = ٣\nصنف قط\n    دالة صوت(ذات، س)\n        تجاوز\n    انتهى\nانتهى\nدالة د()\n    تجاوز\nانتهى\n");
    let doc = json!({ "textDocument": { "uri": e.uri("أ.dad") } });
    let all = e.ask("textDocument/documentSymbol", doc);
    let all = all.as_array().expect("قائمة");
    assert_eq!(
        all.iter().map(|s| &s["name"]).collect::<Vec<_>>(),
        ["ط", "قط", "د"]
    );
    assert_eq!(
        all.iter().map(|s| &s["kind"]).collect::<Vec<_>>(),
        [14, 5, 12]
    );
    let method = &all[1]["children"][0];
    assert_eq!(method["detail"], "(ذات، س)");
    assert_eq!(method["selectionRange"], range(2, 9, 2, 12));
    e.close();
}

#[test]
fn colors_by_meaning() {
    let mut e = Editor::open("colors", &[]);
    let src = "استورد رياضيات\nثابت ط = \"😀\"\nصنف قط\n    دالة صوت(ذات)\n        اطبع(ذات.س، ط)  # تعليق\n    انتهى\nانتهى\n";
    e.write("أ.dad", src);
    let types = e.hello["capabilities"]["semanticTokensProvider"]["legend"]["tokenTypes"].clone();
    let doc = json!({ "textDocument": { "uri": e.uri("أ.dad") } });
    let all = e.ask("textDocument/semanticTokens/full", doc);
    let data: Vec<usize> = serde_json::from_value(all["data"].clone()).expect("أعداد");
    let lines: Vec<Vec<u16>> = src.lines().map(|l| l.encode_utf16().collect()).collect();
    let (mut line, mut col) = (0, 0);
    let mut found = vec![];
    for t in data.chunks(5) {
        col = if t[0] == 0 { col + t[1] } else { t[1] };
        line += t[0];
        let text = String::from_utf16(&lines[line][col..col + t[2]]).expect("نص");
        found.push((text, types[t[3]].as_str().unwrap_or("").to_owned(), t[4]));
    }
    let has = |text: &str, ty: &str, bits: usize| {
        let want = (text.to_owned(), ty.to_owned(), bits);
        assert!(found.contains(&want), "{want:?}\n{found:?}");
    };
    has("استورد", "keyword", 0);
    has("رياضيات", "namespace", 4);
    has("ط", "variable", 3);
    has("ط", "variable", 2);
    has("😀", "string", 0);
    has("قط", "class", 1);
    has("صوت", "method", 1);
    has("ذات", "parameter", 1);
    has("اطبع", "function", 4);
    has("س", "property", 0);
    has("# تعليق", "comment", 0);
    e.close();
}

#[test]
fn hints_at_what_is_not_written() {
    let mut e = Editor::open("hints", &[]);
    e.write("أ.dad", "دالة د(أ، ب)\n    أرجع أ\nانتهى\nمتغير ق = [١، ٢]\nمتغير ن = ٥\nمتغير م: صحيح = طول(ق)\nد(١، ن)\nاطبع(م)\n");
    let params = json!({ "textDocument": { "uri": e.uri("أ.dad") }, "range": range(0, 0, 9, 0) });
    let all = e.ask("textDocument/inlayHint", params);
    let all: Vec<_> = all
        .as_array()
        .expect("قائمة")
        .iter()
        .map(|h| (h["label"].as_str().unwrap_or(""), &h["position"]))
        .collect();
    let at = |l: usize, c: usize| json!({ "line": l, "character": c });
    assert_eq!(all, [(": قائمة[صحيح]", &at(3, 7)), ("أ:", &at(6, 2))]);
    e.close();
}

#[test]
fn unknown_requests_and_bad_input_do_not_stop_it() {
    let mut e = Editor::open("bad", &[]);
    e.write("أ.dad", "اطبع(١)\n");
    let a = e.answer("dad/شيء", json!({}));
    assert_eq!(a["error"]["code"], -32601);
    let a = e.answer("textDocument/hover", json!({ "س": 1 }));
    assert_eq!(a["error"]["code"], -32602);
    let far = e.at("أ.dad", 900, 900);
    e.ask("textDocument/hover", far.clone());
    e.ask("textDocument/completion", far);
    let closed = e.at("غيره.dad", 0, 0);
    assert_eq!(
        e.answer("textDocument/hover", closed)["error"]["code"],
        -32602
    );
    // ملف لم يُحفظ بعد.
    let uri = "untitled:Untitled-1";
    let doc = json!({ "uri": uri, "languageId": "dad", "version": 1, "text": "اطبع(س)\n" });
    e.tell("textDocument/didOpen", json!({ "textDocument": doc }));
    loop {
        let m = e.read();
        if m["params"]["uri"] == uri {
            assert_eq!(m["params"]["diagnostics"].as_array().map(Vec::len), Some(1));
            break;
        }
    }
    e.close();
}

/// كل الأمثلة وملفات المكتبة: بلا إنذار، وكل ميزة ترد عند كل اسم.
#[test]
fn works_on_real_programs() {
    let _alone = alone();
    fn all(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).expect("مجلد").flatten() {
            let p = e.path();
            if p.is_dir() {
                all(&p, out);
            } else if p.extension().is_some_and(|x| x == "dad") {
                out.push(p);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = common::real(root);
    let mut files = vec![];
    all(&root.join("examples"), &mut files);
    all(&root.join("std"), &mut files);
    files.sort();
    assert!(files.len() > 40);
    // ثمانية محررات معاً، لكل منها ثُمن الملفات.
    std::thread::scope(|s| {
        for part in 0..8 {
            let files = files.iter().skip(part).step_by(8);
            s.spawn(move || tries_every_question(&format!("real{part}"), files));
        }
    });
}

fn tries_every_question<'a>(name: &str, files: impl Iterator<Item = &'a PathBuf>) {
    let mut e = Editor::open(name, &[]);
    let step = if cfg!(feature = "gc-stress") { 97 } else { 13 };
    for f in files {
        // join بمسار كامل يعطي المسار نفسه.
        let name = f.to_str().expect("مسار").to_owned();
        let src = std::fs::read_to_string(f).expect("ملف");
        e.write(&name, &src);
        let found = e.problems(&name);
        // تحذير «اسم ملفك كاسم وحدة» يصح على ملفات المكتبة حين تُفتح كأنها للمستخدم.
        let found: Vec<_> = found.iter().filter(|d| d["severity"] == 1).collect();
        assert!(found.is_empty(), "{name}: {found:?}");
        let doc = json!({ "textDocument": { "uri": e.uri(&name) }, "range": range(0, 0, 9999, 0) });
        for m in ["documentSymbol", "inlayHint", "semanticTokens/full"] {
            e.ask(&format!("textDocument/{m}"), doc.clone());
        }
        // الملف الطويل يُسأل عن ثمانين موضعاً موزعة عليه كله.
        let step = step.max(src.lines().count() / 80);
        for (l, line) in src.lines().enumerate().step_by(step) {
            let col = line.encode_utf16().count() * 2 / 3;
            let at = e.at(&name, l, col);
            for m in ["hover", "definition", "signatureHelp", "completion"] {
                e.ask(&format!("textDocument/{m}"), at.clone());
            }
        }
        e.tell("textDocument/didClose", doc);
        e.waiting.clear();
    }
    e.close();
}

/// مولد أعداد صغير، ليتكرر الاختبار نفسه كل مرة.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// كم تعديلاً عشوائياً. DAD_FUZZ يغيره، والافتراضي أقل ليبقى الاختبار سريعاً.
fn fuzz() -> usize {
    let n = std::env::var("DAD_FUZZ").ok().and_then(|n| n.parse().ok());
    n.unwrap_or(if cfg!(feature = "gc-stress") {
        100
    } else {
        1000
    })
}

#[test]
fn survives_random_edits() {
    const PIECES: &[&str] = &[
        "إذا ",
        "وإلا\n",
        "انتهى\n",
        "دالة د(",
        ")",
        "(",
        "[",
        "]",
        "{",
        "}",
        "\"",
        "'",
        ".",
        "،",
        ":",
        "=",
        " = ",
        "\n",
        "\r\n",
        "\r",
        "س",
        "ص",
        "😀",
        "َ",
        "ـ",
        "\u{200F}",
        "\u{FEFF}",
        "١",
        "٣٫",
        "0x",
        "#",
        "##",
        "@",
        "صنف ق يرث ق\n",
        "صنف ق\n",
        "استورد ",
        "من أ استورد ",
        "استورد أ\n",
        "استورد ب\n",
        "لكل س في ",
        "طابق س\nحالة ",
        "حاول\n",
        "التقط ",
        "أنتج ",
        "انتظر ",
        "متغير س = ",
        "ذات.س",
        "الأصل().",
        "*",
        "**",
        "->",
        "=>",
        "|",
        "\\",
        "\0",
        "الأصل",
        "خارجي س\n",
        "عام س\n",
        "قائمة[",
        "باسم ",
    ];
    let start = "استورد ب\nصنف ق\n    دالة بناء(ذات، س: صحيح = ١)\n        ذات.س = س\n    انتهى\nانتهى\nمتغير س = ق(٢)\nاطبع(\"ن {س.س} 😀\")\n";
    let mut e = Editor::open("random", &[]);
    e.write("أ.dad", start);
    e.write("ب.dad", "متغير ص = [١، ٢]\n");
    // DAD_SEED يعطي سلسلة أخرى.
    let seed = std::env::var("DAD_SEED").ok().and_then(|n| n.parse().ok());
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ seed.unwrap_or(0));
    for n in 0..fuzz() {
        let file = if dice.roll(5) == 0 {
            "ب.dad"
        } else {
            "أ.dad"
        };
        let (line, col) = (dice.roll(14), dice.roll(30));
        let (more, wide) = (dice.roll(8) / 7, dice.roll(12));
        let text = match dice.roll(4) {
            0 => "",
            _ => PIECES[dice.roll(PIECES.len())],
        };
        let r = range(line, col, line + more, col + wide * dice.roll(2));
        e.change(file, json!([{ "range": r, "text": text }]));
        if n % 200 == 199 {
            e.change(file, json!([{ "text": start }]));
        }
        // مع كل تعديل طلب عند المؤشر، كما يفعل المحرر.
        let mut at = e.at(file, line, col + text.encode_utf16().count());
        at["newName"] = json!("جديد");
        at["context"] = json!({ "includeDeclaration": true, "diagnostics": [] });
        at["range"] = range(0, 0, 99, 0);
        at["options"] = json!({ "tabSize": 4, "insertSpaces": true });
        let method = [
            "completion",
            "hover",
            "signatureHelp",
            "definition",
            "references",
            "rename",
            "documentSymbol",
            "codeAction",
            "formatting",
            "inlayHint",
            "semanticTokens/full",
            "completion",
        ][dice.roll(12)];
        let a = e.answer(&format!("textDocument/{method}"), at);
        // الرفض المفهوم مقبول، والعطل الداخلي لا.
        assert_ne!(a["error"]["code"], -32603, "التعديل {n}: {method}");
        e.waiting.clear();
    }
    // ما زال يعمل، ويرى النص الصحيح.
    e.change("أ.dad", json!([{ "text": "اطبع(مجهول)\n" }]));
    let mut all = e.problems("أ.dad");
    while all.first().map(|d| d["range"].clone()) != Some(range(0, 5, 0, 10)) {
        all = e.problems("أ.dad");
    }
    e.close();
}

/// مشروع من ٥٠ ملفاً مفتوحة كلها، وكل ملف يستورد ما قبله ويستعمله.
/// نقيس من إرسال الحرف إلى أن تصل أخطاء كل الملفات ويرد الخادم على طلب بعدها.
#[test]
fn answers_fast_in_a_big_project() {
    let _alone = alone();
    let body = |i: usize| {
        let mut s = String::new();
        for n in 0..20 {
            let n = dad_span_digits(n);
            s += &format!("## دالة.\nدالة د{n}(س: صحيح، ص = ٢)\n    متغير ق = [س، ص]\n    لكل ع في ق\n        إذا ع > ٣\n            اطبع(\"كبير {{ع}}\")\n        انتهى\n    انتهى\n    أرجع طول(ق)\nانتهى\n");
        }
        if i > 0 {
            s += &format!("من م{} استورد د٠ باسم سابقة\nاطبع(سابقة(١))\n", i - 1);
        }
        s
    };
    let files: Vec<(String, String)> = (0..50).map(|i| (format!("م{i}.dad"), body(i))).collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (&**a, &**b)).collect();
    let mut e = Editor::open("speed", &files);
    for (name, text) in &files {
        e.write(name, text);
    }
    for (name, _) in &files {
        assert_eq!(e.problems(name).len(), 0, "{name}");
    }
    // خطأ نحوي في أول ملف. ثم توقيع دالة يستعملها الملف الثاني، فيُعاد فحص السلسلة.
    let cases = [
        ("خطأ نحوي", "م0.dad", (2, 4), "متغير", "متغيرر"),
        ("توقيع", "م1.dad", (1, 11), "صحيح", "نص"),
    ];
    for (what, seen_in, (line, col), old, new) in cases {
        let mut times = vec![];
        for n in 0..20 {
            let (from, to) = if n % 2 == 0 { (old, new) } else { (new, old) };
            let end = col + from.chars().count();
            let change = json!([{ "range": range(line, col, line, end), "text": to }]);
            let start = Instant::now();
            e.change("م0.dad", change);
            let all = e.problems(seen_in);
            // الخادم خيط واحد، فلا يرد حتى يرسل أخطاء بقية الملفات.
            let at = e.at("م0.dad", 1, 5);
            e.ask("textDocument/hover", at);
            times.push(start.elapsed());
            assert_eq!(all.is_empty(), n % 2 == 1, "{what}: {all:?}");
        }
        times.sort();
        println!("{what}: الوسيط {:?}، الأبطأ {:?}", times[10], times[19]);
        // الهدف ١٠٠ مللي ثانية في نسخة الإصدار. نسخة التطوير أبطأ، والجهاز قد يكون مشغولاً.
        let limit = if cfg!(debug_assertions) { 2000 } else { 100 };
        assert!(
            times[10] < Duration::from_millis(limit),
            "{what}: {times:?}"
        );
    }
    e.close();
}

/// قياس السرعة والاختبار الذي يشغل كل الأنوية لا يعملان معاً، وإلا قسنا الازدحام.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn dad_span_digits(n: usize) -> String {
    let digit = |c: char| char::from_u32(0x0660 + c.to_digit(10).unwrap_or(0));
    n.to_string().chars().filter_map(digit).collect()
}
