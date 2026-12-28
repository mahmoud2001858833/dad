import { readdirSync, readFileSync } from "node:fs";
import { ensureSyntaxTree, foldable, getIndentation, indentUnit } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { pairAt } from "../src/blocks";
import { dad, dadLanguage } from "../src/lang";
import { BUILTINS, KEYWORDS, normalize } from "../src/lang/words";
import { root } from "./native";

const read = (path: string) => readFileSync(new URL(path, root), "utf8");
const state = (doc: string) => {
  const s = EditorState.create({ doc, extensions: [dad(), indentUnit.of("    ")] });
  ensureSyntaxTree(s, doc.length, 5000);
  return s;
};

function nodes(code: string): [string, string][] {
  const all: [string, string][] = [];
  dadLanguage.parser.parse(code).iterate({
    enter: (n) => {
      if (!n.node.firstChild) all.push([n.name, code.slice(n.from, n.to)]);
    },
  });
  return all;
}
const kind = (code: string, word: string) => nodes(code).find(([, w]) => w === word)?.[0];

test("كلمات المحرر هي كلمات اللغة", () => {
  const rust = read("crates/dad_lexer/src/token.rs");
  const real = [...rust.matchAll(/^    Kw\w+ "([^"]+)" "/gm)].map((m) => normalize(m[1]));
  expect(real.length).toBeGreaterThan(35);
  expect([...KEYWORDS].sort()).toEqual([...new Set(real)].sort());
});

test("الأسماء المدمجة هي نفسها", () => {
  const rust = read("crates/dad_lsp/src/words.rs");
  const list = rust.slice(rust.indexOf("const BUILTINS"), rust.indexOf("];", rust.indexOf("const BUILTINS")));
  const real = [...list.matchAll(/\(\s*"([^"]+)",/g)].map((m) => normalize(m[1]));
  expect([...BUILTINS].sort()).toEqual([...new Set(real)].sort());
});

function files(dir: string): string[] {
  return readdirSync(new URL(dir, root), { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(`${dir}/${e.name}`) : e.name.endsWith(".dad") ? [`${dir}/${e.name}`] : [],
  );
}

test.each(["examples", "std", "tests/run", "tests/classes/run", "tests/functions/run", "tests/exceptions/run", "tests/advanced/run"])(
  "كل ملف صحيح في %s يُفهم بلا خطأ",
  (dir) => {
    const wrong: string[] = [];
    for (const f of files(dir)) {
      const code = read(encodeURI(f));
      dadLanguage.parser.parse(code).iterate({
        enter: (n) => {
          if (n.type.isError || n.name === "Stray") {
            const line = code.slice(0, n.from).split("\n").length;
            wrong.push(`${f}:${line}: ${code.split("\n")[line - 1]}`);
          }
        },
      });
    }
    expect(wrong).toEqual([]);
  },
);

test("«إذا» في أول السطر كتلة، وفي وسطه تعبير", () => {
  expect(kind("إذا س\nانتهى", "إذا")).toBe("Open");
  expect(kind("اطبع(١ إذا س وإلا ٢)", "إذا")).toBe("Keyword");
  expect(kind("اطبع(١ إذا س وإلا ٢)", "وإلا")).toBe("Keyword");
  expect(kind("متغير س = دالة(ب) => ب", "دالة")).toBe("Keyword");
  expect(kind("غير_متزامن دالة ن()\nانتهى", "دالة")).toBe("DefOpen");
});

test("«عامل» تعريف في صنف، واسم متغير في غيره", () => {
  expect(kind("صنف ك\n    عامل + (ذات، آخر)\n    انتهى\nانتهى", "عامل")).toBe("Open");
  expect(kind("صنف ك\n    عامل []= (\n        ذات، س، ص\n    )\n    انتهى\nانتهى", "عامل")).toBe("Open");
  expect(kind("عامل *= ٢", "عامل")).toBe("Name");
  expect(kind("عامل = (س + ١) * ٢", "عامل")).toBe("Name");
  expect(kind("عامل[٠] = ٥", "عامل")).toBe("Name");
});

test("الكلمات تُعرف بأي شكل كُتبت", () => {
  expect(kind("اذا س\nانتهي", "اذا")).toBe("Open");
  expect(kind("أَخِيراً", "أَخِيراً")).toBe("Middle");
  expect(kind("إطبع(١)", "إطبع")).toBe("Builtin");
});

test("النص وما فيه", () => {
  const all = nodes('اطبع("أهلاً {الاسم}\\n {{ {طول("س")}")').map(([k]) => k);
  expect(all.filter((k) => k === "Escape")).toHaveLength(2);
  expect(all).toContain("Name");
  expect(all.filter((k) => k === "Builtin")).toHaveLength(2);
});

// إزاحة آخر سطر.
const indent = (code: string) => getIndentation(state(code), code.lastIndexOf("\n") + 1);

test("الإزاحة", () => {
  expect(indent("إذا س\n")).toBe(4);
  expect(indent("إذا س\n    اطبع(١)\n")).toBe(4);
  expect(indent("إذا س\n    اطبع(١)\n    وإلا")).toBe(0);
  expect(indent("إذا س\n    اطبع(١)\n    انتهى")).toBe(0);
  expect(indent("حاول\n    اطبع(١)\n    التقط")).toBe(0);
  expect(indent("إذا س\n    اطبع(١)\nانتهى\n")).toBe(0);
  expect(indent("دالة ن()\n    لكل س في ص\n")).toBe(8);
  expect(indent("متغير ق = [\n")).toBe(4);
  expect(indent("متغير ق = [\n    ١،\n    ]")).toBe(0);
});

test("الطي يخفي ما بين أول الكتلة و«انتهى»", () => {
  const code = "إذا س\n    اطبع(١)\nانتهى\n";
  expect(foldable(state(code), 0, 5)).toEqual({ from: 5, to: code.indexOf("انتهى") });
  expect(foldable(state("إذا س\n    اطبع(١)\n"), 0, 5)).toBeNull();
});

test("«انتهى» تعرف كتلتها", () => {
  const code = "إذا أ\n    لكل ب في ج\n    انتهى\nوإلا\n    تجاوز\nانتهى";
  const words = (at: number) => pairAt(state(code), at).map((r) => code.slice(r.from, r.to));
  expect(words(0)).toEqual(["إذا", "وإلا", "انتهى"]);
  expect(words(code.length)).toEqual(["إذا", "وإلا", "انتهى"]);
  expect(words(code.indexOf("لكل"))).toEqual(["لكل", "انتهى"]);
  expect(words(code.indexOf("ج"))).toEqual([]);
});
