// سلوك الصفحات: المحرك، والبحث، والدورة، والأمثلة. وبلا هذا الملف تبقى كل صفحة تُقرأ.

const $ = (s, from = document) => from.querySelector(s);
const $$ = (s, from = document) => [...from.querySelectorAll(s)];
const BASE = document.body.dataset.play;
const eastern = (n) => Number(n).toLocaleString("ar-EG", { useGrouping: false });
const asks = /(^|[^\p{L}\p{N}_])[اأ]قر[اأ]\s*\(/u;

const store = {
  get(k) { try { return localStorage.getItem(`ضاد.${k}`); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(`ضاد.${k}`, v); } catch {} },
};

function make(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
}

/** يرسل JSON، ويرفع خطأ رسالته ما قاله الخادم. */
async function post(path, body) {
  let reply;
  try {
    reply = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json" }, body: JSON.stringify(body) });
  } catch {
    throw new Error("لا يصل المتصفح إلى الموقع. تأكد من الاتصال ثم حاول.");
  }
  if (!reply.ok) throw new Error((await reply.text()) || "تعذر الطلب. حاول مرة أخرى.");
  return reply.json();
}

// ───── المحرك ─────
// يبدأ شيفرة ملونة ساكنة. وعند أول لمسة تُحمَّل ضاد (نحو ثلاثة ميجابايت) ويصير محرراً يعمل في المتصفح.

class Engine {
  static all = new Map();
  static of(root) {
    if (!Engine.all.has(root)) Engine.all.set(root, new Engine(root));
    return Engine.all.get(root);
  }

  constructor(root) {
    this.root = root;
    this.desk = $(".مكتب", root);
    this.seed = $(".بداية", root);
    this.out = $("[data-ناتج]", root);
    this.ask = $("[data-سؤال]", root);
    this.state = $("[data-حال]", root);
    this.button = $("[data-شغل]", root);
    this.word = $("[data-كلمة]", root);
    this.running = false;
    this.listeners = [];
    this.button.addEventListener("click", () => this.toggle());
    $(".شيفرة", this.desk)?.addEventListener("click", () => this.edit());
    root.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.repeat) {
        e.preventDefault();
        e.stopPropagation();
        this.toggle();
      }
    }, true);
  }

  get code() {
    return this.editor?.code() ?? this.area?.value ?? this.seed.value;
  }

  set code(text) {
    this.seed.value = text;
    if (this.editor) this.editor.setCode(text);
    else if (this.area) this.area.value = text;
    this.changed(text);
  }

  changed(text) {
    for (const f of this.listeners) f(text);
  }

  /** المحرر يحل محل الشيفرة الساكنة. */
  ready() {
    return (this.loading ??= this.load());
  }

  async load() {
    if (!BASE) return this.plain();
    this.say("تُحمَّل ضاد…");
    try {
      const { mount } = await import(`${BASE}embed.js`);
      const place = make("div");
      place.style.height = "100%";
      this.desk.append(place);
      this.editor = mount(
        { editor: place, output: this.out, ask: this.ask },
        { text: this.seed.value, base: BASE, label: "برنامجك", changed: (t) => this.changed(t), running: (yes) => this.setRunning(yes) },
      );
      $(".شيفرة", this.desk)?.remove();
      this.say("");
    } catch (e) {
      console.warn("المحرر لم يعمل، فنستعمل مربع نص:", e);
      this.plain();
    }
  }

  plain() {
    this.area = make("textarea", "يدوي");
    this.area.value = this.seed.value;
    this.area.spellcheck = false;
    this.area.setAttribute("aria-label", "برنامجك");
    this.area.addEventListener("input", () => this.changed(this.area.value));
    $(".شيفرة", this.desk)?.remove();
    this.desk.append(this.area);
    this.say("");
  }

  async edit() {
    if (getSelection()?.toString()) return;
    await this.ready();
    this.editor?.focus();
    this.area?.focus();
  }

  say(text) {
    this.state.textContent = text;
  }

  setRunning(yes) {
    if (yes === this.running) return;
    this.running = yes;
    this.word.textContent = yes ? "أوقف" : "شغّل";
    this.button.classList.toggle("يعمل", yes);
    if ("أول" in this.root.dataset) document.dispatchEvent(new CustomEvent("ضاد:تشغيل", { detail: { yes } }));
    if (!yes) this.picture();
  }

  /** برنامج طبع رسماً SVG: نعرضه صورة. الصورة لا تعمل فيها شيفرة. */
  picture() {
    const text = this.out.textContent.trim();
    if (!/^(<\?xml[^>]*>\s*)?<svg[\s\S]*<\/svg>$/.test(text)) return;
    const img = make("img");
    img.alt = "الرسم الذي طبعه البرنامج";
    img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`;
    this.out.replaceChildren(img);
  }

  async toggle() {
    if (this.running) return this.editor?.stop();
    this.button.disabled = true;
    await this.ready();
    this.button.disabled = false;
    if (this.editor && (this.editor.canRead || !asks.test(this.code))) return this.editor.run();
    await this.onServer();
  }

  async onServer() {
    this.setRunning(true);
    this.out.replaceChildren(make("span", "note", "يعمل على الخادم…"));
    try {
      const input = asks.test(this.code) ? prompt("برنامجك يسأل. اكتب أجوبته، وبين كل جوابين فاصلة:") ?? "" : "";
      const r = await post("/شغل", { "الشيفرة": this.code, "الإدخال": input.split(/[،,]/).map((s) => s.trim()).join("\n") });
      this.out.replaceChildren(r["الناتج"]);
      if (r["الخطأ"]) this.out.append(fault(r["الخطأ"], this));
      if (r["الحد"]) this.out.append(make("p", "note", r["الحد"]));
      if (!this.out.textContent) this.out.append(make("span", "note", "انتهى البرنامج، ولم يطبع شيئاً"));
    } catch (e) {
      this.out.replaceChildren(make("span", "note", e.message));
    }
    this.setRunning(false);
  }

  goTo(line) {
    this.editor?.goTo(line);
  }
}

/** خطأ من الخادم، بشكل أخطاء المحرر نفسه. */
function fault(e, engine) {
  const box = make("div", "error");
  box.append(make("div", "title", e["الرسالة"]));
  if (e["السطر"]) {
    const go = make("button", "place", `السطر ${eastern(e["السطر"])}`);
    go.type = "button";
    go.addEventListener("click", () => engine.goTo(e["السطر"]));
    box.append(go);
  }
  if (e["عند_المكان"]) box.append(make("div", "label", e["عند_المكان"]));
  for (const h of e["المساعدة"]) box.append(make("div", "help", h));
  return box;
}

for (const root of $$("[data-محرك]")) Engine.of(root);

// ───── الأمثلة: كلها تفتح في درج واحد ─────

const drawer = $("#الدرج");
let opener = null;
async function tryIt(code, from) {
  opener = from;
  const engine = Engine.of($("[data-محرك]", drawer));
  drawer.hidden = false;
  engine.editor?.stop();
  engine.code = code;
  if (!engine.editor) $(".شيفرة code", drawer)?.replaceChildren(code);
  await engine.ready();
  if (!engine.running) engine.toggle();
}
function closeDrawer() {
  drawer.hidden = true;
  Engine.of($("[data-محرك]", drawer)).editor?.stop();
  opener?.focus({ preventScroll: true });
}
$("[data-إغلاق]", drawer).addEventListener("click", closeDrawer);
drawer.addEventListener("keydown", (e) => e.key === "Escape" && !e.defaultPrevented && closeDrawer());
document.addEventListener("click", (e) => {
  const example = e.target.closest(".جرب");
  if (example) tryIt($("code", example.parentElement).textContent, example);
  const text = e.target.closest("[data-جرب-نص]");
  if (text) tryIt(text.dataset["جربنص"] ?? text.getAttribute("data-جرب-نص"), text);
});

// ───── الورشة: برامج جاهزة ─────

for (const shop of $$("[data-ورشة]")) {
  const engine = Engine.of($("[data-محرك]", shop));
  const tabs = $$("[data-برنامج]", shop);
  const drawn = $("[data-رسم]", shop);
  if (drawn && !engine.out.textContent) {
    engine.out.textContent = drawn.content.textContent;
    engine.picture();
  }
  const pick = (tab) => {
    for (const t of tabs) t.setAttribute("aria-selected", String(t === tab));
    const ready = $(`template[data-نص="${tab.dataset["برنامج"]}"]`, shop).content.cloneNode(true);
    engine.editor?.stop();
    engine.out.replaceChildren();
    engine.ask.hidden = true;
    engine.code = $("code", ready).textContent;
    if (!engine.editor && !engine.area) {
      const old = $(".شيفرة", engine.desk);
      const fresh = $(".شيفرة", ready);
      fresh.addEventListener("click", () => engine.edit());
      old.replaceWith(fresh);
    }
  };
  tabs.forEach((t, i) => {
    t.addEventListener("click", () => pick(t));
    t.addEventListener("keydown", (e) => {
      const step = { ArrowLeft: 1, ArrowRight: -1 }[e.key];
      if (step) tabs[(i + step + tabs.length) % tabs.length].focus();
    });
  });
}

const page = $("[data-صفحة-المحرك]");
if (page) {
  const engine = Engine.of($("[data-محرك]", page));
  // ما في الرابط أولاً، ثم آخر ما كتبه الزائر، ثم المثال.
  const pack = (t) => btoa(String.fromCharCode(...new TextEncoder().encode(t))).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
  const unpack = (t) => new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(atob(t.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0)));
  let start = null;
  try {
    if (location.hash.startsWith("#ش=") || location.hash.startsWith("#%D8%B4=")) start = unpack(decodeURIComponent(location.hash).slice(3));
  } catch {
    engine.say("الرابط ناقص. اطلب نسخه كاملاً.");
  }
  start ??= store.get("برنامجي");
  if (start) {
    engine.code = start;
    for (const t of $$("[data-برنامج]", page)) t.setAttribute("aria-selected", "false");
  }
  engine.listeners.push((t) => store.set("برنامجي", t));
  engine.ready();
  $("[data-نسق]", page).addEventListener("click", async () => {
    await engine.ready();
    if ((await engine.editor?.tidy()) === false) engine.say("لم تُنسَّق: في الشيفرة خطأ، أو هي منسقة أصلاً.");
  });
  $("[data-انسخ-رابط]", page).addEventListener("click", async () => {
    history.replaceState(null, "", `#ش=${pack(engine.code)}`);
    try {
      await navigator.clipboard.writeText(location.href);
      engine.say("نُسخ الرابط، والبرنامج كله فيه.");
    } catch {
      engine.say("انسخ الرابط من شريط العنوان، فالبرنامج فيه.");
    }
  });
  $("[data-افتح]", page).addEventListener("click", (e) => open(engine, e.currentTarget));
}

// ───── داخل البرنامج ─────

function pieces(text, code) {
  const bytes = new TextEncoder().encode(code);
  const written = (from, to) => new TextDecoder().decode(bytes.slice(from, to));
  const box = document.createDocumentFragment();
  let line = "";
  let row;
  for (const l of text.split("\n")) {
    const m = /^(\d+):(\d+)\t(\d+)\.\.(\d+)\t(\w+) ?(.*)$/s.exec(l);
    if (!m || ["Newline", "Eof", "Indent", "Dedent", "Comment"].includes(m[5])) continue;
    if (m[1] !== line) {
      line = m[1];
      box.append((row = make("p")));
    }
    const kind = m[5].startsWith("Kw") ? "كلمة" : m[5] === "Ident" ? "اسم" : /Int|Float|Str|Text|True|False|Null/.test(m[5]) ? "قيمة" : "";
    const el = make("span", kind, written(m[3], m[4]) || m[5]);
    el.title = `السطر ${eastern(m[1])}، العمود ${eastern(m[2])}`;
    row.append(el);
  }
  return box;
}

function tree(text) {
  const root = make("ul");
  const stack = [{ depth: -1, list: root }];
  for (const l of text.split("\n")) {
    if (!l.trim()) continue;
    const depth = l.search(/\S/) / 2;
    while (stack.at(-1).depth >= depth) stack.pop();
    const li = make("li", "", l.trim().replace(/\s*\[[\d:-]+\]$/, "").replace(/\d/g, eastern));
    const list = make("ul");
    li.append(list);
    stack.at(-1).list.append(li);
    stack.push({ depth, list });
  }
  for (const u of $$("ul", root)) if (!u.children.length) u.remove();
  return root;
}

function steps(text) {
  return text.split("\n").filter((l) => l.trim()).map((l) => {
    const source = /^\s*(\d+) \| (.*)$/.exec(l);
    if (source) return make("b", "", source[2].trim());
    return document.createTextNode(`${l}\n`);
  });
}

async function open(engine, button) {
  button.disabled = true;
  try {
    const { code } = engine;
    const r = await post("/افتح", { "الشيفرة": code });
    $(".خطوات").hidden = false;
    $("[data-قطع]").replaceChildren(pieces(r["القطع"], code));
    $("[data-شجرة]").replaceChildren(r["الخطأ"] ? fault(r["الخطأ"], engine) : tree(r["الشجرة"]));
    $("[data-تعليمات]").replaceChildren(...(r["الخطأ"] ? ["—"] : steps(r["التعليمات"])));
  } catch (e) {
    engine.say(e.message);
  }
  button.disabled = false;
}

// ───── الدورة ─────

const done = new Set(JSON.parse(store.get("أتممت") ?? "[]"));
function progress() {
  const dots = $$(".خريطة").map((m) => $$("[data-درس]", m));
  for (const a of $$("[data-درس]")) a.classList.toggle("تم", done.has(a.dataset["درس"]));
  const all = dots[0];
  if (!all) return;
  const next = all.find((a) => !done.has(a.dataset["درس"]));
  const count = all.filter((a) => done.has(a.dataset["درس"])).length;
  const words = $("[data-تقدم]");
  if (words) words.textContent = !count ? "كل نقطة درس." : next ? `أتممت ${eastern(count)} من ${eastern(all.length)}.` : "اكتمل الحرف. أحسنت!";
  const go = $("[data-أكمل]");
  if (go && count && next) {
    go.href = next.getAttribute("href");
    go.textContent = "أكمل من حيث وقفت";
  }
}
progress();
document.addEventListener("pointerover", (e) => {
  const id = e.target.closest?.("[data-درس]")?.dataset["درس"];
  for (const a of $$(".خريطة a.مشار")) a.classList.remove("مشار");
  if (id) for (const a of $$(".خريطة [data-درس]")) a.classList.toggle("مشار", a.dataset["درس"] === id);
});

const lesson = $("[data-الدرس]");
if (lesson) {
  const id = lesson.dataset["الدرس"];
  const engine = Engine.of($("[data-محرك]", lesson));
  const start = engine.seed.value;
  const verdict = $("[data-نتيجة]", lesson);
  $(`.خريطة [data-درس="${id}"]`)?.classList.add("هنا");
  const draft = store.get(`مسودة.${id}`);
  if (draft && draft !== start) engine.code = draft;
  engine.listeners.push((t) => store.set(`مسودة.${id}`, t));
  engine.ready();
  $("[data-أعد]", lesson).addEventListener("click", () => {
    engine.code = start;
    verdict.replaceChildren();
  });
  $("[data-تحقق]", lesson).addEventListener("click", async (e) => {
    const button = e.currentTarget;
    button.disabled = true;
    button.textContent = "يتحقق…";
    try {
      const r = await post(`/صحح/${encodeURIComponent(id)}`, { "الشيفرة": engine.code });
      if (r["نجح"]) {
        done.add(id);
        store.set("أتممت", JSON.stringify([...done]));
        progress();
      }
      verdict.replaceChildren(...report(r, engine));
      verdict.classList.toggle("نجح", r["نجح"]);
      verdict.focus({ preventScroll: true });
      verdict.scrollIntoView({ block: "nearest" });
    } catch (err) {
      verdict.replaceChildren(make("p", "", err.message));
    }
    button.disabled = false;
    button.textContent = "تحقق من حلي";
  });

  function report(r, engine) {
    const parts = [make("h2", "", r["نجح"] ? "حلك صحيح" : "ليس بعد")];
    if (r["الخطأ"]) {
      const box = make("div", "ناتج");
      box.append(fault(r["الخطأ"], engine));
      parts.push(box);
    }
    const list = make("ul");
    for (const t of r["الخطأ"] ? [] : r["الفحوص"]) {
      const li = make("li", t["نجح"] ? "" : "فشل");
      li.append(make("strong", "", `${t["نجح"] ? "نجح" : "لم ينجح"}: ${t["العنوان"]}`));
      if (!t["نجح"] && t["السبب"]) li.append(make("p", "", t["السبب"]));
      if (!t["نجح"] && t["المطلوب"]) {
        const both = make("div", "مقارنة");
        for (const [name, text] of [["المطلوب", t["المطلوب"]], ["طبع برنامجك", t["الناتج"]]]) {
          const side = make("div", "", name);
          side.append(make("pre", "", text));
          both.append(side);
        }
        li.append(both);
      }
      list.append(li);
    }
    parts.push(list);
    if (r["نجح"]) {
      const next = lesson.dataset["التالي"];
      const go = make("a", "زر أول", next ? "الدرس التالي" : "عد إلى الدورة، فقد اكتمل الحرف");
      go.href = next ?? "/تعلم";
      parts.push(go);
    }
    return parts;
  }
}

// ───── الرأس والبحث ─────

const menu = $(".فتح-القائمة");
menu.addEventListener("click", () => {
  const yes = $("#القائمة").classList.toggle("مفتوحة");
  menu.setAttribute("aria-expanded", String(yes));
});

const box = $(".بحث input");
const list = $("#الاقتراحات");
let turn = 0;
let wait = 0;
let chosen = -1;
function closeList() {
  list.hidden = true;
  chosen = -1;
  box.setAttribute("aria-expanded", "false");
}
box.addEventListener("input", () => {
  clearTimeout(wait);
  const q = box.value.trim();
  if (!q) return closeList();
  wait = setTimeout(async () => {
    const mine = ++turn;
    const found = await fetch(`/بحث.json?${new URLSearchParams({ "س": q })}`).then((r) => r.json()).catch(() => []);
    // جواب متأخر عن سؤال قديم لا يحل محل الجديد.
    if (mine !== turn || box.value.trim() !== q) return;
    chosen = -1;
    list.replaceChildren(...found.map((f) => {
      const li = make("li");
      li.role = "option";
      const a = make("a", "", f["العنوان"].split("(")[0]);
      a.href = f["الرابط"];
      a.tabIndex = -1;
      a.append(make("span", "", f["الصفحة"] === f["العنوان"] ? f["القسم"] : `${f["القسم"]}، ${f["الصفحة"]}`));
      li.append(a);
      return li;
    }));
    list.hidden = !found.length;
    box.setAttribute("aria-expanded", String(!!found.length));
  }, 120);
});
box.addEventListener("keydown", (e) => {
  const items = $$("li", list);
  if (e.key === "Escape") closeList();
  if ((e.key === "ArrowDown" || e.key === "ArrowUp") && items.length) {
    e.preventDefault();
    chosen = (chosen + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items.forEach((li, i) => li.setAttribute("aria-selected", String(i === chosen)));
    items[chosen].scrollIntoView({ block: "nearest" });
  }
  if (e.key === "Enter" && chosen >= 0 && !list.hidden) {
    e.preventDefault();
    location.href = $("a", items[chosen]).href;
  }
});
document.addEventListener("click", (e) => !e.target.closest(".بحث") && closeList());

for (const input of $$("[data-تصفية]")) {
  const plain = (s) => s.normalize("NFKD").replace(/[\u064B-\u065F\u0670\u0640]/g, "").replace(/[أإآٱ]/g, "ا").replaceAll("ة", "ه").replaceAll("ى", "ي").replaceAll("_", " ").replace(/[٠-٩]/g, (d) => "٠١٢٣٤٥٦٧٨٩".indexOf(d)).toLowerCase();
  input.addEventListener("input", () => {
    const words = plain(input.value).split(/\s+/).filter(Boolean);
    let any = false;
    for (const shelf of $$("[data-رف]")) {
      let some = false;
      for (const li of $$("li", shelf)) {
        const text = plain(li.textContent);
        li.hidden = !words.every((w) => text.includes(w));
        some ||= !li.hidden;
      }
      shelf.hidden = !some;
      any ||= some;
    }
    $("[data-لا-شيء]").hidden = any;
  });
}

// في الهاتف تبدأ قائمة القسم مطوية، فيرى القارئ النص أولاً.
if (matchMedia("(max-width: 58rem)").matches) $("[data-جانب]")?.removeAttribute("open");
// نحرك القائمة وحدها: scrollIntoView يحرك الصفحة معها.
const here = $("[data-جانب] [aria-current]");
if (here) {
  const side = here.closest("[data-جانب]");
  side.scrollTop = here.offsetTop - side.offsetTop - side.clientHeight / 2;
}
