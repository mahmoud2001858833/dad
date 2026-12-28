// مساحة العمل: المحرر، والتشغيل في المتصفح، والتسليم، والتلميحات، والمرشد.
// بلا هذا الملف يبقى مربع نص يُسلَّم نموذجاً عادياً.

const $ = (id) => document.getElementById(id);
const form = $("عمل");
const slug = form.dataset.slug;
const area = $("الشيفرة");
const box = $("الناتج");
const verdict = $("النتيجة");
const run = $("شغل");
const submit = $("سلم");
const reset = $("أعد");
const asks = /(^|[^\p{L}\p{N}_])[اأ]قر[اأ]\s*\(/u;

// المسودة تبقى مع تحديث الصفحة، وتذهب مع إغلاقها: جهاز المدرسة يستعمله أكثر من طالب.
const key = `مسودة ${slug}`;
const keep = (text) => {
  try {
    sessionStorage.setItem(key, text);
  } catch {}
};
const start = $("البداية").value;
let draft = null;
try {
  draft = sessionStorage.getItem(key);
} catch {}
if (draft && !verdict.textContent.trim()) area.value = draft;

/** @type {import("../../../editor/web/src/embed").Tutor | undefined} */
let editor;
let running = false;

const code = () => editor?.code() ?? area.value;
const inBrowser = () => editor && (editor.canRead || !asks.test(code()));

function changed() {
  keep(code());
  $("إدخال").hidden = !!inBrowser() || !asks.test(code());
}

function note(text) {
  const el = document.createElement("span");
  el.className = "note";
  el.textContent = text;
  box.replaceChildren(el);
}

function setRunning(yes) {
  running = yes;
  run.textContent = yes ? "أوقف" : "شغّل";
}

/** يرسل JSON، ويرفع خطأ رسالته ما قاله الخادم. */
async function post(path, body) {
  let reply;
  try {
    reply = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify(body),
    });
  } catch {
    throw new Error("لا يصل المتصفح إلى الموقع. تأكد من الاتصال ثم حاول.");
  }
  if (!reply.ok) throw new Error((await reply.text()) || "تعذر الطلب. حاول مرة أخرى.");
  return reply.json();
}

// ───── التشغيل ─────

async function runOnServer() {
  setRunning(true);
  run.disabled = true;
  note("يعمل…");
  try {
    const r = await post("/شغل", { الشيفرة: code(), الإدخال: $("الأجوبة").value });
    box.replaceChildren(r.الناتج);
    const e = r.الخطأ;
    if (e) {
      const el = document.createElement("div");
      el.className = "error";
      for (const [kind, text] of [["title", e.الرسالة], ["label", e.عند_المكان], ...e.المساعدة.map((m) => ["help", m])]) {
        const part = document.createElement("div");
        part.className = kind;
        part.textContent = text;
        el.append(part);
      }
      if (e.السطر) el.children[0].after(lineButton(e.السطر));
      box.append(el);
    } else if (r.الحد) box.append(` توقف: تجاوز حد ${r.الحد}.`);
    else if (!r.الناتج) note("انتهى البرنامج، ولم يطبع شيئاً");
  } catch (e) {
    note(e.message);
  }
  run.disabled = false;
  setRunning(false);
}

function lineButton(line) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "place";
  b.dataset.line = line;
  b.textContent = `السطر ${Number(line).toLocaleString("ar-EG", { useGrouping: false })}`;
  return b;
}

function go() {
  if (running) return editor?.stop();
  verdict.replaceChildren();
  if (inBrowser()) editor.run();
  else runOnServer();
}

run.addEventListener("click", go);
document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.repeat) {
    e.preventDefault();
    go();
  }
});

/** يذهب إلى سطر ذُكر في خطأ. */
function goTo(line) {
  if (editor) return editor.goTo(line);
  const before = area.value.split("\n").slice(0, line - 1).join("\n").length + (line > 1 ? 1 : 0);
  area.focus();
  area.setSelectionRange(before, before + (area.value.split("\n")[line - 1] ?? "").length);
}

const western = (s) => Number(String(s).replace(/[٠-٩]/g, (d) => "٠١٢٣٤٥٦٧٨٩".indexOf(d)));
document.addEventListener("click", (e) => {
  const line = e.target.closest("[data-line]");
  if (line) goTo(western(line.dataset.line));
  if (e.target.closest("[data-ask]")) ask("");
});

// ───── التسليم ─────

form.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (running) editor?.stop();
  submit.disabled = true;
  submit.textContent = "يصحَّح…";
  try {
    const r = await post(`/سلم/${encodeURIComponent(slug)}`, { الشيفرة: code() });
    verdict.innerHTML = r.html;
    if (r.نجح) for (const a of document.querySelectorAll(".نقاط .هنا")) a.classList.add("محلول");
    // من سلّم من الصفحة الأولى لا مرشد فيها، فسؤاله في صفحة الدرس.
    if (!$("المرشد")) {
      const b = verdict.querySelector("[data-ask]");
      b?.replaceWith(Object.assign(document.createElement("a"), {
        className: "زر",
        href: `/درس/${encodeURIComponent(slug)}`,
        textContent: "افتح الدرس، ففيه تلميحات ومرشد",
      }));
    }
    const sheet = verdict.firstElementChild;
    sheet?.focus({ preventScroll: true });
    sheet?.scrollIntoView({ block: "nearest" });
  } catch (err) {
    verdict.replaceChildren(Object.assign(document.createElement("p"), { className: "شكوى", textContent: err.message }));
  }
  submit.disabled = false;
  submit.textContent = "سلّم الحل";
});

reset.addEventListener("click", () => {
  if (code() !== start && !confirm("تعود الشيفرة إلى بدايتها ويذهب ما كتبته. أتريد ذلك؟")) return;
  if (editor) editor.setCode(start);
  else area.value = start;
  changed();
  verdict.replaceChildren();
});

// ───── التلميحات ─────

const hint = $("تلميح");
if (hint) {
  let left = western(hint.dataset.left);
  const show = () => {
    hint.hidden = left === 0;
    hint.textContent = $("التلميحات").children.length ? "تلميح آخر" : "أعطني تلميحاً";
  };
  show();
  hint.addEventListener("click", async () => {
    hint.disabled = true;
    try {
      const r = await post(`/تلميح/${encodeURIComponent(slug)}`, {});
      const li = document.createElement("li");
      li.innerHTML = r.html;
      $("التلميحات").append(li);
      left = r.بقي;
    } catch (e) {
      say(e.message);
    }
    hint.disabled = false;
    show();
  });
}

// ───── المرشد ─────

const guide = $("المرشد");
let socket;

function say(text) {
  guide?.replaceChildren(Object.assign(document.createElement("p"), { className: "شكوى", textContent: text }));
}

function ask(question) {
  if (!guide) return;
  socket?.close();
  const box = document.createElement("div");
  box.className = "قول-المرشد";
  const text = document.createElement("p");
  text.className = "ينتظر";
  text.textContent = "يقرأ برنامجك";
  box.append(text);
  guide.replaceChildren(box);
  guide.scrollIntoView({ block: "nearest" });

  let said = "";
  let ended = false;
  const mine = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/اسأل/${encodeURIComponent(slug)}`);
  socket = mine;
  mine.onopen = () => mine.send(JSON.stringify({ الشيفرة: code(), السؤال: question }));
  mine.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.نوع === "جملة") {
      said += m.النص;
      text.textContent = said.trimStart();
    } else if (m.نوع === "خطأ") {
      ended = true;
      say(m.النص);
    } else if (m.نوع === "كتاب") {
      ended = true;
      text.className = "";
      if (said) {
        const small = document.createElement("small");
        small.textContent = "كتبه ذكاء اصطناعي يعمل على جهاز المعلم، وقد يخطئ. نتيجة الفحص هي الحكم.";
        box.append(small);
      } else box.remove();
      if (m.مقاطع.length) guide.append(...m.مقاطع.map(passage));
      else if (!said) say("لم أجد في الكتاب شيئاً عن هذا. جرّب كلمات أخرى، أو خذ تلميحاً.");
      if (!said && m.مقاطع.length) guide.querySelector("details").open = true;
    }
  };
  mine.onclose = () => {
    if (!ended && socket === mine) say("انقطع الاتصال بالمرشد. اسأله مرة أخرى.");
  };
}

function passage(m) {
  const el = document.createElement("details");
  el.className = "من-الكتاب";
  const title = document.createElement("summary");
  title.textContent = `من الكتاب: ${m.العنوان.split(" / ").at(-1)}`;
  const body = document.createElement("div");
  body.innerHTML = m.html;
  el.append(title, body);
  return el;
}

const asking = $("اسأل");
if (asking) {
  asking.hidden = false;
  asking.addEventListener("submit", (e) => {
    e.preventDefault();
    ask($("السؤال").value.trim());
  });
}

// ───── المحرر ─────

run.hidden = reset.hidden = false;
area.addEventListener("input", changed);
if (form.dataset.play) {
  try {
    const { mount } = await import(`${form.dataset.play}embed.js`);
    editor = mount(
      { editor: $("محرر"), output: box, ask: $("سؤال-البرنامج") },
      { text: area.value, base: form.dataset.play, label: "برنامجك", changed, running: setRunning },
    );
    area.hidden = true;
  } catch (e) {
    console.warn("تعذر فتح المحرر، فيبقى مربع النص", e);
  }
}
changed();
