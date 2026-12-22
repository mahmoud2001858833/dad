import { expect, test } from "vitest";
import { parts } from "../src/output";

test("رسالة الخطأ أجزاء، ومكانها أرقام", () => {
  const text = [
    "خطأ[ض٠٣٠١]: المتغير «س» غير معرّف",
    "  ┌─ برنامج.dad، السطر ١٢، العمود ٦",
    "  │",
    "١٢ │ اطبع(س)",
    "  │      ^ هذا الاسم غير معروف",
    "  │",
    "  = مساعدة: هل تقصد «ص»؟",
    "",
  ].join("\n");
  expect(parts(text)).toEqual([
    { kind: "title", text: "خطأ[ض٠٣٠١]: المتغير «س» غير معرّف" },
    { kind: "place", text: "برنامج.dad، السطر ١٢", line: 12, column: 6 },
    { kind: "code", text: "اطبع(س)" },
    { kind: "label", text: "هذا الاسم غير معروف" },
    { kind: "help", text: "مساعدة: هل تقصد «ص»؟" },
  ]);
});

test("ما لا نعرفه يُعرض كما هو", () => {
  expect(parts("تعطل شيء\n")).toEqual([{ kind: "text", text: "تعطل شيء" }]);
});
