// كتل الشيفرة: تلوين ضاد، واتجاه كل سطر، والناتج تحت برنامجه.
import { readFileSync } from "node:fs";
import { createHighlighterCore } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import { encode } from "../../editor/web/src/share.ts";
import config from "../site.config.mjs";

const grammar = JSON.parse(
  readFileSync(new URL("../../editor/core/src/lang/dad.tmLanguage.json", import.meta.url), "utf8"),
);

// الألوان في CSS. هنا لكل صنف من الكلمات لون وهمي نعرفه به.
const CLASSES = {
  k: ["keyword.control", "keyword.operator.word", "constant.language", "variable.language"],
  s: ["string"],
  e: ["constant.character.escape"],
  n: ["constant.numeric"],
  c: ["comment"],
  f: ["entity.name.function"],
  b: ["support.function"],
  x: ["meta.interpolation"],
};
const colors = Object.fromEntries(Object.keys(CLASSES).map((c, i) => [`#00000${i + 1}`, c]));
const theme = {
  name: "dad",
  type: "light",
  colors: { "editor.foreground": "#000000", "editor.background": "#ffffff" },
  settings: [
    ...Object.entries(CLASSES).map(([, scope], i) => ({ scope, settings: { foreground: `#00000${i + 1}` } })),
    { scope: "variable.other", settings: { foreground: "#000000" } },
    { scope: "keyword.operator.dad", settings: { foreground: "#000000" } },
  ],
};
const shiki = await createHighlighterCore({
  themes: [theme],
  langs: [grammar],
  engine: createJavaScriptRegexEngine(),
});

const escape = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** النص بين القطع المتجاورة من نوع واحد قطعة واحدة لها اتجاه مستقل: النصوص والتعليقات. */
function line(tokens) {
  let out = "";
  let open = "";
  for (const t of tokens) {
    const scopes = t.explanation?.flatMap((e) => e.scopes.map((s) => s.scopeName)) ?? [];
    const kind = scopes.some((s) => s.startsWith("string")) ? "str" : scopes.some((s) => s.startsWith("comment")) ? "com" : "";
    if (kind !== open) {
      if (open) out += "</span>";
      if (kind) out += `<span dir="auto" class="${kind}">`;
      open = kind;
    }
    const name = colors[(t.color ?? "").toLowerCase()];
    const text = escape(t.content);
    out += name === "n" ? `<span dir="ltr" class="n">${text}</span>` : name ? `<span class="${name}">${text}</span>` : text;
  }
  return out + (open ? "</span>" : "");
}

export function highlight(code) {
  const { tokens } = shiki.codeToTokens(code, { lang: "dad", theme: "dad", includeExplanation: "scopeName" });
  return tokens.map(line).join("\n");
}

const arabic = /[\u0600-\u06ff]/;
/** زوايا الإطار مرسومة لليسار، فنقلبها حيث يبدأ السطر من اليمين. النص نفسه لا يتغير. */
const frames = (html) => html.replace(/[┌├└]/g, (m) => `<span class="flip">${m}</span>`);

function output(text, typed) {
  let rest = text;
  let out = "";
  for (const t of typed) {
    const at = rest.indexOf(` ${t}\n`);
    if (at < 0) continue;
    out += `${frames(escape(rest.slice(0, at + 1)))}<b>${escape(t)}</b>\n`;
    rest = rest.slice(at + t.length + 2);
  }
  out += frames(escape(rest));
  return out.replace(/^((?:خطأ|تحذير)(?: تشغيل)?\[ض?ق?[٠-٩]+\]:.*)$/gm, '<span class="fault">$1</span>');
}

/** سطر واحد من HTML، حتى لا تقطعه الأسطر الفارغة داخل Markdown. */
const flat = (html) => html.replace(/\n/g, "&#10;");
const pre = (html, dir, label) =>
  `<pre dir="${dir}" tabindex="0"${label ? ` aria-label="${label}"` : ""}><code>${flat(html.replace(/\n$/, ""))}</code></pre>`;
const COPY = '<button type="button" class="copy" hidden data-pagefind-ignore>نسخ</button>';

// ما لا يعمل في المتصفح، أو يحتاج ملفاً بجانبه.
const LOCAL = /^\s*(?:استورد|من)\s+(?:ملفات|مسار|نظام|شبكة|http|توازي|ضغط|سجل|بايثون|قاعدة_بيانات|أمان|قوالب)/m;

export async function dadBlock(code, flags = "", out = null, siblings = []) {
  const word = (k) => flags.match(new RegExp(`(?:^| )${k}=(\\S+)`))?.[1];
  const typed = flags.match(/إدخال="([^"]*)"/)?.[1].split("|") ?? [];
  const bare = flags.replace(/إدخال="[^"]*"/, "");
  const fails = /(^| )خطأ( |$)/.test(bare);
  const file = word("ملف");
  const caption = file
    ? `<code dir="rtl">${file}.dad</code>`
    : word("أمر") === "test"
      ? 'شغّله بالأمر <code dir="ltr">dad test</code>'
      : word("أمر") === "grade"
        ? 'يصحح بها الأمر <code dir="ltr">dad grade</code>'
        : bare.includes("مستمر")
        ? "يعمل حتى توقفه"
        : "";
  const imports = siblings.some((s) => new RegExp(`(?:استورد|من)\\s+${s}(?!\\S)`).test(code));
  const runs = config.playground && !file && !word("أمر") && !bare.includes("مستمر") && !imports && !LOCAL.test(code);
  const run = runs ? `<a class="try" href="${config.playground}#${await encode(code)}">جرّبه</a>` : "";
  let html = `<figure class="dad"><div class="bar"><figcaption>${caption}</figcaption>${run}${COPY}</div>${pre(highlight(code.replace(/\n$/, "")), "rtl", "برنامج")}`;
  if (out !== null) {
    const title = fails ? "رسالة الخطأ" : "الناتج";
    html += `<div class="out"><p>${title}</p>${pre(output(out, typed), "rtl", title)}</div>`;
  }
  return `${html}</figure>`;
}

const NAMES = { bash: "الطرفية", python: "Python", js: "JavaScript" };

/** نصان عربيان متجاوران في سطر لاتيني يتبادلان مكانيهما، إلا إن كان لكل واحد اتجاهه المستقل. */
const isolated = (code) =>
  code
    .split(/("[^"\n]*"|'[^'\n]*'|`[^`\n]*`)/)
    .map((part, i) => (i % 2 && arabic.test(part) ? `<span dir="auto">${escape(part)}</span>` : escape(part)))
    .join("");

/** كتلة بغير ضاد، وتحتها ناتجها إن وُجد. */
export function plainBlock(code, kind, out = null) {
  const latin = kind in NAMES || !arabic.test(code) || /^\s*(dad|def|import) /.test(code);
  const html = latin ? isolated(code) : frames(escape(code));
  return `<figure class="plain"><div class="bar"><figcaption>${NAMES[kind] ?? ""}</figcaption>${COPY}</div>${pre(html, latin ? "ltr" : "rtl")}${out === null ? "" : `<div class="out"><p>الناتج</p>${pre(escape(out), "ltr", "الناتج")}</div>`}</figure>`;
}

/** شيفرة داخل جملة. نكتب العلامات بأرقامها حتى لا يفهمها Markdown. */
export function inline(code) {
  const dir = arabic.test(code) ? "rtl" : "ltr";
  const safe = code.replace(/[!-/:-@[-`{-~]/g, (c) => `&#${c.charCodeAt(0)};`);
  return `<code dir="${dir}">${safe}</code>`;
}
