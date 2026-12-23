// يربط ملفاً مفتوحاً في المحرر بخادم اللغة.
import {
  autocompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  snippet,
} from "@codemirror/autocomplete";
import { type Action, type Diagnostic, setDiagnostics } from "@codemirror/lint";
import type { ChangeSet, Extension, Text } from "@codemirror/state";
import { EditorView, hoverTooltip, keymap, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { unlessClosed, type LspClient, type Position, type Problem, type Range, type TextEdit } from "./client";
import { markdown } from "./markdown";

export { LspClient, type Transport } from "./client";
export { markdown } from "./markdown";

export function toPosition(doc: Text, at: number): Position {
  const line = doc.lineAt(at);
  return { line: line.number - 1, character: at - line.from };
}

export function toOffset(doc: Text, p: Position): number {
  if (p.line >= doc.lines) return doc.length;
  const line = doc.line(p.line + 1);
  return Math.min(line.from + p.character, line.to);
}

const span = (doc: Text, r: Range) => ({ from: toOffset(doc, r.start), to: toOffset(doc, r.end) });

/** التغييرات كما يريدها البروتوكول: كل واحد على النص بعد الذي قبله، فنبدأ من آخر الملف. */
export function toChanges(changes: ChangeSet, before: Text): { range: Range; text: string }[] {
  const all: { range: Range; text: string }[] = [];
  changes.iterChanges((from, to, _a, _b, text) => {
    all.unshift({ range: { start: toPosition(before, from), end: toPosition(before, to) }, text: text.toString() });
  });
  return all;
}

/** قالب LSP إلى قالب CodeMirror، وفيه آخر مكان للمؤشر ${} لا $0. */
export function toSnippet(text: string): string {
  return text
    .replace(/\$\{0\}|\$0/g, "${999}")
    .replace(/\$(\d+)/g, "${$1}");
}

const KINDS: Record<number, string> = {
  2: "method", 3: "function", 5: "property", 6: "variable", 7: "class", 9: "namespace", 10: "property",
  14: "keyword", 15: "text", 21: "constant",
};

const SEVERITY = { 1: "error", 2: "warning", 3: "info", 4: "hint" } as const;

export interface LspFile {
  client: LspClient;
  uri: string;
}

/** يطبق تعديلات الخادم دفعة واحدة، فيتراجع عنها المستخدم مرة واحدة. */
export function applyEdits(view: EditorView, edits: TextEdit[], event: string) {
  const { doc } = view.state;
  view.dispatch({
    changes: edits.map((e) => ({ ...span(doc, e.range), insert: e.newText })),
    userEvent: event,
  });
}

export async function format(view: EditorView, { client, uri }: LspFile): Promise<boolean> {
  const doc = view.state.doc;
  const options = { tabSize: 4, insertSpaces: true };
  const edits = await client.ask<TextEdit[] | null>("textDocument/formatting", { textDocument: { uri }, options });
  // كتب المستخدم أثناء الانتظار، فالأماكن لم تعد صحيحة.
  if (!edits?.length || view.state.doc !== doc) return false;
  applyEdits(view, edits, "input.format");
  return true;
}

export function languageServer(file: LspFile): Extension {
  const { client, uri } = file;
  const document = { textDocument: { uri } };

  const sync = ViewPlugin.fromClass(
    class {
      version = 1;
      open = false;

      constructor(readonly view: EditorView) {
        client.on("textDocument/publishDiagnostics", (p) => {
          if (p.uri === uri && this.open) this.show(p.diagnostics);
        });
        void client.ready.then(() => {
          const text = this.view.state.doc.toString();
          client.tell("textDocument/didOpen", {
            textDocument: { uri, languageId: "dad", version: this.version, text },
          });
          this.open = true;
        }).catch(unlessClosed);
      }

      update(u: ViewUpdate) {
        if (!u.docChanged || !this.open) return;
        const textDocument = { uri, version: ++this.version };
        const contentChanges = toChanges(u.changes, u.startState.doc);
        client.tell("textDocument/didChange", { textDocument, contentChanges });
      }

      show(problems: Problem[]) {
        const doc = this.view.state.doc;
        const all = problems.map((p): Diagnostic => {
          const at = span(doc, p.range);
          return {
            ...at,
            severity: SEVERITY[p.severity ?? 1],
            source: p.code === undefined ? undefined : String(p.code),
            message: p.message,
            actions: [],
          };
        });
        all.sort((a, b) => a.from - b.from);
        this.view.dispatch(setDiagnostics(this.view.state, all));
        this.fixes(problems, all).catch(unlessClosed);
      }

      /** أزرار الإصلاح تصل بعد الأخطاء، فنعيد عرض الأخطاء ومعها أزرارها. */
      async fixes(problems: Problem[], shown: Diagnostic[]) {
        if (!problems.length) return;
        const doc = this.view.state.doc;
        const range = { start: toPosition(doc, 0), end: toPosition(doc, doc.length) };
        const context = { diagnostics: problems, only: ["quickfix"] };
        const found = await client.ask<any[] | null>("textDocument/codeAction", { ...document, range, context });
        if (!found?.length || this.view.state.doc !== doc) return;
        for (const f of found) {
          const at = f.diagnostics?.[0] as Problem | undefined;
          const edits: TextEdit[] | undefined = f.edit?.changes?.[uri];
          if (!at || !edits) continue;
          const where = span(doc, at.range);
          const owner = shown.find((d) => d.from === where.from && d.source === String(at.code));
          const apply: Action = { name: f.title, apply: (view) => applyEdits(view, edits, "input.fix") };
          if (owner) owner.actions = [...(owner.actions ?? []), apply];
        }
        this.view.dispatch(setDiagnostics(this.view.state, shown));
      }

      destroy() {
        if (this.open) client.tell("textDocument/didClose", document);
      }
    },
  );

  const complete = async (cx: CompletionContext): Promise<CompletionResult | null> => {
    const word = cx.matchBefore(/[\p{L}\p{M}\p{N}_]+/u);
    const dot = cx.matchBefore(/\./);
    if (!word && !dot && !cx.explicit) return null;
    await client.ready;
    const position = toPosition(cx.state.doc, cx.pos);
    const got = await client.ask<any>("textDocument/completion", { ...document, position });
    const items: any[] = Array.isArray(got) ? got : (got?.items ?? []);
    if (!items.length || cx.aborted) return null;
    const at = items[0].textEdit ? span(cx.state.doc, items[0].textEdit.range) : { from: word?.from ?? cx.pos };
    const options = items.map((i, n): Completion => {
      const text: string = i.textEdit?.newText ?? i.insertText ?? i.label;
      return {
        label: i.label,
        detail: i.detail,
        type: KINDS[i.kind] ?? "text",
        // ترتيب الخادم هو الترتيب.
        boost: Math.max(-99, 99 - n),
        info: i.documentation ? () => markdown(i.documentation.value ?? i.documentation) : undefined,
        apply: i.insertTextFormat === 2 ? snippet(toSnippet(text)) : text,
      };
    });
    // الخادم طابق على الشكل الموحد: «اطب» تعطي «أطب…»، فلا نصفّي مرة أخرى.
    return { from: at.from, options, filter: false };
  };

  const about = hoverTooltip(async (view, pos) => {
    await client.ready;
    const doc = view.state.doc;
    const got = await client.ask<any>("textDocument/hover", { ...document, position: toPosition(doc, pos) });
    if (!got || view.state.doc !== doc) return null;
    const at = got.range ? span(doc, got.range) : { from: pos, to: pos };
    return { pos: at.from, end: at.to, above: true, create: () => ({ dom: markdown(got.contents.value ?? got.contents) }) };
  });

  const goTo = (view: EditorView): boolean => {
    const position = toPosition(view.state.doc, view.state.selection.main.head);
    void client.ask<any>("textDocument/definition", { ...document, position }).then((got) => {
      const place = Array.isArray(got) ? got[0] : got;
      if (place?.uri !== uri) return;
      view.dispatch({ selection: { anchor: toOffset(view.state.doc, place.range.start) }, scrollIntoView: true });
    }).catch(unlessClosed);
    return true;
  };

  return [
    sync,
    autocompletion({ override: [complete], activateOnTyping: true }),
    about,
    keymap.of([
      { key: "F12", run: goTo },
      { key: "Shift-Alt-f", run: (view) => (void format(view, file), true) },
    ]),
  ];
}
