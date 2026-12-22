// محرر ضاد: مكوّن واحد يستعمله الملعب وتطبيق سطح المكتب.
import { closeBracketsKeymap, completionKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, indentUnit } from "@codemirror/language";
import { lintGutter, lintKeymap } from "@codemirror/lint";
import { highlightSelectionMatches, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import {
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { type Movement, movement, rightToLeft } from "./bidi";
import { blockMatching } from "./blocks";
import { dad } from "./lang";
import { theme } from "./theme";
import { eastern, phrases } from "./phrases";

export * from "./backend";
export { type Movement } from "./bidi";
export { pairAt } from "./blocks";
export { dad, dadLanguage } from "./lang";
export { applyEdits, format, languageServer, LspClient, type LspFile, type Transport } from "./lsp";
export { eastern } from "./phrases";

const moving = new Compartment();

export interface Options {
  parent: HTMLElement;
  text: string;
  movement?: Movement;
  /** اسم المحرر لقارئ الشاشة. */
  label?: string;
  extensions?: Extension;
  changed?(text: string): void;
}

/** كل ما في المحرر عدا خادم اللغة. */
export function extensions(o: Omit<Options, "parent" | "text"> = {}): Extension {
  return [
    rightToLeft(),
    moving.of(movement(o.movement ?? "visual")),
    EditorState.phrases.of(phrases),
    EditorView.contentAttributes.of({ "aria-label": o.label ?? "شيفرة ضاد", spellcheck: "false" }),
    lineNumbers({ formatNumber: (n) => eastern(n) }),
    foldGutter({ openText: "⌄", closedText: "‹" }),
    lintGutter(),
    highlightSpecialChars(),
    history(),
    drawSelection(),
    indentUnit.of("    "),
    indentOnInput(),
    bracketMatching(),
    blockMatching(),
    highlightActiveLine(),
    highlightActiveLineGutter(),
    highlightSelectionMatches(),
    dad(),
    theme(),
    EditorView.updateListener.of((u) => {
      if (u.docChanged) o.changed?.(u.state.doc.toString());
    }),
    o.extensions ?? [],
    keymap.of([
      ...closeBracketsKeymap,
      ...completionKeymap,
      ...lintKeymap,
      ...foldKeymap,
      ...searchKeymap,
      ...historyKeymap,
      ...defaultKeymap,
      indentWithTab,
    ]),
  ];
}

export function createEditor(o: Options): EditorView {
  return new EditorView({
    parent: o.parent,
    state: EditorState.create({ doc: o.text, extensions: extensions(o) }),
  });
}

export function setMovement(view: EditorView, kind: Movement) {
  view.dispatch({ effects: moving.reconfigure(movement(kind)) });
}

export function setText(view: EditorView, text: string) {
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: 0 } });
}

/** يضع المؤشر في سطر وعمود يبدآن من ١، كما في رسائل الأخطاء. */
export function goToLine(view: EditorView, line: number, column = 1) {
  const at = view.state.doc.line(Math.min(Math.max(line, 1), view.state.doc.lines));
  view.dispatch({ selection: { anchor: Math.min(at.from + column - 1, at.to) }, scrollIntoView: true });
  view.focus();
}
