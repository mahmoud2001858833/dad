// لغة ضاد لـ CodeMirror: التلوين والإزاحة والطي.
import { closeBrackets, type CloseBracketConfig } from "@codemirror/autocomplete";
import { LanguageSupport, LRLanguage, foldNodeProp, indentNodeProp } from "@codemirror/language";
import { styleTags, tags as t } from "@lezer/highlight";
import type { SyntaxNode } from "@lezer/common";
import { parser } from "./parser";
import { END, MIDDLES, normalize } from "./words";

const brackets: CloseBracketConfig = { brackets: ["(", "[", "{", '"', "«"] };

/** كلمات الكتلة بالترتيب: أولها، ثم «وإلا» وأخواتها، ثم «انتهى» إن وُجدت. */
export function blockWords(block: SyntaxNode): SyntaxNode[] {
  const all: SyntaxNode[] = [];
  for (let n = block.firstChild; n; n = n.nextSibling) {
    if (["Open", "DefOpen", "Middle", "End"].includes(n.name)) all.push(n);
  }
  return all;
}

export const dadLanguage = LRLanguage.define({
  name: "ضاد",
  parser: parser.configure({
    props: [
      indentNodeProp.add({
        Block: (cx) => {
          const base = cx.lineIndent(cx.node.from);
          const first = cx.textAfter.trimStart().match(/^[\p{L}\p{M}_]+/u)?.[0] ?? "";
          return closes(first) ? base : base + cx.unit;
        },
        "Paren List Dict": (cx) =>
          cx.lineIndent(cx.node.from) + (/^\s*[)\]}]/.test(cx.textAfter) ? 0 : cx.unit),
        "LongString BlockComment": () => null,
        Program: () => 0,
      }),
      foldNodeProp.add({
        Block: (node, state) => {
          const end = node.getChild("End");
          const from = state.doc.lineAt(node.from).to;
          return end && end.from > from ? { from, to: end.from } : null;
        },
        "Paren List Dict LongString BlockComment": (node) =>
          node.to - node.from > 4 ? { from: node.from + 1, to: node.to - 1 } : null,
      }),
      styleTags({
        "Open DefOpen Middle End": t.controlKeyword,
        Keyword: t.keyword,
        Constant: t.bool,
        WordOperator: t.operatorKeyword,
        Builtin: t.standard(t.function(t.variableName)),
        Self: t.self,
        Call: t.function(t.variableName),
        Definition: t.definition(t.function(t.variableName)),
        Property: t.propertyName,
        Name: t.variableName,
        Decorator: t.meta,
        Number: t.number,
        "String LongString": t.string,
        Escape: t.escape,
        "Interpolation/...": t.variableName,
        "Comment BlockComment": t.comment,
        DocComment: t.docComment,
        Operator: t.operator,
        Punctuation: t.punctuation,
        "( ) [ ] { }": t.bracket,
      }),
    ],
  }),
  languageData: {
    commentTokens: { line: "#", block: { open: "#[", close: "]#" } },
    closeBrackets: brackets,
    // حين تكتمل كلمة من هذه، يرجع سطرها إلى إزاحة أول الكتلة.
    indentOnInput: /^\s*(?:[اأإ]نته[ىي]|و[إا]لا|التقط|[أا]خير(?:اً|ًا|ا)|حالة|[)\]}])$/,
    wordChars: "\u0640\u064B\u064C\u064D\u064E\u064F\u0650\u0651\u0652\u0670",
  },
});

function closes(word: string): boolean {
  const w = normalize(word);
  return w === END || MIDDLES.has(w);
}

export function dad(): LanguageSupport {
  return new LanguageSupport(dadLanguage, [closeBrackets()]);
}
