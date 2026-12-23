import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, test } from "vitest";
import { text } from "../src/lang/textmate";

const file = resolve(import.meta.dirname, "../src/lang/dad.tmLanguage.json");

test("قواعد TextMate المحفوظة من الكلمات الحالية", () => {
  if (process.env.DAD_BLESS) writeFileSync(file, text());
  expect(readFileSync(file, "utf8"), "شغّل: npm run textmate -w core").toBe(text());
});
