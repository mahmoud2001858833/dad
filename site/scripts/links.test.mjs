// كل رابط داخلي يصل إلى صفحة، وكل #مكان موجود فيها، ولا طلب إلى موقع آخر: npm run test:links
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import config from "../site.config.mjs";

const dist = resolve(dirname(fileURLToPath(import.meta.url)), "../dist");
const files = readdirSync(dist, { recursive: true }).map(String).map((f) => f.replaceAll("\\", "/"));
const pages = files.filter((f) => f.endsWith(".html"));
const decode = (s) => s.replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(+n)).replace(/&#x([0-9a-f]+);/gi, (_, n) => String.fromCodePoint(parseInt(n, 16))).replace(/&quot;/g, '"').replace(/&amp;/g, "&");
const html = new Map(pages.map((p) => [p, readFileSync(join(dist, p), "utf8")]));
const ids = new Map([...html].map(([p, t]) => [p, new Set([...t.matchAll(/\sid="([^"]*)"/g)].map((m) => decode(m[1])))]));
const bad = [];
const seen = new Set();
let count = 0;
let outside = 0;

function reach(path) {
  const file = join(dist, path);
  if (path.endsWith("/")) return existsSync(join(file, "index.html")) ? `${path}index.html`.replace(/^\//, "") : null;
  return existsSync(file) && statSync(file).isFile() ? path.replace(/^\//, "") : null;
}

for (const [page, text] of html) {
  const here = `${config.base}/${page.replace(/index\.html$/, "")}`;
  const twice = [...text.matchAll(/\sid="([^"]*)"/g)].map((m) => m[1]).filter((id, i, all) => all.indexOf(id) !== i);
  if (twice.length) bad.push(`${page}: معرّف مكرر ${[...new Set(twice)].join(" ")}`);
  for (const [all, tag, , raw] of text.matchAll(/<(\w+)[^>]*?\s(href|src)="([^"]*)"/g)) {
    if (page === "404.html" && all.includes("canonical")) continue;
    const to = decode(raw);
    if (/^(?:https?:)?\/\//.test(to) && !to.startsWith(config.site)) {
      if (tag !== "a") bad.push(`${page}: طلب خارجي ${to}`);
      else outside++;
      continue;
    }
    if (/^(?:data|mailto):/.test(to)) continue;
    count++;
    const at = new URL(to, new URL(here, config.site));
    const path = decodeURIComponent(at.pathname);
    seen.add(path + at.hash);
    if (config.playground && path.startsWith(config.playground)) continue;
    const file = path.startsWith(`${config.base}/`) ? reach(path.slice(config.base.length)) : null;
    if (!file) bad.push(`${page}: ${to} لا يصل إلى صفحة`);
    else if (at.hash && ids.has(file) && !ids.get(file).has(decodeURIComponent(at.hash.slice(1)))) bad.push(`${page}: ${to} لا يوجد هذا المكان في الصفحة`);
  }
}
for (const f of files.filter((f) => f.endsWith(".css")))
  for (const [, u] of readFileSync(join(dist, f), "utf8").matchAll(/url\(["']?((?:https?:)?\/\/[^)"']+)/g)) bad.push(`${f}: طلب خارجي ${u}`);

console.log(`${pages.length} صفحة، و${count} رابطاً داخلياً إلى ${seen.size} عنواناً مختلفاً، و${outside} رابطاً إلى مواقع أخرى.`);
if (bad.length) console.error([...new Set(bad)].slice(0, 60).join("\n") + `\n${bad.length} مشكلة`);
process.exit(bad.length ? 1 : 0);
