// واجهة المرشد: لوحة في كل صفحة، وصفحة له وحده. الفهم والأجوبة كلها على الخادم، في «مرشد.dad».
// ما يكتبه النموذج يأخذ ثواني، فيعطينا الخادم رقم مهمة ونسأله عنها حتى تنتهي.

import { $, $$, drawing, Engine, eastern, make, post, store, tryIt } from "./موقع.js";
import { progress, wait } from "./مهمة.js";

const panel = $("#لوحة-المرشد");
const talk = $("[data-حوار]");
const log = $("[data-رسائل]", talk);
const welcome = $("[data-ترحيب]", talk);
const form = $("[data-اسأل]", talk);
const field = $("textarea", form);
const wide = matchMedia("(min-width: 75rem)");
const lesson = $("[data-الدرس]")?.dataset["الدرس"] ?? "";

// ───── اللوحة ─────

const launcher = $(".نادِ");
let opener = null;
const session = {
  get open() { try { return sessionStorage.getItem("ضاد.المرشد") === "مفتوح"; } catch { return false; } },
  set open(yes) { try { sessionStorage.setItem("ضاد.المرشد", yes ? "مفتوح" : ""); } catch {} },
};
function show(from, focus = true) {
  if (!panel) return field.focus();
  opener = from ?? launcher;
  panel.hidden = false;
  document.body.classList.add("مرشد-مفتوح");
  launcher.setAttribute("aria-expanded", "true");
  session.open = true;
  log.scrollTop = log.scrollHeight;
  fit();
  if (focus) field.focus({ preventScroll: true });
}
function hide() {
  panel.hidden = true;
  document.body.classList.remove("مرشد-مفتوح");
  launcher.setAttribute("aria-expanded", "false");
  session.open = false;
  opener?.focus({ preventScroll: true });
}
for (const b of $$("[data-افتح-المرشد]")) b.addEventListener("click", () => show(b));
$("[data-أغلق-المرشد]")?.addEventListener("click", hide);
panel?.addEventListener("keydown", (e) => e.key === "Escape" && hide());

// ───── المحادثة ─────

let saved = [];
try { saved = JSON.parse(store.get("محادثة") ?? "[]"); } catch {}
let topic = saved.at(-1)?.reply?.["الموضوع"] ?? "";
let busy = false;

function mine(text, code) {
  const box = make("div", "سؤالي");
  if (text) box.append(make("p", "", text));
  if (code) box.append(make("pre", "شيفرة", code.trimEnd()));
  return box;
}

function button(text, act) {
  const b = make("button", "رابط", text);
  b.type = "button";
  b.addEventListener("click", () => act(b));
  return b;
}

function code(reply) {
  const text = reply["الشيفرة"];
  const box = make("div", "مثال");
  const pre = make("pre", "شيفرة");
  const inner = make("code");
  inner.innerHTML = reply["ملونة"];
  pre.append(inner);
  const acts = make("div", "أفعال");
  acts.append(button("شغّله", (b) => {
    if (panel && !wide.matches) hide();
    tryIt(text, b);
  }));
  acts.append(button("افتحه في المحرك", () => {
    store.set("برنامجي", text);
    location.href = "/المحرك";
  }));
  acts.append(button("انسخه", async (b) => {
    try {
      await navigator.clipboard.writeText(text);
      b.textContent = "نُسخ";
    } catch {
      b.textContent = "حدّد النص وانسخه";
    }
  }));
  box.append(pre, acts);
  return box;
}

function answer(reply) {
  const box = make("div", "جوابه");
  const unsure = !reply["متأكد"] && !reply["الموضوع"].startsWith("نية:");
  if (unsure) box.append(make("p", "تحفظ", "لست متأكداً أن هذا ما تسأل عنه. أقرب ما وجدت:"));
  const text = make("div", "نص");
  text.innerHTML = reply["النص"]; // يبنيه الخادم، وكل ما كتبه الزائر فيه مُهرَّب.
  box.append(text);
  if (reply["مؤلف"] && !reply["الشيفرة"]) box.append(make("p", "تحفظ", "كتب هذا نموذج صغير على جهاز الموقع، وقد يخطئ."));
  if (reply["الناتج"]) {
    const out = make("div", "ناتج-مثال");
    out.append(drawing(reply["الناتج"].trim()) ?? make("pre", "", reply["الناتج"]));
    box.append(out);
  }
  if (reply["الشيفرة"]) box.append(code(reply));
  if (reply["المصادر"].length) {
    const p = make("p", "مصدره", "المصدر: ");
    reply["المصادر"].forEach((s, i) => {
      if (i) p.append("، و");
      const a = make("a", "", s["العنوان"]);
      a.href = s["الرابط"];
      p.append(a);
    });
    box.append(p);
  }
  if (reply["أسئلة"].length) {
    const next = make("div", "تتمة");
    // «لا أجد» و«بعيداً عن البرمجة» يقدّمان الأسئلة بأنفسهما.
    if (reply["متأكد"] || unsure) next.append(make("p", "", unsure ? "أو لعلك تسأل:" : reply["الموضوع"].startsWith("نية:") ? "جرّب:" : "وقد يهمك:"));
    const list = make("ul");
    for (const q of reply["أسئلة"]) {
      const li = make("li");
      const b = make("button", "", q.replaceAll("`", ""));
      b.type = "button";
      b.dataset["سؤالجاهز"] = "";
      li.append(b);
      list.append(li);
    }
    next.append(list);
    box.append(next);
  }
  if (reply["الفهم"]?.length) {
    const how = make("details", "كيف-فهم");
    how.append(make("summary", "", "كيف فهم سؤالك؟"), bars(reply["الفهم"]));
    box.append(how);
  }
  return box;
}

/** ما رآه النموذج في السؤال، بنسبته. */
function bars(rows) {
  const list = make("ol", "ترشيح");
  for (const r of rows) {
    const li = make("li");
    li.style.setProperty("--نسبة", `${r["النسبة"]}%`);
    li.append(make("span", "", r["العنوان"]), make("b", "", `${eastern(r["النسبة"])}٪`));
    list.append(li);
  }
  return list;
}

function clean() {
  welcome.hidden = saved.length > 0;
}

function draw() {
  for (const m of saved) log.append(mine(m.text, m.code), answer(m.reply));
  clean();
  log.scrollTop = log.scrollHeight;
}

/** آخر برنامج كتبه المرشد في هذه المحادثة: «أضف إليه» و«اشرحه» يقصدانه. */
const last = () => {
  const r = saved.at(-1)?.reply;
  return r?.["الموضوع"] === "مولد" ? saved.findLast((m) => m.reply["بايثون"])?.reply : null;
};

/** يسأل الخادم. البرنامج يُرسل معه إن كان. */
async function ask(text, program = "", input = []) {
  if (busy || !(text || program)) return;
  busy = true;
  welcome.hidden = true;
  const question = mine(text, program);
  const waiting = make("p", "ينتظر", program ? "يشغّل برنامجك…" : "يبحث…");
  log.append(question, waiting);
  document.body.classList.add("مرشد-يفكر");
  log.scrollTop = log.scrollHeight;
  let reply;
  try {
    const old = program ? null : last();
    reply = await post("/اسأل", {
      "السؤال": text, "الشيفرة": program, "الإدخال": input.join("\n"), "السابق": topic, "الدرس": lesson,
      "القديم": old?.["الشيفرة"] ?? "", "بايثون": old?.["بايثون"] ?? "",
    });
    if (reply["مهمة"]) reply = await wait(reply, progress(waiting));
    topic = reply["الموضوع"];
    const box = answer(reply);
    waiting.replaceWith(box);
    saved = [...saved, { text, code: program, reply }].slice(-20);
    store.set("محادثة", JSON.stringify(saved));
    // نرى السؤال وأول الجواب، لا آخره.
    log.scrollTop += question.getBoundingClientRect().top - log.getBoundingClientRect().top - 12;
  } catch (e) {
    waiting.textContent = e.message;
    if (!field.value) field.value = text;
  }
  busy = false;
  document.body.classList.remove("مرشد-يفكر");
}

function fit() {
  field.style.height = "auto";
  field.style.height = `${Math.min(field.scrollHeight + 2, 180)}px`;
}
field.addEventListener("input", fit);
field.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    form.requestSubmit();
  }
});
form.addEventListener("submit", (e) => {
  e.preventDefault();
  if (busy) return;
  const text = field.value.trim();
  field.value = "";
  fit();
  ask(text);
});
document.addEventListener("click", (e) => {
  const ready = e.target.closest("[data-سؤال-جاهز], [data-سؤالجاهز]");
  if (!ready) return;
  show(ready.closest(".لوحة-المرشد") ? opener : ready, false);
  ask(ready.textContent.trim());
});
for (const b of $$("[data-محادثة-جديدة]")) b.addEventListener("click", () => {
  saved = [];
  topic = "";
  store.set("محادثة", "[]");
  for (const el of [...log.children]) if (el !== welcome) el.remove();
  clean();
  field.focus();
});
document.addEventListener("ضاد:اشرح", (e) => {
  show(null, false);
  ask("لماذا لا يعمل برنامجي؟", e.detail.code, e.detail.input);
});

fit();
draw();
if (panel && session.open && wide.matches) show(null, false);

// ───── الصفحة الأولى: الفهم وأنت تكتب ─────

const live = $("[data-فهم-حي]");
if (live) {
  const input = $("input", live);
  const place = $("[data-ترشيح]", live);
  let turn = 0;
  let wait = 0;
  const look = async () => {
    const q = input.value.trim() || input.placeholder;
    const now = ++turn;
    const rows = await fetch(`/افهم.json?${new URLSearchParams({ "س": q })}`).then((r) => (r.ok ? r.json() : null)).catch(() => null);
    if (now !== turn || !rows) return;
    if (rows.length) place.replaceChildren(...bars(rows).children);
  };
  // بدأ الموقع قبل أن ينتهي التدريب، فلم يرسم الخادم الترشيح.
  if (!place.children.length) look();
  input.addEventListener("input", () => {
    clearTimeout(wait);
    wait = setTimeout(look, 180);
  });
  live.addEventListener("submit", (e) => {
    e.preventDefault();
    show($("button", live), false);
    ask(input.value.trim() || input.placeholder);
  });
}
