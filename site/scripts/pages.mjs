// يصنع صفحات الموقع من docs/ ومن dad doc. الناتج في src/content/docs، ولا يُحرَّر باليد.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import config from "../site.config.mjs";
import { dadBlock, inline, plainBlock } from "./code.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const target = resolve(here, "../src/content/docs");
const data = resolve(here, "../src/generated.json");
const read = (path) => readFileSync(join(root, path), "utf8").replace(/\r\n/g, "\n");

/** من ملف في المشروع إلى عنوان صفحته. */
function route(path) {
  if (path === "README.md") return "install";
  if (path === "docs/ERRORS.md") return "errors";
  const m = path.match(/^docs\/(book|guides|errors)\/(.+)\.md$/);
  if (m) return m[2] === "README" ? m[1] : `${m[1]}/${m[2]}`;
  return null;
}
export const url = (slug) => `${config.base}/${slug}/`;

function link(to, from) {
  if (/^[a-z]+:|^#/.test(to)) return to;
  const [file, hash] = decodeURIComponent(to).split("#");
  const path = relative(root, resolve(root, dirname(from), file)).replaceAll("\\", "/");
  if (!existsSync(join(root, path))) throw new Error(`${from}: الرابط ${to} لا يصل إلى ملف`);
  const slug = route(path);
  if (slug) return url(slug) + (hash ? `#${hash}` : "");
  const kind = /\.\w+$/.test(path) ? "blob" : "tree";
  return `${config.repo}/${kind}/main/${encodeURI(path)}`;
}

/** Markdown من docs إلى Markdown للموقع: كتل الشيفرة، والروابط، والشيفرة داخل الجمل. */
async function convert(text, from) {
  const out = [];
  const lines = text.split("\n");
  let siblings = [];
  const block = (i) => {
    const end = lines.indexOf("```", i + 1);
    return [lines.slice(i + 1, end).map((l) => `${l}\n`).join(""), end];
  };
  for (let i = 0; i < lines.length; i++) {
    const fence = lines[i].match(/^```(\w*) ?(.*)$/);
    if (!fence) {
      out.push(
        lines[i]
          .replace(/`([^`]+)`/g, (_, c) => inline(c.replaceAll("\\|", "|")))
          .replace(/\]\(([^)\s]+)\)/g, (_, to) => `](${link(to, from)})`),
      );
      continue;
    }
    const [code, end] = block(i);
    i = end;
    if (!["dad", "python", "js"].includes(fence[1])) {
      out.push("", fence[1] ? plainBlock(code, fence[1]) : await dadBlock(code), "");
      continue;
    }
    let next = i + 1;
    while (lines[next] === "") next++;
    let shown = null;
    if (lines[next] === "```output") [shown, i] = block(next);
    if (fence[1] !== "dad") {
      out.push("", plainBlock(code, fence[1], shown), "");
      continue;
    }
    out.push("", await dadBlock(code, fence[2], shown, siblings), "");
    const kept = fence[2].match(/ملف=(\S+)/);
    if (kept) siblings = [...siblings, kept[1]];
  }
  return out.join("\n");
}

const plain = (md) => md.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/[`*]/g, "").replace(/\s+/g, " ").trim();
/** أول فقرة، لوصف الصفحة في نتائج البحث. */
const about = (body) =>
  plain(body.split("\n\n").find((p) => /^[^\s#`<|>-]/.test(p.trim())) ?? "").slice(0, 160);

function save(slug, front, body) {
  const file = join(target, `${slug}.md`);
  mkdirSync(dirname(file), { recursive: true });
  const head = Object.entries({ slug, ...front }).map(([k, v]) => `${k}: ${JSON.stringify(v)}`);
  writeFileSync(file, `---\n${head.join("\n")}\n---\n\n${body}\n`);
}

function split(text, from) {
  const m = text.match(/^# (.+)\n/);
  if (!m) throw new Error(`${from}: بلا عنوان في أول سطر`);
  return [plain(m[1]), text.slice(m[0].length)];
}

async function page(path, front = {}, cut = (b) => b) {
  const [title, whole] = split(read(path), path);
  // «التالي» في آخر الفصل يعطيه الموقع بنفسه.
  const body = cut(whole).replace(/\n(?:التالي|السابق): \[[^\n]*\s*$/, "\n");
  const slug = route(path);
  save(slug, { title, description: about(body), ...front }, await convert(body, path));
  return { slug, title };
}

const eastern = (n) => n.replace(/\d/g, (d) => String.fromCharCode(0x660 + +d));

/** أقسام فهرس الأخطاء من جداوله. */
function faults() {
  return read("docs/ERRORS.md")
    .split("\n## ")
    .slice(1)
    .map((part) => ({
      label: plain(part.split("\n")[0]),
      collapsed: true,
      items: [...part.matchAll(/^\| \[(.+?)\]\(errors\/(\d+)\.md\) \| (.+?) \|$/gm)].map((m) => ({
        label: `${m[1]}: ${plain(m[3])}`,
        slug: `errors/${m[2]}`,
      })),
    }))
    .filter((g) => g.items.length);
}

/** أقسام القائمة الجانبية من عناوين README وروابطه. */
function groups(path, folder) {
  const found = [];
  for (const l of read(path).split("\n")) {
    const h = l.match(/^## (.+)/);
    if (h) found.push({ label: h[1], items: [] });
    const m = l.match(/^(?:(\d+)\.|-) \[(.+)\]\((?!\.\.)([^)]+)\.md\)/);
    if (!m || !found.length) continue;
    const number = m[1] ? `${eastern(m[1])}. ` : "";
    found.at(-1).items.push({ label: number + plain(m[2]), slug: `${folder}/${m[3]}` });
  }
  return found.filter((g) => g.items.length);
}

const decode = (s) =>
  s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&amp;/g, "&");
/** نص عادي داخل Markdown. */
const literal = (s) => decode(s).replace(/[\\`*_{}[\]<>()#+!|&~$-]/g, (c) => `&#${c.charCodeAt(0)};`);

/** مرجع المكتبة: صفحات dad doc نفسها، بشكل الموقع. */
async function library() {
  const dad = process.env.DAD_BIN ?? join(root, "target/debug", process.platform === "win32" ? "dad.exe" : "dad");
  if (!existsSync(dad)) throw new Error(`لا يوجد ${relative(root, dad)}. ابنِ ضاد أولاً: cargo build`);
  const dir = mkdtempSync(join(tmpdir(), "dad-doc-"));
  execFileSync(dad, ["doc", "-o", dir], { stdio: "pipe" });
  const main = (name) => readFileSync(join(dir, name), "utf8").match(/<main>\n?([\s\S]*)<\/main>/)[1];
  const rows = [...main("index.html").matchAll(/<a href="[^"]*">([^<]*)<\/a><\/th><td>([\s\S]*?)<\/td>/g)].map((m) => ({
    name: decode(m[1]),
    about: m[2],
  }));
  const row = (r) => `| [${literal(r.name)}](${url(`std/${encodeURI(r.name)}`)}) | ${literal(r.about)} |`;
  const files = readdirSync(dir).filter((f) => f !== "index.html");
  if (!rows.length || rows.length !== files.length) throw new Error("تغيّر شكل صفحات dad doc");
  for (const { name, about } of rows) {
    let html = main(`${name}.html`).replace(/<h1>.*?<\/h1>\n?/, "");
    const blocks = [];
    for (const [whole, code] of html.matchAll(/<pre><code>([\s\S]*?)<\/code><\/pre>/g)) {
      blocks.push(await dadBlock(decode(code)));
      html = html.replace(whole, () => `\n\n@@${blocks.length - 1}@@\n\n`);
    }
    const body = html
      .replace(/<h2>(.*?)<\/h2>/g, "\n\n## $1\n\n")
      .replace(/<h([34]) id="([^"]*)">(.*?)<code>([\s\S]*?)<\/code><\/h\1>/g, (_, n, id, kind, head) => {
        const own = decode(id).split(".").pop();
        const signature = `<p class="sig">${kind}${inline(decode(head))}</p>`;
        return `\n\n${"#".repeat(+n)} ${literal(own)}\n\n${signature}\n\n`;
      })
      .replace(/<p>([\s\S]*?)<\/p>/g, (_, t) => `\n\n${t.split("<br>").map(literal).join("<br>")}\n\n`)
      .replace(/<dl>([\s\S]*?)<\/dl>/g, (_, rows) => {
        const all = rows
          .replace(/<dt><code>([\s\S]*?)<\/code><\/dt>/g, (_, c) => `<dt>${inline(decode(c))}</dt>`)
          .replace(/<dd>([\s\S]*?)<\/dd>/g, (_, t) => `<dd>${literal(t).replace(/\n/g, " ")}</dd>`);
        return `\n\n<dl>${all}</dl>\n\n`;
      })
      .replace(/<\/?(?:section|div)[^>]*>/g, "\n\n")
      .replace(/\n{3,}/g, "\n\n")
      .replace(/@@(\d+)@@/g, (_, n) => blocks[+n]);
    // وحدات الحزمة في صفحة الحزمة، لا في القائمة: «طابعات» وحدها فيها عشرات.
    const inside = rows.filter((r) => r.name.startsWith(`${name}.`)).map(row);
    const more = inside.length ? `\n\n## وحدات ${literal(name)}\n\n| الوحدة | ما فيها |\n|---|---|\n${inside.join("\n")}` : "";
    save(`std/${name}`, { title: name, description: decode(about) }, body + more);
  }
  const top = rows.filter((r) => !r.name.includes("."));
  const table = top.map(row);
  save(
    "std",
    { title: "المكتبة القياسية", description: "كل وحدات ضاد ودوالها، من الشرح المكتوب فوق الشيفرة نفسها." },
    `تأتي هذه الوحدات مع ضاد. اكتب ${inline("استورد")} ثم اسم الوحدة لتستعملها. الشرح هنا من شيفرة المكتبة نفسها، وتجده أيضاً بالأمر ${inline("dad doc")}.\n\n| الوحدة | ما فيها |\n|---|---|\n${table.join("\n")}`,
  );
  rmSync(dir, { recursive: true });
  return top.map((r) => ({ label: r.name, slug: `std/${r.name}` }));
}

/** برنامج وناتجه من فصل، تحت عنوان معين. اختبارات المشروع تشغّله. */
async function sample(path, heading, flag = "") {
  const section = read(path).split(`\n## ${heading}\n`)[1]?.split("\n## ")[0] ?? "";
  const all = [...section.matchAll(/```dad ?([^\n]*)\n([\s\S]*?)```\n+```output\n([\s\S]*?)```/g)];
  const m = all.find((m) => m[1].includes(flag));
  if (!m) throw new Error(`${path}: لا يوجد مثال وناتجه تحت «${heading}»`);
  return dadBlock(m[2], m[1], m[3]);
}

export async function build() {
  rmSync(target, { recursive: true, force: true });
  mkdirSync(target, { recursive: true });

  const book = groups("docs/book/README.md", "book");
  const guides = groups("docs/guides/README.md", "guides");
  // «كيف تستعمل الكتاب» يبقى في صفحته. وما لم يُكتب بعد نص بلا روابط، فلا يصير صفحة.
  for (const folder of ["book", "guides"])
    for (const f of readdirSync(join(root, "docs", folder)).filter((f) => f.endsWith(".md")))
      await page(`docs/${folder}/${f}`);

  await page("docs/ERRORS.md");
  const errors = readdirSync(join(root, "docs/errors")).filter((f) => f.endsWith(".md"));
  for (const f of errors) await page(`docs/errors/${f}`);

  const install = read("README.md").match(/\n## التثبيت\n([\s\S]*?)\n## /);
  if (!install) throw new Error("README.md: لا يوجد قسم «التثبيت»");
  const setup = install[1];
  save(
    "install",
    { title: "التثبيت", description: about(setup) },
    await convert(setup, "README.md"),
  );

  const std = await library();
  save("404", { title: "الصفحة غير موجودة", template: "splash", pagefind: false, editUrl: false }, 
    `الرابط قديم، أو فيه خطأ في الكتابة. ابحث من أعلى الصفحة، أو اذهب إلى [فهرس الكتاب](${url("book")}) أو [الأدلة](${url("guides")}).`);

  const sidebar = [
    { label: "الكتاب", items: [{ label: "عن الكتاب", slug: "book" }, { label: "التثبيت", slug: "install" }, ...book] },
    { label: "الأدلة", items: [{ label: "كل الأدلة", slug: "guides" }, ...guides] },
    { label: "المكتبة", items: [{ label: "كل الوحدات", slug: "std" }, ...std] },
    { label: "الأخطاء", items: [{ label: "فهرس الأخطاء", slug: "errors" }, ...faults()] },
  ];
  const home = {
    hello: await sample("docs/book/09-arabic-text.md", "المفرد والمثنى والجمع"),
    fault: await sample("docs/book/07-lists.md", "كل عنصر له رقم", "خطأ"),
    book,
    setup: await convert(setup.match(/```bash\n[\s\S]*?```/)[0], "README.md"),
  };
  writeFileSync(data, JSON.stringify({ sidebar, home }));
}

export const sources = [join(root, "docs"), join(root, "README.md")];
if (process.argv[1] === fileURLToPath(import.meta.url)) await build();
