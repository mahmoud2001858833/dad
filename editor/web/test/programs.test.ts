// الدروس والأمثلة تعمل فعلاً ببرنامج dad.
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, test } from "vitest";
import { DEVICE_ONLY, examples } from "../src/examples";
import { lessons, solved } from "../src/lessons";

const dad = process.env.DAD_BIN ?? resolve(import.meta.dirname, "../../../target/debug/dad");
const run = (code: string, input: string[] = []) => {
  const r = spawnSync(dad, ["run", "-c", code], { input: input.join("\n") + "\n", encoding: "utf8" });
  return r.stderr ? `خطأ: ${r.stderr}` : r.stdout;
};

test("قائمة الأمثلة كاملة ومفهومة", async () => {
  expect(examples.length).toBeGreaterThan(25);
  expect(examples.filter((e) => e.library).length).toBeGreaterThan(10);
  for (const e of examples) {
    expect(e.name).not.toMatch(/_|dad/);
    expect((await e.load()).length).toBeGreaterThan(20);
  }
  expect(DEVICE_ONLY).toHaveLength(4);
});

describe.skipIf(!existsSync(dad))("الدروس", () => {
  test.each(lessons)("$title", (l) => {
    expect(solved(l, run(l.answer, l.input))).toBe(true);
    expect(solved(l, run(l.start, l.input))).toBe(false);
  });
});
