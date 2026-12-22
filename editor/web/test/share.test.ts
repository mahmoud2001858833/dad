import { expect, test } from "vitest";
import { decode, encode } from "../src/share";

test("الرابط يعيد البرنامج نفسه", async () => {
  for (const code of ["", "اطبع(١)\n", 'متغير س = "😀 {١ + ٢}"\r\n\t# ‏«»\n', "س".repeat(100_000)]) {
    const link = await encode(code);
    expect(link).toMatch(/^[\w%.\-]*$/);
    expect(await decode("#" + link)).toBe(code);
  }
});

test("بعض التطبيقات تفك ترميز الرابط، ويبقى يعمل", async () => {
  expect(await decode("#" + decodeURIComponent(await encode("اطبع(١)")))).toBe("اطبع(١)");
});

test("برنامج من ٤٠ سطراً في رابط يقبله أي تطبيق", async () => {
  const code = Array.from({ length: 40 }, (_, i) => `اطبع("السطر رقم ${i} من البرنامج")`).join("\n");
  expect((await encode(code)).length).toBeLessThan(2000);
});

test("ما ليس لنا يُترك، والتالف خطأ", async () => {
  expect(await decode("")).toBeNull();
  expect(await decode("#قسم")).toBeNull();
  expect(await decode("#%E0%A4%A")).toBeNull();
  const link = await encode("اطبع(١)\n".repeat(50));
  await expect(decode("#" + link.slice(0, -9))).rejects.toThrow();
  await expect(decode("#ض1.***")).rejects.toThrow();
});

test("رابط صغير لا يفتح برنامجاً هائلاً", async () => {
  await expect(decode("#" + (await encode("ا".repeat(3 << 20))))).rejects.toThrow("كبير");
});
