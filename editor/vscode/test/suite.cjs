// يعمل داخل VS Code. كل انتظار ينتهي حين يحدث المطلوب، ومهلته طويلة لجهاز مشغول.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

const work = process.env.DAD_TEST_WORK;

async function until(what, f) {
  const end = Date.now() + 60_000;
  for (;;) {
    const found = await f();
    if (found) return found;
    if (Date.now() > end) throw new Error(`لم يحدث: ${what}`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

async function open(name, text) {
  const file = path.join(work, name);
  fs.writeFileSync(file, text);
  const doc = await vscode.workspace.openTextDocument(file);
  const editor = await vscode.window.showTextDocument(doc);
  return { doc, editor, uri: doc.uri, file };
}

const tests = {
  async "اللغة وأخطاؤها"() {
    const { doc, uri } = await open("خطأ.dad", "متغير العدد = ٥\nاطبع(العد)\n");
    assert.equal(doc.languageId, "dad");
    const [first] = await until("خطأ في الملف", () => {
      const all = vscode.languages.getDiagnostics(uri).filter((d) => d.severity === vscode.DiagnosticSeverity.Error);
      return all.length && all;
    });
    const code = typeof first.code === "object" ? first.code.value : first.code;
    assert.equal(code, "ض٠٣٠١");
    assert.equal(doc.getText(first.range), "العد");
    const fixes = await vscode.commands.executeCommand("vscode.executeCodeActionProvider", uri, first.range);
    assert.ok(fixes.length, "لا إصلاح سريعاً");
    await vscode.workspace.applyEdit(fixes[0].edit);
    await until("زوال الخطأ", () => !vscode.languages.getDiagnostics(uri).some((d) => d.severity === 0));
    assert.match(doc.getText(), /اطبع\(العدد\)/);
    await doc.save();
  },

  async "الإكمال والتعريف والشرح"() {
    const text = "## تجمع عددين.\nدالة جمع(أ، ب)\n    أرجع أ + ب\nانتهى\n\nاطبع(جمع(١، ٢))\n";
    const { doc, uri } = await open("تعريف.dad", text);
    const at = doc.positionAt(text.lastIndexOf("جمع") + 1);
    const [found] = await vscode.commands.executeCommand("vscode.executeDefinitionProvider", uri, at);
    assert.equal((found.targetRange ?? found.range).start.line, 1);
    const [hover] = await vscode.commands.executeCommand("vscode.executeHoverProvider", uri, at);
    assert.match(hover.contents.map((c) => c.value).join(), /تجمع عددين/);
    const list = await vscode.commands.executeCommand("vscode.executeCompletionItemProvider", uri, new vscode.Position(4, 0));
    const labels = list.items.map((i) => (typeof i.label === "string" ? i.label : i.label.label));
    for (const label of ["اطبع", "جمع", "دالة موثقة"]) assert.ok(labels.includes(label), label);
    const names = await vscode.commands.executeCommand("vscode.executeDocumentRenameProvider", uri, at, "اجمع");
    assert.equal(names.get(uri).length, 2);
  },

  async "التنسيق وأرقامه"() {
    const { doc } = await open("تنسيق.dad", "متغير س=1\nاذا س>0\nاطبع(س)\nانتهى\n");
    await vscode.commands.executeCommand("dad.format");
    assert.equal(doc.getText(), "متغير س = ١\nإذا س > ٠\n    اطبع(س)\nانتهى\n");
    // تغيير الإعداد يعيد تشغيل الخادم بنفسه.
    await vscode.workspace.getConfiguration("dad").update("format.digits", "western", true);
    await until("أرقام غربية", async () => {
      await vscode.commands.executeCommand("dad.format");
      return doc.getText().includes("س = 1");
    });
    await doc.save();
  },

  async "الإزاحة أثناء الكتابة"() {
    const { doc, editor } = await open("كتابة.dad", "");
    const type = (text) => vscode.commands.executeCommand("type", { text });
    await type("إذا صح");
    await type("\n");
    await type("اطبع");
    assert.equal(doc.lineAt(1).text, "    اطبع");
    await type("\n");
    // VS Code لا يعدّل الإزاحة قبل أن ينتهي من تلوين الملف، وهذا يحدث في الخلفية.
    let tries = 0;
    await until("رجوع «انتهى» إلى أول الكتلة", async () => {
      tries++;
      await editor.edit((e) => e.replace(doc.lineAt(2).range, "    "));
      editor.selection = new vscode.Selection(2, 4, 2, 4);
      for (const c of "انتهى") await type(c);
      return doc.lineAt(2).text === "انتهى";
    });
    console.log(`عدد المحاولات: ${tries}`);
    editor.selection = new vscode.Selection(1, 0, 1, 0);
    await vscode.commands.executeCommand("editor.action.commentLine");
    assert.match(doc.lineAt(1).text, /^\s*# اطبع/);
    await doc.save();
  },

  async "التشغيل"() {
    const { file } = await open("تشغيل كبير.dad", "استورد ملفات\nملفات.اكتب_نص(\"ناتج.txt\"، \"تم\")\nاخرج(٣)\n");
    const ended = new Promise((done) => vscode.tasks.onDidEndTaskProcess((e) => done(e.exitCode)));
    await vscode.commands.executeCommand("dad.run");
    assert.equal(await ended, 3);
    assert.equal(fs.readFileSync(path.join(path.dirname(file), "ناتج.txt"), "utf8"), "تم");
  },
};

exports.run = async () => {
  // خطأ في التفعيل يظهر هنا لا بعد انتظار طويل.
  await vscode.extensions.getExtension("dad-lang.dad-lang").activate();
  for (const [name, f] of Object.entries(tests)) {
    try {
      await f();
      console.log(`نجح: ${name}`);
    } catch (e) {
      console.error(`فشل: ${name}\n${e.stack}`);
      throw e;
    }
  }
};
