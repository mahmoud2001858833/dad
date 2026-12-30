// سلوك الصفحات: المحرك، والبحث، والدورة، والأمثلة. وبلا هذا الملف تبقى كل صفحة تُقرأ.

export const $ = (s, from = document) => from.querySelector(s);
export const $$ = (s, from = document) => [...from.querySelectorAll(s)];
const BASE = document.body.dataset.play;
export const eastern = (n) => Number(n).toLocaleString("ar-EG", { useGrouping: false });
const asks = /(^|[^\p{L}\p{N}_])[اأ]قر[اأ]\s*\(/u;

export const store = {
  get(k) { try { return localStorage.getItem(`ضاد.${k}`); } catch { return null; } },
  set(k, v) { try { localStorage.setItem(`ضاد.${k}`, v); } catch {} },
};

export function make(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
}

/** يرسل JSON، ويرفع خطأ رسالته ما قاله الخادم. */
export async function post(path, body) {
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

/** برنامج طبع رسماً SVG أو مشهداً من وحدة «مشهد»: ما يُعرض مكان نصه، أو لا شيء. */
export function drawing(text) {
  if (/^(<\?xml[^>]*>\s*)?<svg[^]*<\/svg>$/.test(text)) {
    // الصورة لا تعمل فيها شيفرة.
    const img = make("img");
    img.alt = "الرسم الذي طبعه البرنامج";
    img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`;
    return img;
  }
  if (/^<!doctype html>[^]{0,300}<meta name="generator" content="dad-scene">[^]*<\/html>$/i.test(text)) {
    // المشهد فيه شيفرة ترسمه. الإطار معزول: لا يصل إلى هذه الصفحة، ولا إلى ما حفظه الزائر.
    const frame = make("iframe", "مشهد");
    frame.title = "المشهد الذي بناه البرنامج";
    frame.sandbox = "allow-scripts";
    frame.allow = "fullscreen";
    frame.srcdoc = text;
    return frame;
  }
}

export class Engine {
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
    this.explain = $("[data-اشرح]", root);
    this.running = false;
    this.listeners = [];
    this.button.addEventListener("click", () => this.toggle());
    // ما كتبه الزائر لبرنامجه جواباً عن «اقرأ» يذهب معه، ليصل المرشد إلى الخطأ نفسه.
    this.explain.addEventListener("click", () => document.dispatchEvent(new CustomEvent("ضاد:اشرح", { detail: { code: this.code, input: $$(".typed", this.out).map((t) => t.textContent.trim()) } })));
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
    this.explain.hidden = yes || !$(".error", this.out);
  }

  picture() {
    const shown = drawing(this.out.textContent.trim());
    if (shown) this.out.replaceChildren(shown);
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
export function fault(e, engine) {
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
export async function tryIt(code, from) {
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
    shop.dispatchEvent(new CustomEvent("ضاد:اختار"));
    for (const t of tabs) t.setAttribute("aria-selected", String(t === tab));
    const ready = $(`template[data-نص="${tab.dataset["برنامج"]}"]`, shop).content.cloneNode(true);
    engine.editor?.stop();
    engine.out.replaceChildren();
    engine.ask.hidden = true;
    engine.explain.hidden = true;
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

// اسم الملف الذي يمر عليه المؤشر في خريطة «دفتر».
const لوح_الخريطة = document.querySelector(".لوح-الخريطة");
if (لوح_الخريطة) {
  const اسمه = document.querySelector("[data-اسم-الملف]");
  const الأصل = اسمه.textContent;
  لوح_الخريطة.addEventListener("pointerover", (ح) => {
    const رابط = ح.target.closest("a");
    اسمه.textContent = رابط ? رابط.querySelector("title").textContent + "." : الأصل;
  });
  لوح_الخريطة.addEventListener("pointerleave", () => { اسمه.textContent = الأصل; });
}
