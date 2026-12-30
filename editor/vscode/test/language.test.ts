import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, test } from "vitest";
import { configuration, text } from "../src/language";

const here = resolve(import.meta.dirname, "..");
const root = resolve(here, "../..");
const DAD = process.env.DAD_BIN ?? join(root, "target/debug/dad");
const json = (file: string) => JSON.parse(readFileSync(join(here, file), "utf8"));

test("language-configuration.json من الكلمات الحالية", () => {
  const file = join(here, "language-configuration.json");
  if (process.env.DAD_BLESS) writeFileSync(file, text());
  expect(readFileSync(file, "utf8"), "شغّل: npm run bless -w vscode").toBe(text());
});

const { increaseIndentPattern: more, decreaseIndentPattern: less } = configuration().indentationRules;
const [opens, closes] = [more, less].map((p) => new RegExp(p.pattern, p.flags));

test("الكلمات التي تفتح الكتلة وتغلقها", () => {
  for (const line of ["إذا س > ١", "اذا صح", "وإلا", "دالة جمع(أ، ب)", "غير_متزامن دالة ف()", "صنف نقطة", "عامل + (ذات، آخر)", "التقط خطأ باسم خ", "لكلّ س في ق"]) {
    expect(opens.test(line), line).toBe(true);
  }
  for (const line of ["إذاعة = ١", "دالة(س) => س", "عامل = ٣", "عامل.ابدأ()", "معدل = ٥", "أرجع دالة(س) => س", "# إذا", "انتهى"]) {
    expect(opens.test(line), line).toBe(false);
  }
  expect(closes.test("    انتهى")).toBe(true);
  expect(closes.test("انتهى_العمل = ١")).toBe(false);
});

/** إزاحة كل سطر كما يحسبها VS Code من القاعدتين، مقابل ما كتبه dad fmt. */
test("الإزاحة في كل الأمثلة", () => {
  let lines = 0;
  for (const e of readdirSync(join(root, "examples"), { recursive: true, encoding: "utf8" })) {
    if (!e.endsWith(".dad")) continue;
    let depth = 0;
    let open = 0;
    let quoted = false;
    for (const [i, line] of readFileSync(join(root, "examples", e), "utf8").split(/\r?\n/).entries()) {
      const inside = quoted;
      if ((line.match(/"""/g)?.length ?? 0) % 2) quoted = !quoted;
      if (!line.trim() || inside) continue;
      // معاً: قد تكون # داخل نص، أو " داخل تعليق.
      // وقد يكون داخل النص نص آخر: "المجموع {قائمة("س")}".
      const code = line.replace(/"(?:\\.|\{(?:[^{}"]|"[^"]*")*\}|[^"\\])*"|#.*$/g, "");
      if (open === 0) {
        if (closes.test(line)) depth--;
        expect(line.length - line.trimStart().length, `${e}:${i + 1}: ${line}`).toBe(depth * 4);
        if (opens.test(line)) depth++;
        lines++;
      }
      for (const c of code) open += "([{".includes(c) ? 1 : ")]}".includes(c) ? -1 : 0;
    }
    expect(depth, e).toBe(0);
  }
  expect(lines).toBeGreaterThan(300);
});

test("كل ملف يذكره package.json موجود، وكل نص مترجم", () => {
  const all = json("package.json");
  const ar = json("package.nls.ar.json");
  const en = json("package.nls.json");
  const used = [...JSON.stringify(all).matchAll(/"%([\w.]+)%"/g)].map((m) => m[1]!);
  expect(new Set(used)).toEqual(new Set(Object.keys(ar)));
  expect(Object.keys(en)).toEqual(Object.keys(ar));
  expect(existsSync(join(here, all.contributes.snippets[0].path))).toBe(true);
  // النصوص في الشيفرة هي مفاتيح الترجمة الإنجليزية.
  const source = readFileSync(join(here, "src/extension.ts"), "utf8");
  const said = [...source.matchAll(/\bt\("([^"]+)"/g)].map((m) => m[1]!);
  expect(new Set(said)).toEqual(new Set(Object.keys(json("l10n/bundle.l10n.json"))));
  const commands = all.contributes.commands.map((c: { command: string }) => c.command);
  expect([...source.matchAll(/command\("(dad\.\w+)"/g)].map((m) => m[1])).toEqual(commands);
});

test.skipIf(!existsSync(DAD))("كل مقتطف برنامج صحيح ومنسق", () => {
  for (const [name, s] of Object.entries<{ body: string[] }>(json("snippets/dad.json"))) {
    const code = s.body
      .join("\n")
      .replace(/\$\{\d+:([^}]*)\}/g, "$1")
      .replace(/\$\d/g, "")
      .replace(/\t/g, "    ")
      .trimEnd() + "\n";
    const r = spawnSync(DAD, ["check", "-c", code], { encoding: "utf8" });
    expect(r.status, `${name}\n${code}\n${r.stderr}`).toBe(0);
  }
});
