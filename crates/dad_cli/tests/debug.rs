//! اختبارات المنقّح: نشغّل `dad debug` كما يشغّله المحرر، ونكلمه ببروتوكول DAP.

mod common;

use common::{Scratch, Timed, LIMIT};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

/// محرر صغير يعمل على ملف `م.dad` في مجلد مؤقت.
struct Editor {
    child: Timed,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    next: i64,
    dir: Scratch,
    /// أحداث وصلت ولم يسأل عنها الاختبار بعد.
    events: Vec<Value>,
    /// كل ما طُبع: (الفئة، النص).
    printed: Vec<(String, String)>,
}

/// ما يظهر عند الوقوف: (السبب، السطر، الدالة).
type Stop = (String, u64, String);

impl Editor {
    fn new(name: &str, src: &str) -> Editor {
        Self::with(name, &[("م.dad", src)])
    }

    fn with(name: &str, files: &[(&str, &str)]) -> Editor {
        let dir = Scratch::new(&format!("debug-{name}"));
        for (file, src) in files {
            std::fs::write(dir.0.join(file), src).expect("ملف مؤقت");
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_dad"));
        command
            .arg("debug")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let (child, pipes) = Timed::spawn(&mut command, LIMIT);
        Editor {
            child,
            input: pipes.input,
            output: BufReader::new(pipes.out.expect("stdout")),
            next: 0,
            dir,
            events: vec![],
            printed: vec![],
        }
    }

    fn path(&self, file: &str) -> String {
        self.dir.0.join(file).display().to_string()
    }

    fn send(&mut self, command: &str, args: Value) -> i64 {
        self.next += 1;
        let m = json!({ "seq": self.next, "type": "request", "command": command,
                        "arguments": args });
        let m = m.to_string();
        let to = self.input.as_mut().expect("الإدخال مغلق");
        write!(to, "Content-Length: {}\r\n\r\n{m}", m.len()).expect("كتابة");
        to.flush().expect("كتابة");
        self.next
    }

    fn read(&mut self) -> Value {
        let mut size = 0;
        loop {
            let mut line = String::new();
            let n = self.output.read_line(&mut line).expect("قراءة");
            assert!(n > 0, "أغلق المنقّح. طُبع: {:?}", self.printed);
            match line.trim_end().split_once(": ") {
                Some((_, n)) => size = n.parse().expect("طول"),
                None => break,
            }
        }
        let mut body = vec![0; size];
        self.output.read_exact(&mut body).expect("قراءة");
        serde_json::from_slice(&body).expect("ما طبعه البرنامج اختلط بالبروتوكول")
    }

    fn keep(&mut self, m: Value) {
        if m["event"] == "output" {
            let text = |v: &Value| v.as_str().expect("نص").to_owned();
            let b = &m["body"];
            self.printed
                .push((text(&b["category"]), text(&b["output"])));
        } else {
            self.events.push(m);
        }
    }

    fn response(&mut self, id: i64) -> Value {
        loop {
            let m = self.read();
            if m["type"] == "response" && m["request_seq"] == id {
                return m;
            }
            assert_eq!(m["type"], "event", "رد لا ننتظره: {m}");
            self.keep(m);
        }
    }

    fn ask(&mut self, command: &str, args: Value) -> Value {
        let id = self.send(command, args);
        let m = self.response(id);
        assert_eq!(m["success"], true, "{command}: {m}");
        m["body"].clone()
    }

    /// طلب ننتظر رفضه، ونرجع سببه.
    fn refused(&mut self, command: &str, args: Value) -> String {
        let id = self.send(command, args);
        let m = self.response(id);
        assert_eq!(m["success"], false, "{command}: {m}");
        m["message"].as_str().expect("سبب").to_owned()
    }

    fn event(&mut self, name: &str) -> Value {
        loop {
            if let Some(i) = self.events.iter().position(|m| m["event"] == name) {
                return self.events.remove(i)["body"].take();
            }
            let m = self.read();
            self.keep(m);
        }
    }

    fn launch(&mut self, more: Value) {
        let hello = self.ask(
            "initialize",
            json!({ "linesStartAt1": true, "columnsStartAt1": true }),
        );
        assert_eq!(hello["supportsConditionalBreakpoints"], true);
        let mut args = json!({ "program": self.path("م.dad"), "cwd": self.dir.0 });
        for (k, v) in more.as_object().expect("كائن") {
            args[k] = v.clone();
        }
        self.ask("launch", args);
        self.event("initialized");
    }

    fn points(&mut self, file: &str, all: Value) -> Value {
        let source = json!({ "path": self.path(file) });
        let args = json!({ "source": source, "breakpoints": all });
        self.ask("setBreakpoints", args)["breakpoints"].take()
    }

    /// يبدأ بنقاط توقف في هذه الأسطر من `م.dad`.
    fn start(&mut self, points: Value) {
        self.launch(json!({}));
        let set = self.points("م.dad", points);
        for p in set.as_array().expect("قائمة") {
            assert_eq!(p["verified"], true, "{p}");
        }
        self.ask(
            "setExceptionBreakpoints",
            json!({ "filters": ["uncaught"] }),
        );
        self.ask("configurationDone", json!({}));
    }

    fn stopped(&mut self) -> Stop {
        let why = self.event("stopped")["reason"].clone();
        let top = self.frames().remove(0);
        let text = |v: &Value| v.as_str().expect("نص").to_owned();
        (
            text(&why),
            top["line"].as_u64().unwrap(),
            text(&top["name"]),
        )
    }

    fn at(&mut self, why: &str, line: u64) {
        let (w, l, name) = self.stopped();
        assert_eq!((w.as_str(), l), (why, line), "في {name}");
    }

    fn go(&mut self, how: &str) {
        self.ask(how, json!({ "threadId": 1 }));
    }

    fn frames(&mut self) -> Vec<Value> {
        let b = self.ask("stackTrace", json!({ "threadId": 1 }));
        b["stackFrames"].as_array().expect("إطارات").clone()
    }

    /// ما في المجموعة رقم `i` من متغيرات الإطار الأعلى، ورقمها.
    fn scope(&mut self, i: usize) -> (Vec<(String, String)>, Value) {
        let top = self.frames().remove(0)["id"].clone();
        let all = self.ask("scopes", json!({ "frameId": top }));
        let id = all["scopes"][i]["variablesReference"].clone();
        let shown = self.inside(&id);
        let shown = shown.iter().map(|v| {
            let text = |v: &Value| v.as_str().expect("نص").to_owned();
            (text(&v["name"]), text(&v["value"]))
        });
        (shown.collect(), id)
    }

    fn inside(&mut self, id: &Value) -> Vec<Value> {
        let b = self.ask("variables", json!({ "variablesReference": id }));
        b["variables"].as_array().expect("متغيرات").clone()
    }

    fn eval(&mut self, text: &str) -> String {
        let b = self.ask(
            "evaluate",
            json!({ "expression": text, "context": "watch" }),
        );
        b["result"].as_str().expect("نص").to_owned()
    }

    /// ينتظر نهاية البرنامج، ويرجع رمز خروجه وما طبعه في هذه الفئة.
    fn finish(&mut self, category: &str) -> (i64, String) {
        let code = self.event("exited")["exitCode"].as_i64().expect("رمز");
        self.event("terminated");
        self.ask("disconnect", json!({}));
        assert!(self.child.wait().success());
        assert!(!self.child.late());
        let all = self.printed.iter().filter(|(c, _)| c == category);
        (code, all.map(|(_, t)| t.as_str()).collect())
    }
}

const SUM: &str = "\
دالة مجموع(قائمة)
    متغير م = ٠
    لكل ع في قائمة
        م = م + ع
    انتهى
    أرجع م
انتهى
متغير زيادة = ١٠
اطبع(مجموع([١، ٢، ٣]))
اطبع(زيادة)
";

fn names(all: &[(String, String)]) -> Vec<(&str, &str)> {
    all.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect()
}

#[test]
fn stops_steps_and_shows_values() {
    let mut e = Editor::new("steps", SUM);
    e.start(json!([{ "line": 4 }]));
    assert_eq!(e.stopped(), ("breakpoint".into(), 4, "مجموع".into()));
    let (locals, _) = e.scope(0);
    let wanted = [("قائمة", "[١، ٢، ٣]"), ("م", "٠"), ("ع", "١")];
    assert_eq!(names(&locals), wanted);
    let (globals, _) = e.scope(1);
    assert_eq!(names(&globals), [("زيادة", "١٠")]);
    let main = &e.frames()[1];
    assert_eq!(main["line"], 9);
    assert_eq!(main["name"], "البرنامج الرئيسي");
    e.points("م.dad", json!([]));
    e.go("next");
    e.at("step", 4);
    assert_eq!(e.eval("م"), "١");
    assert_eq!(e.eval("\"م = {م + ١}\" # تعليق"), "\"م = ٢\"");
    e.go("stepOut");
    e.at("step", 10);
    e.go("next");
    assert_eq!(e.finish("stdout"), (0, "٦\n١٠\n".into()));
}

#[test]
fn steps_into_and_over_calls() {
    let mut e = Editor::new("into", SUM);
    e.launch(json!({ "stopOnEntry": true }));
    e.ask("configurationDone", json!({}));
    e.at("entry", 8);
    e.go("next");
    e.at("step", 9);
    e.go("stepIn");
    assert_eq!(e.stopped(), ("step".into(), 2, "مجموع".into()));
    e.go("stepOut");
    e.at("step", 10);
    e.go("continue");
    assert_eq!(e.finish("stdout").0, 0);
}

#[test]
fn conditions_counts_and_log_points() {
    let mut e = Editor::new("conditions", SUM);
    e.start(json!([
        { "line": 4, "condition": "ع == ٢ و زيادة > ٥" },
        { "line": 6, "logMessage": "المجموع {م} من {طول(قائمة)} و{غريب}" },
    ]));
    e.at("breakpoint", 4);
    assert_eq!(e.eval("ع"), "٢");
    e.go("continue");
    let (code, log) = e.finish("console");
    assert_eq!(code, 0);
    assert_eq!(log, "المجموع ٦ من ٣ و<المتغير «غريب» غير معرّف>\n");

    let mut e = Editor::new("counts", SUM);
    e.start(json!([{ "line": 4, "hitCondition": ">=٣" }]));
    e.at("breakpoint", 4);
    assert_eq!(e.eval("ع"), "٣");
    e.go("continue");
    e.finish("stdout");

    // شرط لا يصلح يوقف ويقول لماذا.
    let mut e = Editor::new("bad-condition", SUM);
    e.start(json!([{ "line": 4, "condition": "ع + ١" }]));
    e.at("breakpoint", 4);
    e.points("م.dad", json!([]));
    e.go("continue");
    let (_, said) = e.finish("console");
    assert_eq!(said.lines().count(), 1, "{said}");
    assert!(said.contains("ناتجه ٢"), "{said}");
}

#[test]
fn points_move_to_the_next_statement() {
    let src =
        "# تعليق\n\nمتغير س = ١\nإذا س == ٢\n    اطبع(١)\nوإلا إذا س == ١\n    اطبع(٢)\nانتهى\n\n";
    let mut e = Editor::new("moves", src);
    e.launch(json!({}));
    let set = e.points(
        "م.dad",
        json!([{ "line": 1 }, { "line": 6 }, { "line": 8 },
               { "line": 3, "hitCondition": "كثيراً" }]),
    );
    assert_eq!(set[0]["line"], 3);
    assert_eq!(set[1]["line"], 6);
    for bad in [&set[2], &set[3]] {
        assert_eq!(bad["verified"], false);
        assert!(bad["message"].is_string());
    }
    let other = e.points("غيره.dad", json!([{ "line": 1 }]));
    assert_eq!(other[0]["verified"], false);
    e.ask("configurationDone", json!({}));
    e.at("breakpoint", 3);
    e.go("continue");
    e.at("breakpoint", 6);
    e.go("continue");
    assert_eq!(e.finish("stdout"), (0, "٢\n".into()));
}

#[test]
fn evaluates_and_changes_values() {
    let src = "\
صنف نقطة
    دالة بناء(ذات، س)
        ذات.س = س
    انتهى
    دالة ضعف(ذات)
        أرجع ذات.س * ٢
    انتهى
انتهى
دالة جرّب(ن، قا)
    متغير كبير = ٥
    دالة داخلية()
        أرجع كبير + ن.س
    انتهى
    أرجع داخلية()
انتهى
اطبع(جرّب(نقطة(٣)، {\"أ\": [١، ٢]}))
";
    let mut e = Editor::new("values", src);
    e.start(json!([{ "line": 12 }, { "line": 14 }]));
    e.at("breakpoint", 14);
    assert_eq!(e.eval("ن.ضعف() + قا[\"أ\"][١]"), "٨");
    // تعابير بأسماء لها داخل التعبير نفسه.
    assert_eq!(e.eval("[ك * كبير لكل ك في قا[\"أ\"]]"), "[٥، ١٠]");
    assert_eq!(
        e.refused("evaluate", json!({ "expression": "مفقود" })),
        "المتغير «مفقود» غير معرّف"
    );
    assert_eq!(
        e.refused("evaluate", json!({ "expression": "١ / ٠" })),
        "قسمة على صفر"
    );
    e.refused("evaluate", json!({ "expression": "إذا صح" }));
    e.refused("evaluate", json!({ "expression": "١ +" }));

    // الشجرة: ندخل القاموس ثم القائمة، ونغيّر عنصراً فيها.
    let (_, locals) = e.scope(0);
    let all = e.inside(&locals);
    let of = |all: &[Value], name: &str| {
        let found = all.iter().find(|v| v["name"] == name);
        found.unwrap_or_else(|| panic!("{name}: {all:?}")).clone()
    };
    let dict = of(&all, "قا");
    let list = of(&e.inside(&dict["variablesReference"]), "[\"أ\"]");
    assert_eq!(list["evaluateName"], "قا[\"أ\"]");
    let set = |id: &Value, name: &str, value: &str| json!({ "variablesReference": id, "name": name, "value": value });
    let id = &list["variablesReference"];
    let new = e.ask("setVariable", set(id, "[١]", "كبير * ٢"));
    assert_eq!(new["value"], "١٠");
    assert_eq!(e.eval("قا"), "{\"أ\": [١، ١٠]}");
    let point = of(&all, "ن");
    e.ask("setVariable", set(&point["variablesReference"], "س", "٧"));
    e.ask("setVariable", set(&locals, "كبير", "١٠٠"));
    e.go("continue");

    // المتغير الملتقط من الدالة الكبيرة يُرى ويُغيَّر من الداخلية.
    e.at("breakpoint", 12);
    let (seen, _) = e.scope(0);
    assert!(names(&seen).contains(&("كبير", "١٠٠")), "{seen:?}");
    assert_eq!(e.eval("كبير = ٢٠٠"), "٢٠٠");
    e.go("continue");
    assert_eq!(e.finish("stdout"), (0, "٢٠٧\n".into()));
}

#[test]
fn pages_long_lists() {
    let src = "متغير ق = قائمة(مدى(٥٠٠))\nاطبع(طول(ق))\n";
    let mut e = Editor::new("pages", src);
    e.start(json!([{ "line": 2 }]));
    e.at("breakpoint", 2);
    let (all, id) = e.scope(0);
    assert!(all[0].1.ends_with("١٩، … العدد ٥٠٠]"), "{all:?}");
    let list = e.inside(&id).remove(0);
    assert_eq!(list["indexedVariables"], 500);
    let args = json!({ "variablesReference": list["variablesReference"],
                       "filter": "indexed", "start": 100, "count": 2 });
    let some = e.ask("variables", args)["variables"].take();
    assert_eq!(some.as_array().unwrap().len(), 2);
    assert_eq!(some[0]["name"], "[١٠٠]");
    assert_eq!(some[0]["value"], "١٠٠");
    e.go("continue");
    e.finish("stdout");
}

#[test]
fn stops_at_errors_nobody_catches() {
    let src = "\
دالة خطر()
    حاول
        أرجع ١ / ٠
    التقط خطأ_مفتاح
        اطبع(\"لا\")
    أخيراً
        اطبع(\"نهاية\")
    انتهى
انتهى
حاول
    اطبع([١][٥])
التقط خطأ_بحث
    اطبع(\"ملتقط\")
انتهى
خطر()
";
    let mut e = Editor::new("errors", src);
    e.start(json!([]));
    // يقف حيث وقع الخطأ، والقيم في مكانها، لا بعد أن ينهار كل شيء.
    e.at("exception", 3);
    let info = e.ask("exceptionInfo", json!({ "threadId": 1 }));
    assert_eq!(info["exceptionId"], "خطأ_قسمة_على_صفر");
    e.go("continue");
    let (code, err) = e.finish("stderr");
    assert_eq!(code, 1);
    assert!(err.contains("ض٠٤٠٢") && err.contains("السطر ٣"), "{err}");

    let mut e = Editor::new("every-error", src);
    e.launch(json!({}));
    let all = json!({ "filters": ["all", "uncaught"] });
    e.ask("setExceptionBreakpoints", all);
    e.ask("configurationDone", json!({}));
    e.at("exception", 11);
    e.go("continue");
    e.at("exception", 3);
    e.go("continue");
    assert_eq!(e.finish("stdout"), (1, "ملتقط\nنهاية\n".into()));
}

#[test]
fn errors_through_library_calls_stop_once() {
    let src = "\
دالة سيئة(س)
    ارفع خطأ_قيمة(\"قيمة سيئة\")
انتهى
قائمة(خريطة(سيئة، [١، ٢]))
";
    let mut e = Editor::new("through", src);
    e.start(json!([]));
    e.at("exception", 2);
    e.go("continue");
    let (code, err) = e.finish("stderr");
    assert_eq!(code, 1);
    assert!(err.contains("قيمة سيئة"), "{err}");
}

#[test]
fn program_reads_input_from_the_console() {
    let src = "متغير س = اقرأ(\"الاسم؟ \")\nاطبع(\"أهلاً {س}\")\nاطبع(اقرأ())\n";
    let mut e = Editor::new("input", src);
    e.start(json!([]));
    for text in ["ليلى", "٥ + ٥"] {
        while !e.printed.last().is_some_and(|(c, _)| c == "console") {
            let m = e.read();
            e.keep(m);
        }
        e.printed.retain(|(c, _)| c != "console");
        let args = json!({ "expression": text, "context": "repl" });
        assert_eq!(e.ask("evaluate", args)["result"], "");
    }
    assert_eq!(e.finish("stdout"), (0, "الاسم؟ أهلاً ليلى\n٥ + ٥\n".into()));
}

#[test]
fn pauses_and_ends_a_running_program() {
    let src = "متغير س = ٠\nطالما صح\n    س += ١\nانتهى\n";
    let mut e = Editor::new("pause", src);
    e.start(json!([]));
    let why = e.refused("evaluate", json!({ "expression": "س" }));
    assert!(why.contains("يعمل الآن"), "{why}");
    e.ask("pause", json!({ "threadId": 1 }));
    let (why, line, _) = e.stopped();
    assert_eq!(why, "pause");
    assert!((1..=3).contains(&line));
    e.go("continue");
    e.ask("terminate", json!({}));
    assert_eq!(e.finish("stdout").0, 130);

    // حساب لا ينتهي في وحدة التنقيح: الإيقاف يوقفه وحده، والبرنامج باقٍ مكانه.
    let src = "دالة أبداً()\n    طالما صح\n    انتهى\nانتهى\nاطبع(١)\n";
    let mut e = Editor::new("endless", src);
    e.start(json!([{ "line": 5 }]));
    e.at("breakpoint", 5);
    let id = e.send("evaluate", json!({ "expression": "أبداً()" }));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let stop = e.send("pause", json!({ "threadId": 1 }));
    // الردان من خيطين، فقد يسبق أي منهما.
    let mut answers = std::collections::HashMap::new();
    while answers.len() < 2 {
        let m = e.read();
        match m["request_seq"].as_i64() {
            Some(n) if m["type"] == "response" => drop(answers.insert(n, m)),
            _ => e.keep(m),
        }
    }
    assert_eq!(answers[&stop]["success"], true);
    assert_eq!(answers[&id]["message"], "أُوقف الحساب");
    assert_eq!(e.eval("١ + ١"), "٢");
    e.go("continue");
    assert_eq!(e.finish("stdout"), (0, "١\n".into()));
}

#[test]
fn modules_and_the_library() {
    let main = "من أداة استورد ضاعف\nمن أدوات_دوال استورد ذاكرة_مؤقتة\nاطبع(ضاعف(٤))\nاطبع(ذاكرة_مؤقتة(جمع)(١، ٢))\nدالة جمع(أ، ب)\n    أرجع أ + ب\nانتهى\n";
    let files = [
        ("م.dad", main),
        ("أداة.dad", "دالة ضاعف(س)\n    أرجع س * ٢\nانتهى\n"),
    ];
    let mut e = Editor::with("modules", &files);
    e.launch(json!({}));
    let set = e.points("أداة.dad", json!([{ "line": 2 }]));
    assert_eq!(set[0]["verified"], true);
    e.points("م.dad", json!([{ "line": 6 }]));
    e.ask("configurationDone", json!({}));
    e.at("breakpoint", 2);
    let path = e.frames()[0]["source"]["path"].clone();
    assert_eq!(path, e.path("أداة.dad"));
    e.go("continue");
    e.at("breakpoint", 6);
    // إطار المكتبة القياسية يُعرض نصه من عندنا.
    let library = e.frames().remove(1);
    let id = &library["source"]["sourceReference"];
    let text = e.ask("source", json!({ "sourceReference": id }));
    assert!(text["content"].as_str().unwrap().contains("ذاكرة_مؤقتة"));
    e.go("continue");
    assert_eq!(e.finish("stdout"), (0, "٨\n٣\n".into()));
}

#[test]
fn workers_do_not_break_the_protocol() {
    let src = "\
استورد توازي
دالة عمل(س)
    اطبع(\"عامل\")
    أرجع س * س
انتهى
اطبع(قائمة(توازي.مجمع_عمال(٢).خريطة(عمل، [١، ٢، ٣])))
";
    let mut e = Editor::new("workers", src);
    e.start(json!([]));
    let (code, out) = e.finish("stdout");
    assert_eq!(code, 0);
    assert_eq!(out.matches("عامل").count(), 3, "{out}");
    assert!(out.ends_with("[١، ٤، ٩]\n"), "{out}");
}

#[test]
fn async_programs() {
    let src = "\
استورد متزامن
غير_متزامن دالة عمل(س)
    انتظر متزامن.نم(٠٫٠١)
    ارفع خطأ_قيمة(\"فشل\")
انتهى
غير_متزامن دالة رئيسية()
    حاول
        انتظر عمل(١)
    التقط خطأ_قيمة
        اطبع(\"ملتقط\")
    انتهى
    انتظر عمل(٢)
انتهى
متزامن.شغّل(رئيسية())
";
    let mut e = Editor::new("async", src);
    e.start(json!([{ "line": 10 }]));
    e.at("breakpoint", 10);
    e.go("continue");
    e.at("exception", 4);
    assert_eq!(e.eval("س"), "٢");
    e.go("continue");
    assert_eq!(e.finish("stdout"), (1, "ملتقط\n".into()));
}

#[test]
fn refuses_what_cannot_start() {
    let mut e = Editor::new("broken", "متغير س = \n");
    e.ask("initialize", json!({}));
    let args = json!({ "program": e.path("م.dad") });
    let why = e.refused("launch", args);
    assert!(why.starts_with("في البرنامج خطأ"), "{why}");
    let (_, shown) = &e.printed[0];
    assert!(shown.contains("السطر ١"), "{shown}");
    let args = json!({ "program": e.path("مفقود.dad") });
    e.refused("launch", args);
    e.refused("launch", json!({}));
    e.refused("شيء", json!({}));
    e.ask("disconnect", json!({}));
    assert!(e.child.wait().success());

    // المحرر أُغلق دون وداع: العملية لا تبقى.
    let mut e = Editor::new("closed", "طالما صح\nانتهى\n");
    e.start(json!([]));
    e.input = None;
    e.child.wait();
    assert!(!e.child.late());
}

#[test]
fn runs_without_debugging() {
    let mut e = Editor::new("plain", "استورد نظام\nاطبع(نظام.معاملات)\nنظام.اخرج(٣)\n");
    e.launch(json!({ "noDebug": true, "args": ["أ", "ب"] }));
    let set = e.points("م.dad", json!([{ "line": 2 }]));
    assert_eq!(set[0]["verified"], false);
    e.ask("configurationDone", json!({}));
    assert_eq!(e.finish("stdout"), (3, "[\"أ\"، \"ب\"]\n".into()));
}
