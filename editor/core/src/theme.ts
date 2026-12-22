// الألوان من متغيرات CSS في style.css، فالداكن والفاتح يتبدلان بلا إعادة بناء المحرر.
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";

const style = HighlightStyle.define([
  { tag: t.controlKeyword, color: "var(--dad-control)", fontWeight: "600" },
  { tag: [t.keyword, t.operatorKeyword], color: "var(--dad-keyword)" },
  { tag: [t.bool, t.number, t.self], color: "var(--dad-value)" },
  { tag: t.standard(t.function(t.variableName)), color: "var(--dad-builtin)" },
  { tag: t.function(t.variableName), color: "var(--dad-call)" },
  { tag: t.definition(t.function(t.variableName)), color: "var(--dad-call)", fontWeight: "600" },
  { tag: t.string, color: "var(--dad-string)" },
  { tag: [t.escape, t.meta], color: "var(--dad-escape)" },
  { tag: t.comment, color: "var(--dad-comment)" },
  { tag: t.docComment, color: "var(--dad-doc)" },
  { tag: [t.operator, t.punctuation, t.bracket], color: "var(--dad-operator)" },
]);

export function theme(): Extension {
  return [syntaxHighlighting(style), EditorView.baseTheme({})];
}
