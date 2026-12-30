// صفحة المحرك: محرر، ومعه مرشد يكتب ما تصفه، ويعدّل ما كتبته، ويشرحه. وكل ما يغيّره تراه، وتعيده بضغطة.

import { $, $$, Engine, eastern, fault, make, post, store } from "./موقع.js";
import { progress, wait } from "./مهمة.js";

const page = $("[data-صفحة-المحرك]");
const engine = Engine.of($("[data-محرك]", page));

// ───── البرنامج الذي نبدأ به ─────
// ما في الرابط أولاً، ثم آخر ما كتبه الزائر، ثم المثال.

const pack = (t) => btoa(String.fromCharCode(...new TextEncoder().encode(t))).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
const unpack = (t) => new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(atob(t.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0)));
let start = null;
try {
  const hash = decodeURIComponent(location.hash);
  if (hash.startsWith("#ش=")) start = unpack(hash.slice(3));
} catch {
  engine.say("الرابط ناقص. اطلب نسخه كاملاً.");
}
start ??= store.get("برنامجي");
const unpick = () => { for (const t of $$("[data-برنامج]", page)) t.setAttribute("aria-selected", "false"); };
if (start) {
  engine.code = start;
  if (start !== $('template[data-نص]', page)?.content.textContent) unpick();
  // الرسم الذي رسمه الخادم لبرنامج آخر.
  engine.out.replaceChildren();
}
engine.listeners.push((t) => store.set("برنامجي", t));
engine.ready();

// ───── الألسنة ─────

const tabs = $$('.ألسنة [role="tab"]', page);
function turn(id) {
  for (const t of tabs) {
    const on = t.getAttribute("aria-controls") === id;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
    $(`#${CSS.escape(t.getAttribute("aria-controls"))}`).hidden = !on;
  }
}
tabs.forEach((t, i) => {
  t.addEventListener("click", () => turn(t.getAttribute("aria-controls")));
  t.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const other = tabs[(i + 1) % tabs.length];
    other.focus();
    other.click();
  });
});
engine.button.addEventListener("click", () => turn("لوح-الناتج"));

// ───── المرشد ─────

const form = $("[data-طلب]", page);
const field = $("textarea", form);
const go = $("button", form);
const track = $("[data-سير]", page);
const stops = $$("li", track);
const news = $("[data-خبر]", track);
const says = $("[data-رأي]", page);
const samples = $("[data-أمثلة]", page);
const after = $("[data-بعد-التعديل]", page);
const helpers = $$("[data-اشرح-كله], [data-حسنه], [data-اشرح]", page);
let busy = false;
/** ما كتبه المرشد بايثون، وبرنامج ضاد الذي خرج منه. يصلح أساساً للتعديل ما لم يغيّر الزائر البرنامج. */
let source = { code: "", python: "" };
let before = null;

const chosen = () => form.elements["الفعل"].value;
const labels = { "اكتب": "اكتبه لي", "عدل": "عدّله لي" };
const hints = { "اكتب": "برنامج يحسب معدل كل طالب ويرتبهم", "عدل": "أضف مجموعاً في آخر القائمة" };
form.addEventListener("change", () => {
  go.textContent = labels[chosen()];
  field.placeholder = hints[chosen()];
  samples.hidden = chosen() === "عدل";
});

function fit() {
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight}px`;
}
field.addEventListener("input", fit);
field.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    form.requestSubmit();
  }
});

/** أين يقف العمل على الخط: كتابة، ثم تحويل، ثم تشغيل. */
function stand(stage) {
  const at = stage.includes("يحوّله") ? 1 : stage.includes("يشغّله") ? 2 : 0;
  stops.forEach((li, i) => {
    li.classList.toggle("تم", i < at);
    li.classList.toggle("الآن", i === at);
  });
}

/** يرسل طلباً إلى المرشد. يعود بالرد، أو عدماً إن تعذر. */
async function ask(act, text, extra = {}) {
  if (busy) return null;
  busy = true;
  const writing = act === "اكتب" || act === "عدل";
  for (const b of [go, ...helpers]) b.disabled = true;
  after.hidden = true;
  track.hidden = !writing;
  if (writing) samples.hidden = true;
  const place = writing ? news : make("p", "ينتظر");
  if (writing) stand("");
  else {
    turn("لوح-المرشد");
    says.replaceChildren(place);
  }
  const tell = progress(place);
  tell(writing ? "يقرأ طلبك" : "يقرأ برنامجك", 0);
  document.body.classList.add("مرشد-يفكر");
  let reply = null;
  try {
    reply = await post("/اسأل", { "السؤال": text, "الشيفرة": "", "الإدخال": "", "السابق": "", "الدرس": "", "الفعل": act, "القديم": "", "بايثون": "", ...extra });
    if (reply["مهمة"]) {
      reply = await wait(reply, (stage, seconds) => {
        if (writing) stand(stage);
        tell(stage, seconds);
      });
    }
    track.hidden = true;
    samples.hidden = chosen() === "عدل";
  } catch (e) {
    place.replaceChildren(e.message);
    for (const li of stops) li.classList.remove("الآن");
  }
  document.body.classList.remove("مرشد-يفكر");
  for (const b of [go, ...helpers]) b.disabled = false;
  busy = false;
  return reply;
}

/** البرنامج كما هو، ومعه أصله إن لم يتغير منذ كتبه المرشد. */
const current = () => ({ "القديم": engine.code, "بايثون": engine.code === source.code ? source.python : "" });

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  const text = field.value.trim() || field.placeholder;
  const act = chosen();
  const reply = await ask(act, text, act === "عدل" ? current() : {});
  if (!reply) return;
  if (!reply["الشيفرة"]) return speak(reply);
  if (!field.value.trim()) field.value = "";
  replace(reply, act === "عدل" ? "عدّله المرشد." : "كتبه المرشد.");
});
for (const b of $$("button", samples)) b.addEventListener("click", () => {
  field.value = b.textContent;
  fit();
  form.requestSubmit();
});

$("[data-اشرح-كله]", page).addEventListener("click", async () => {
  const reply = await ask("اشرح", "اشرح لي هذا البرنامج", current());
  if (reply) speak(reply);
});
$("[data-حسنه]", page).addEventListener("click", async () => {
  const reply = await ask("عدل", "أضف إلى البرنامج ميزة مفيدة صغيرة، وحسّن ما يطبعه", current());
  if (!reply) return;
  if (reply["الشيفرة"]) replace(reply, "حسّنه المرشد.");
  else speak(reply);
});
// البرنامج الذي توقف يذهب مع ما كتبه الزائر له، فيصل المرشد إلى الخطأ نفسه.
document.addEventListener("ضاد:اشرح", async (e) => {
  const reply = await ask("", "لماذا لا يعمل برنامجي؟", { "الشيفرة": e.detail.code, "الإدخال": e.detail.input.join("\n") });
  if (!reply) return;
  speak(reply);
  if (!reply["الشيفرة"]) return;
  const fix = make("button", "زر أول", "ضع التصحيح في المحرر");
  fix.type = "button";
  fix.addEventListener("click", () => replace(reply, "صحّحه المرشد."));
  says.append(changes(engine.code, reply["الشيفرة"]), fix);
});

/** كلام المرشد في لوحه. الخادم بناه، وكل ما كتبه الزائر فيه مُهرَّب. */
function speak(reply) {
  turn("لوح-المرشد");
  const text = make("div", "نص");
  text.innerHTML = reply["النص"];
  says.replaceChildren(text);
  if (reply["مؤلف"]) says.append(make("p", "تحفظ", "كتب هذا نموذج صغير، وقد يخطئ."));
  if (reply["المصادر"]?.length) {
    const p = make("p", "مصدره", "المصدر: ");
    reply["المصادر"].forEach((s, i) => {
      if (i) p.append("، و");
      const a = make("a", "", s["العنوان"]);
      a.href = s["الرابط"];
      p.append(a);
    });
    says.append(p);
  }
}

/** يضع برنامجاً مكان الحالي، ويشغّله، ويحفظ الأول لمن أراد العودة إليه. */
async function replace(reply, note) {
  const old = engine.code;
  const fresh = reply["الشيفرة"];
  engine.editor?.stop();
  before = { code: old, source };
  source = { code: fresh, python: reply["بايثون"] ?? "" };
  engine.out.replaceChildren();
  engine.code = fresh;
  unpick();
  $("span", after).textContent = note;
  after.hidden = false;
  says.replaceChildren(make("p", "", `${note} راجع بياناته وحسابه، فالنموذج الذي كتبه صغير.`), changes(old, fresh));
  turn("لوح-الناتج");
  engine.root.scrollIntoView({ block: "nearest" });
  await engine.ready();
  if (!engine.running) engine.toggle();
}
$("[data-تراجع]", page).addEventListener("click", () => {
  engine.editor?.stop();
  engine.out.replaceChildren();
  ({ source } = before);
  engine.code = before.code;
  after.hidden = true;
});
page.addEventListener("ضاد:اختار", () => {
  after.hidden = true;
  turn("لوح-الناتج");
});

/** ما تغيّر سطراً سطراً. إن تغيّر أكثر البرنامج فهو برنامج آخر، ولا يفيد عرض الفرق. */
function changes(old, fresh) {
  const a = old.trimEnd().split("\n");
  const b = fresh.trimEnd().split("\n");
  const same = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) same[i][j] = a[i] === b[j] ? same[i + 1][j + 1] + 1 : Math.max(same[i + 1][j], same[i][j + 1]);
  if (same[0][0] < b.length * .3) return document.createDocumentFragment();
  const list = make("ol", "فرق");
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) { i++; j++; continue; }
    const added = j < b.length && (i === a.length || same[i][j + 1] >= same[i + 1][j]);
    const text = added ? b[j++] : a[i++];
    if (!text.trim()) continue;
    const li = make("li", added ? "زاد" : "حذف");
    li.append(make("span", "", added ? "زاد" : "حُذف"), make("code", "", text));
    list.append(li);
  }
  if (!list.children.length) return document.createDocumentFragment();
  const box = make("div");
  box.append(make("h3", "", list.children.length > 10 ? `ما تغيّر، وهو ${eastern(list.children.length)} سطراً` : "ما تغيّر"), list);
  return box;
}

// ───── أدوات البرنامج ─────

$("[data-نسق]", page).addEventListener("click", async () => {
  await engine.ready();
  if ((await engine.editor?.tidy()) === false) engine.say("لم يُنسَّق: في البرنامج خطأ، أو هو منسق أصلاً.");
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
$("[data-نزل]", page).addEventListener("click", () => {
  const a = make("a");
  a.href = URL.createObjectURL(new Blob([engine.code], { type: "text/plain;charset=utf-8" }));
  a.download = "برنامجي.dad";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  engine.say("نزل الملف «برنامجي.dad». شغّله على جهازك بالأمر: dad برنامجي.dad");
});

// ───── برامج الزائر، في متصفحه ─────

const naming = $("[data-اسم-الحفظ]", page);
const mine = $("[data-برامجي]", page);
let programs = [];
try { programs = JSON.parse(store.get("برامجي") ?? "[]"); } catch {}
function shelf() {
  mine.hidden = !programs.length;
  $("ul", mine).replaceChildren(...programs.map((p) => {
    const li = make("li");
    const open = make("button", "", p.name);
    open.type = "button";
    open.addEventListener("click", () => {
      engine.editor?.stop();
      engine.out.replaceChildren();
      engine.code = p.code;
      unpick();
      after.hidden = true;
      turn("لوح-الناتج");
      engine.root.scrollIntoView({ block: "nearest" });
    });
    const drop = make("button", "رابط", "احذفه");
    drop.type = "button";
    drop.setAttribute("aria-label", `احذف «${p.name}»`);
    drop.addEventListener("click", () => {
      programs = programs.filter((o) => o !== p);
      store.set("برامجي", JSON.stringify(programs));
      shelf();
      engine.say(`حُذف «${p.name}» من برامجك.`);
    });
    li.append(open, drop);
    return li;
  }));
}
$("[data-احفظ]", page).addEventListener("click", () => {
  naming.hidden = false;
  $("input", naming).focus();
});
$("[data-ألغ]", naming).addEventListener("click", () => { naming.hidden = true; });
naming.addEventListener("submit", (e) => {
  e.preventDefault();
  const name = $("input", naming).value.trim();
  if (!name) return;
  programs = [{ name, code: engine.code }, ...programs.filter((p) => p.name !== name)].slice(0, 40);
  store.set("برامجي", JSON.stringify(programs));
  naming.hidden = true;
  naming.reset();
  shelf();
  engine.say(`حُفظ «${name}» في متصفحك.`);
});
shelf();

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

$("[data-افتح]", page).addEventListener("click", async (e) => {
  const button = e.currentTarget;
  button.disabled = true;
  try {
    const { code } = engine;
    const r = await post("/افتح", { "الشيفرة": code });
    $(".خطوات", page).hidden = false;
    $("[data-قطع]", page).replaceChildren(pieces(r["القطع"], code));
    $("[data-شجرة]", page).replaceChildren(r["الخطأ"] ? fault(r["الخطأ"], engine) : tree(r["الشجرة"]));
    $("[data-تعليمات]", page).replaceChildren(...(r["الخطأ"] ? ["—"] : steps(r["التعليمات"])));
  } catch (err) {
    engine.say(err.message);
  }
  button.disabled = false;
});
