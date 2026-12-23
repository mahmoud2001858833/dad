// هل يجد البحث ما يكتبه الناس؟ يشغّل Pagefind نفسه على الموقع المبني: npm run test:search
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import config from "../site.config.mjs";
import { ranking, term } from "../src/term.mjs";

const dist = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
if (!existsSync(join(dist, "pagefind/pagefind.js"))) {
  console.error("لا يوجد موقع مبني. شغّل: npm run build");
  process.exit(1);
}

// كل سؤال، وصفحة يجب أن تظهر في أول خمس نتائج.
const QUESTIONS = [
  ["القوائم", "book/07-lists", "جمع مع ال"],
  ["قائمة", "book/07-lists", "المفرد"],
  ["أخطاء", "book/11-errors", "جمع بهمزة"],
  ["الاخطاء والاستثناءات", "book/11-errors", "بلا همزة"],
  ["قاموس", "book/08-dicts", "المفرد، والعنوان جمع"],
  ["ملف", "book/10-files", "المفرد، والعنوان جمع"],
  ["التَّكرار", "book/05-loops", "بتشكيل"],
  ["الاصناف", "book/12-classes", "بلا همزة"],
  ["تفقيط", "guides/amount-in-words", "كلمة نادرة بلا ال"],
  ["ض٠٤١٣", "errors/0413", "رمز خطأ"],
];
// أسئلة زائدة، تُطبع ولا تدخل في العشرة.
const MORE = [
  ["دالة", "book/06-functions", "المفرد، والعنوان جمع"],
  ["احمد", "book/09-arabic-text", "اسم بلا همزة"],
  ["وحدة", "book/13-modules", "المفرد، والعنوان جمع"],
  ["ترتيب", "guides/sorting", "مصدر، والعنوان فعل"],
  ["جذر", "std/رياضيات", "اسم دالة"],
  ["0413", "errors/0413", "رمز خطأ بأرقام غربية"],
  ["متغير", "book/02-variables", "المفرد، والعنوان جمع"],
  ["الهجري", "guides/dates", "كلمة في العنوان"],
  ["Python", "guides/from-python", "لاتينية"],
  ["json", "guides/json", "لاتينية"],
];

// pagefind.js مكتوب للمتصفح: نعطيه القليل الذي يسأل عنه.
const base = config.base;
globalThis.window = globalThis;
globalThis.location = new URL("http://localhost/");
globalThis.document = { querySelector: () => ({ getAttribute: () => "ar" }), currentScript: null };
const real = globalThis.fetch;
globalThis.fetch = async (at, ...rest) => {
  const path = String(at).replace(/^https?:\/\/[^/]+/, "").replace(/\?.*$/, "");
  if (!path.startsWith(`${base}/pagefind/`)) return real(at, ...rest);
  return new Response(readFileSync(join(dist, decodeURIComponent(path.slice(base.length)))));
};
const pagefind = await import(pathToFileURL(join(dist, "pagefind/pagefind.js")));
await pagefind.options({ basePath: `${base}/pagefind/`, baseUrl: `${base}/`, ranking });
await pagefind.init("ar");

async function ask([question, want, why]) {
  const { results } = await pagefind.search(term(question));
  const top = await Promise.all(results.slice(0, 5).map(async (r) => (await r.data()).url));
  const at = top.findIndex((u) => decodeURIComponent(u).includes(`/${want}/`));
  console.log(`${at < 0 ? "✗" : "✓"} «${question}» (${why}): ${at < 0 ? `لم تظهر ${want}. ظهر: ${top.map(decodeURIComponent).join(" ") || "لا شيء"}` : `النتيجة ${at + 1} من ${results.length}`}`);
  return at >= 0;
}
let good = 0;
for (const q of QUESTIONS) good += await ask(q);
console.log(`\n${good} من ${QUESTIONS.length}\n`);
let more = 0;
for (const q of MORE) more += await ask(q);
console.log(`\nوالزائدة: ${more} من ${MORE.length}`);
await pagefind.destroy();
process.exit(good >= QUESTIONS.length - 2 ? 0 : 1);
