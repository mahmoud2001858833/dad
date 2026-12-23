// @vitest-environment jsdom
import { diagnosticCount, forEachDiagnostic, type Diagnostic } from "@codemirror/lint";
import { ChangeSet, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, describe, expect, test } from "vitest";
import { createEditor, format, languageServer, LspClient } from "../src";
import { toChanges, toOffset, toPosition, toSnippet, markdown } from "../src/lsp";
import { hasDad, native } from "./native";

test("الأماكن بوحدات UTF-16", () => {
  const doc = Text.of(["أ😀ب", "ج"]);
  expect(toPosition(doc, 3)).toEqual({ line: 0, character: 3 });
  expect(toOffset(doc, { line: 1, character: 1 })).toBe(6);
  expect(toOffset(doc, { line: 0, character: 99 })).toBe(4);
  expect(toOffset(doc, { line: 9, character: 0 })).toBe(6);
});

test("تغييران معاً يُرسلان من الآخر إلى الأول", () => {
  const doc = Text.of(["أ ب ج"]);
  const set = ChangeSet.of([{ from: 0, to: 1, insert: "ألف" }, { from: 4, to: 5, insert: "جيم" }], doc.length);
  expect(toChanges(set, doc).map((c) => c.text)).toEqual(["جيم", "ألف"]);
});

test("القوالب", () => {
  expect(toSnippet("إذا ${1:الشرط}\n\t$2\nوإلا\n\t$0\nانتهى")).toBe("إذا ${1:الشرط}\n\t${2}\nوإلا\n\t${999}\nانتهى");
});

test("Markdown لا يحقن HTML", () => {
  const el = markdown("**عنوان** `س`\n\n```dad\nاطبع(<b>)\n```\n<img src=x onerror=1>");
  expect(el.querySelector("img")).toBeNull();
  expect(el.querySelector("pre")?.textContent).toBe("اطبع(<b>)");
  expect(el.querySelector("code")?.textContent).toBe("س");
});

test("الإغلاق قبل وصول الجواب ليس خطأ", async () => {
  // خادم يرسل خطأ، ولا يجيب عن سؤال أزرار الإصلاح.
  const uri = "file:///a.dad";
  let receive = (_: string) => {};
  const asked: string[] = [];
  const range = { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } };
  const client = new LspClient({
    listen: (f) => (receive = f),
    close: () => {},
    send(text) {
      const m = JSON.parse(text);
      asked.push(m.method);
      if (m.method === "initialize") queueMicrotask(() => receive(JSON.stringify({ id: m.id, result: {} })));
    },
  });
  const failed: unknown[] = [];
  const note = (e: unknown) => failed.push(e);
  process.on("unhandledRejection", note);
  const view = createEditor({ parent: document.body, text: "س", extensions: languageServer({ client, uri }) });
  await client.ready;
  const params = { uri, diagnostics: [{ range, message: "خطأ" }] };
  receive(JSON.stringify({ method: "textDocument/publishDiagnostics", params }));
  expect(asked).toContain("textDocument/codeAction");
  view.destroy();
  client.close();
  await new Promise((r) => setTimeout(r, 20));
  process.off("unhandledRejection", note);
  expect(failed).toEqual([]);
});

describe.skipIf(!hasDad)("مع `dad lsp` الحقيقي", () => {
  let view: EditorView | undefined;
  let client: LspClient | undefined;
  afterEach(() => {
    view?.destroy();
    client?.close();
  });
  const uri = "file:///%D8%A8%D8%B1%D9%86%D8%A7%D9%85%D8%AC.dad";
  const open = (text: string) => {
    client = new LspClient(native());
    const parent = document.body.appendChild(document.createElement("div"));
    view = createEditor({ parent, text, extensions: languageServer({ client, uri }) });
    return view;
  };
  const until = async (ok: () => boolean) => {
    for (let i = 0; i < 200; i++) {
      if (ok()) return;
      await new Promise((r) => setTimeout(r, 25));
    }
    throw new Error("لم يحدث ما ننتظره");
  };
  const problems = (v: EditorView) => {
    const all: Diagnostic[] = [];
    forEachDiagnostic(v.state, (d) => all.push(d));
    return all;
  };

  test("الأخطاء تظهر ومعها زر الإصلاح، وتختفي بعده", async () => {
    const v = open('متغير الاسم = "سلمى"\nاطبع(الاسن)\n');
    await until(() => problems(v).some((d) => d.actions?.length));
    const [d] = problems(v);
    expect(d.source).toBe("ض٠٣٠١");
    expect(v.state.sliceDoc(d.from, d.to)).toBe("الاسن");
    d.actions![0].apply(v, d.from, d.to);
    expect(v.state.doc.line(2).text).toBe("اطبع(الاسم)");
    await until(() => diagnosticCount(v.state) === 0);
  });

  test("الكتابة تصل إلى الخادم أولاً بأول", async () => {
    const v = open("اطبع(١)\n");
    await client!.ready;
    v.dispatch({ changes: [{ from: 5, to: 6, insert: "س" }, { from: 8, insert: "متغير س = ٢\n" }] });
    v.dispatch({ changes: { from: 0, insert: "متغير س = ١\n" } });
    await until(() => diagnosticCount(v.state) > 0);
    expect(problems(v).some((d) => /س/.test(d.message))).toBe(true);
  });

  test("التنسيق", async () => {
    const v = open("إذا صح\nاطبع(1+2)\nانتهى\n");
    await client!.ready;
    expect(await format(v, { client: client!, uri })).toBe(true);
    expect(v.state.doc.toString()).toBe("إذا صح\n    اطبع(١ + ٢)\nانتهى\n");
  });
});
