// ورشة الطباعة: لوح الطابعة، وأدوات المقاسات، والتنزيل.
// القطع تبنيها ضاد على الخادم وترسلها STL. هنا العرض وحده.
import * as THREE from "three";

const page = document.querySelector("[data-الطباعة]");
const $ = (name) => page.querySelector(`[data-${name}]`);
const catalogue = JSON.parse($("كتالوج").content.textContent);
const designs = new Map(catalogue.flatMap((s) => s["التصاميم"]).map((d) => [d["الاسم"], d]));
const arabic = (n, digits = 1) =>
  new Intl.NumberFormat("ar-JO-u-nu-arab", { maximumFractionDigits: digits, useGrouping: false }).format(n);
const latin = (t) =>
  t.replace(/[٠-٩]/g, (d) => "٠١٢٣٤٥٦٧٨٩".indexOf(d)).replace("٫", ".").trim();
const readable = (name) => name.replaceAll("_", " ");
const calm = matchMedia("(prefers-reduced-motion: reduce)");

let design = null; // وصف التصميم من الكتالوج
let recipe = null; // رمز ما صممه Claude، إن لم يكن من الكتالوج
let values = {};
let built = null;
let plate = 0;

// ───── المشهد ─────

const stage = $("مسرح");
const GLAZES = [0x2453b8, 0x0f8a8f, 0xd8432b, 0x8fb4dc, 0xe2a93b, 0x51628a];

/** يقرأ STL الثنائي، ويجعل المنحنيات ملساء ويترك الحواف الحادة حادة. */
function geometry(text) {
  const bytes = Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  const view = new DataView(bytes.buffer);
  const count = view.getUint32(80, true);
  const position = new Float32Array(count * 9);
  const face = new Float32Array(count * 3);
  const around = new Map();
  const keys = new Array(count * 3);
  const a = new THREE.Vector3(), b = new THREE.Vector3(), c = new THREE.Vector3();
  for (let t = 0; t < count; t++) {
    const at = 84 + t * 50 + 12;
    for (let i = 0; i < 9; i++) position[t * 9 + i] = view.getFloat32(at + i * 4, true);
    a.fromArray(position, t * 9);
    b.fromArray(position, t * 9 + 3).sub(a);
    c.fromArray(position, t * 9 + 6).sub(a);
    b.cross(c); // طوله ضعف المساحة، فالوجه الكبير يزن أكثر
    b.toArray(face, t * 3);
    for (let v = 0; v < 3; v++) {
      const p = t * 9 + v * 3;
      const key = `${Math.round(position[p] * 500)},${Math.round(position[p + 1] * 500)},${Math.round(position[p + 2] * 500)}`;
      keys[t * 3 + v] = key;
      const list = around.get(key);
      if (list) list.push(t);
      else around.set(key, [t]);
    }
  }
  const normal = new Float32Array(count * 9);
  const crease = Math.cos(THREE.MathUtils.degToRad(32));
  for (let t = 0; t < count; t++) {
    const x = face[t * 3], y = face[t * 3 + 1], z = face[t * 3 + 2];
    const size = Math.hypot(x, y, z) || 1;
    for (let v = 0; v < 3; v++) {
      let nx = 0, ny = 0, nz = 0;
      for (const o of around.get(keys[t * 3 + v])) {
        const ox = face[o * 3], oy = face[o * 3 + 1], oz = face[o * 3 + 2];
        const other = Math.hypot(ox, oy, oz) || 1;
        if ((x * ox + y * oy + z * oz) / (size * other) >= crease) { nx += ox; ny += oy; nz += oz; }
      }
      const total = Math.hypot(nx, ny, nz) || 1;
      normal.set([nx / total, ny / total, nz / total], t * 9 + v * 3);
    }
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(position, 3));
  g.setAttribute("normal", new THREE.BufferAttribute(normal, 3));
  return g;
}

function viewer() {
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.localClippingEnabled = true;
  renderer.domElement.setAttribute("aria-hidden", "true");
  stage.append(renderer.domElement);
  const scene = new THREE.Scene();
  scene.add(new THREE.HemisphereLight(0xffffff, 0xaec3dc, 1.9));
  const key = new THREE.DirectionalLight(0xffffff, 2.3);
  key.position.set(-120, 260, 170);
  const side = new THREE.DirectionalLight(0xbfe4ee, 0.9);
  side.position.set(200, 90, -80);
  scene.add(key, side);
  const camera = new THREE.PerspectiveCamera(30, 1, 1, 6000);

  // في ضاد ع إلى أعلى، وفي three الأعلى ص.
  const world = new THREE.Group();
  world.rotation.x = -Math.PI / 2;
  const parts = new THREE.Group();
  const bed = new THREE.Group();
  world.add(bed, parts);
  scene.add(world);

  const cut = new THREE.Plane(new THREE.Vector3(0, -1, 0), 1e6);
  const look = { yaw: 0.6, pitch: 0.62, far: 400, y: 20 };
  let wanted = false;

  function draw() {
    wanted = false;
    const flat = Math.cos(look.pitch) * look.far;
    camera.position.set(Math.sin(look.yaw) * flat, look.y + Math.sin(look.pitch) * look.far, Math.cos(look.yaw) * flat);
    camera.lookAt(0, look.y, 0);
    renderer.render(scene, camera);
  }
  const later = () => { if (!wanted) { wanted = true; requestAnimationFrame(draw); } };

  new ResizeObserver(() => {
    const { clientWidth: w, clientHeight: h } = stage;
    if (!w || !h) return;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
    later();
  }).observe(stage);

  function clear(group) {
    for (const m of [...group.children]) { m.geometry.dispose(); m.material.dispose(); group.remove(m); }
  }

  function setBed(w, d) {
    clear(bed);
    const slab = new THREE.Mesh(new THREE.BoxGeometry(w, d, 3), new THREE.MeshStandardMaterial({ color: 0x9db4cf, roughness: 0.95 }));
    slab.position.z = -1.6;
    const lines = [];
    const edgeX = w / 2, edgeY = d / 2;
    for (let x = -Math.floor(edgeX / 10) * 10; x <= edgeX; x += 10) lines.push(x, -edgeY, 0, x, edgeY, 0);
    for (let y = -Math.floor(edgeY / 10) * 10; y <= edgeY; y += 10) lines.push(-edgeX, y, 0, edgeX, y, 0);
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.Float32BufferAttribute(lines, 3));
    bed.add(slab, new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color: 0xdce7f2 })));
  }

  function show(pieces, frame) {
    clear(parts);
    pieces.forEach((p, i) => {
      const g = geometry(p["المتن"]);
      const color = GLAZES[i % GLAZES.length];
      parts.add(new THREE.Mesh(g, new THREE.MeshStandardMaterial({ color, roughness: 0.42, clippingPlanes: [cut] })));
      // ظهر الوجوه بلون واحد يبدو مقطعاً مصمتاً حين تُخفى الطبقات العليا.
      const inside = new THREE.Color(color).lerp(new THREE.Color(0xffffff), 0.45);
      parts.add(new THREE.Mesh(g, new THREE.MeshBasicMaterial({ color: inside, side: THREE.BackSide, clippingPlanes: [cut] })));
    });
    if (frame) {
      const box = new THREE.Box3();
      for (const m of parts.children) { m.geometry.computeBoundingBox(); box.union(m.geometry.boundingBox); }
      const size = box.getSize(new THREE.Vector3());
      const radius = Math.max(size.length() / 2, 22);
      const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2)) * Math.min(1, camera.aspect);
      look.far = (radius / half) * 1.12;
      look.y = size.z / 2;
    }
    later();
  }

  // سحب ليدور، وعجلة أو إصبعان ليقترب، والأسهم لمن لا يسحب.
  const fingers = new Map();
  const zoom = (by) => { look.far = Math.min(1800, Math.max(40, look.far * by)); later(); };
  const turn = (x, y) => { look.yaw += x; look.pitch = Math.min(1.5, Math.max(-0.3, look.pitch + y)); later(); };
  stage.addEventListener("pointerdown", (e) => { stage.setPointerCapture(e.pointerId); fingers.set(e.pointerId, [e.clientX, e.clientY]); });
  stage.addEventListener("pointermove", (e) => {
    const old = fingers.get(e.pointerId);
    if (!old) return;
    const others = [...fingers].filter(([id]) => id !== e.pointerId).map(([, p]) => p);
    if (others.length) {
      const [o] = others;
      zoom(Math.hypot(old[0] - o[0], old[1] - o[1]) / Math.max(1, Math.hypot(e.clientX - o[0], e.clientY - o[1])));
    } else turn(-(e.clientX - old[0]) * 0.008, (e.clientY - old[1]) * 0.006);
    fingers.set(e.pointerId, [e.clientX, e.clientY]);
  });
  for (const end of ["pointerup", "pointercancel"]) stage.addEventListener(end, (e) => fingers.delete(e.pointerId));
  stage.addEventListener("wheel", (e) => { e.preventDefault(); zoom(Math.exp(e.deltaY * 0.0012)); }, { passive: false });
  stage.tabIndex = 0;
  stage.addEventListener("keydown", (e) => {
    const move = { ArrowLeft: [-0.15, 0], ArrowRight: [0.15, 0], ArrowUp: [0, 0.1], ArrowDown: [0, -0.1] }[e.key];
    if (move) turn(...move);
    else if (e.key === "+" || e.key === "=") zoom(0.88);
    else if (e.key === "-") zoom(1.14);
    else return;
    e.preventDefault();
  });
  return { setBed, show, cutAt: (h) => { cut.constant = h; later(); } };
}

let view = null;
try { view = viewer(); } catch { stage.textContent = "متصفحك لا يعرض الرسم ثلاثي الأبعاد. ما زال بإمكانك تغيير المقاسات وتنزيل الملف."; }

// ───── أدوات المقاسات ─────

const form = $("قيم");

function field(p) {
  const row = document.createElement("div");
  row.className = "مقاس";
  const name = p["الاسم"], id = `قيمة-${name}`;
  const label = document.createElement("label");
  label.htmlFor = id;
  label.textContent = readable(name);
  const hint = document.createElement("small");
  hint.id = `${id}-شرح`;
  hint.textContent = p["الشرح"];
  let input;
  const type = p["النوع"];
  if (type === "منطقي") {
    input = Object.assign(document.createElement("input"), { type: "checkbox" });
    input.addEventListener("change", () => change(name, input.checked));
    row.classList.add("نعم-لا");
  } else if (type === "اختيار") {
    input = document.createElement("select");
    for (const o of p["الخيارات"]) input.add(new Option(readable(o), o));
    input.addEventListener("change", () => change(name, input.value));
  } else if (type === "نص") {
    input = Object.assign(document.createElement("input"), { type: "text", maxLength: 40, autocomplete: "off", dir: "auto" });
    input.addEventListener("input", () => change(name, input.value));
  } else {
    const low = p["الأدنى"], high = p["الأعلى"];
    const step = type === "صحيح" ? 1 : high - low > 30 ? 1 : high - low > 6 ? 0.5 : 0.1;
    input = Object.assign(document.createElement("input"), { type: "text", inputMode: "decimal", autocomplete: "off" });
    const slide = Object.assign(document.createElement("input"), { type: "range", min: low, max: high, step, tabIndex: -1 });
    slide.setAttribute("aria-hidden", "true");
    slide.addEventListener("input", () => { input.value = arabic(+slide.value, 2); change(name, +slide.value); });
    const typed = () => {
      const n = Number(latin(input.value));
      if (input.value.trim() !== "" && Number.isFinite(n)) { slide.value = n; change(name, n); }
      else fill();
    };
    input.addEventListener("change", typed);
    input.addEventListener("keydown", (e) => {
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      e.preventDefault();
      const n = Math.min(high, Math.max(low, values[name] + (e.key === "ArrowUp" ? step : -step)));
      input.value = arabic(n, 2);
      typed();
    });
    row.slide = slide;
  }
  input.id = id;
  input.setAttribute("aria-describedby", hint.id);
  row.input = input;
  row.param = p;
  const unit = document.createElement("span");
  unit.className = "وحدة-القيمة";
  unit.textContent = type === "عدد" ? p["الوحدة"] : "";
  const words = document.createElement("div");
  words.append(label, hint);
  row.append(words, input, unit, ...(row.slide ? [row.slide] : []));
  return row;
}

/** يضع القيم الحالية في الأدوات، إلا أداة يكتب فيها الزائر الآن. */
function fill() {
  for (const row of form.children) {
    const v = values[row.param["الاسم"]];
    if (row.param["النوع"] === "منطقي") row.input.checked = v;
    else if (row.slide) {
      row.slide.value = v;
      row.input.value = arabic(v, 2);
    } else if (row.input !== document.activeElement) row.input.value = v;
  }
}

let timer = 0;
function change(name, value) {
  values = { ...values, [name]: value };
  clearTimeout(timer);
  timer = setTimeout(() => build(false), 220);
}

form.addEventListener("submit", (e) => e.preventDefault());

// ───── البناء ─────

const printer = $("طابعة");
const state = $("حال");
let running = null;

async function post(path, body, signal) {
  const r = await fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body), signal });
  if (!r.ok) throw new Error(r.status === 429 ? "طلبت كثيراً في وقت قصير. انتظر قليلاً ثم أعد." : "تعذر الوصول إلى الخادم. أعد المحاولة.");
  return r.json();
}

const key = () => recipe ?? design["الاسم"];

async function build(frame) {
  running?.abort();
  const mine = (running = new AbortController());
  const slow = setTimeout(() => { state.className = "حال-البناء"; state.textContent = "نبني القطعة"; }, 250);
  try {
    const r = await post("/طباعة/قطعة", { "الاسم": key(), "القيم": JSON.stringify(values), "الطابعة": printer.value }, mine.signal);
    if (mine.signal.aborted) return;
    clearTimeout(slow);
    if (r["الخطأ"]) {
      // تبقى آخر قطعة صحيحة ظاهرة، ولا ننزّل غيرها باسمها.
      state.className = "حال-البناء خلل";
      state.textContent = r["الخطأ"];
      downloads(false);
      return;
    }
    state.textContent = "";
    const resized = !built || built["اللوح"]["الاسم"] !== r["اللوح"]["الاسم"];
    built = r;
    if (!recipe) values = r["القيم"];
    if (plate >= r["الألواح"].length) plate = 0;
    if (resized) view?.setBed(r["اللوح"]["العرض"], r["اللوح"]["العمق"]);
    fill();
    show(frame || resized);
    remember();
  } catch (e) {
    clearTimeout(slow);
    if (e.name === "AbortError") return;
    state.className = "حال-البناء خلل";
    state.textContent = e instanceof TypeError ? "تعذر الوصول إلى الخادم. أعد المحاولة." : e.message;
  }
}

function minutes(m) {
  const h = Math.floor(m / 60), rest = Math.round(m % 60);
  const hours = h === 0 ? "" : h === 1 ? "ساعة" : h === 2 ? "ساعتان" : `${arabic(h)} ${h <= 10 ? "ساعات" : "ساعة"}`;
  const mins = rest === 0 ? "" : `${arabic(rest)} ${rest >= 3 && rest <= 10 ? "دقائق" : "دقيقة"}`;
  return [hours, mins].filter(Boolean).join(" و");
}

function pairs(list, rows) {
  list.replaceChildren(...rows.map(([name, value]) => {
    const row = document.createElement("div");
    row.append(Object.assign(document.createElement("dt"), { textContent: name }), Object.assign(document.createElement("dd"), { textContent: value }));
    return row;
  }));
}

const layers = $("طبقات");

function show(frame) {
  const plates = built["الألواح"], p = plates[plate];
  view?.show(p["القطع"], frame);
  const count = Math.max(1, Math.ceil(p["الارتفاع"] / built["الطبقة"]));
  layers.max = count;
  layers.value = count;
  layer();
  const grams = plates.reduce((s, x) => s + x["الغرامات"], 0);
  const time = plates.reduce((s, x) => s + x["الدقائق"], 0);
  pairs($("كلفة"), [["الوقت", `نحو ${minutes(time)}`], ["الوزن", `${arabic(grams)} غ من ${built["الخامة"]}`], ["الارتفاع", `${arabic(p["الارتفاع"])} مم`]]);
  pairs($("إعدادات"), built["الإعدادات"]);
  $("ملاحظات").replaceChildren(
    ...built["المشكلات"].map((t) => Object.assign(document.createElement("li"), { textContent: t, className: "خلل" })),
    ...built["الملاحظات"].map((t) => Object.assign(document.createElement("li"), { textContent: t })),
  );
  const tabs = $("ألواح");
  tabs.hidden = plates.length < 2;
  tabs.replaceChildren(...plates.map((_, i) => {
    const b = Object.assign(document.createElement("button"), { type: "button", textContent: `اللوح ${arabic(i + 1)}` });
    b.setAttribute("aria-pressed", i === plate);
    b.addEventListener("click", () => { plate = i; show(true); });
    return b;
  }));
  downloads(true);
  code();
}

function layer() {
  const n = +layers.value, all = +layers.max;
  view?.cutAt(n === all ? 1e6 : n * built["الطبقة"] + 0.001);
  $("طبقة").textContent = n === all ? `${arabic(all)} طبقة` : `${arabic(n)} من ${arabic(all)}`;
}
layers.addEventListener("input", layer);

function downloads(ready) {
  for (const a of page.querySelectorAll("[data-نزل]")) {
    if (!ready) { a.removeAttribute("href"); continue; }
    const q = new URLSearchParams({ "ت": key(), "ق": JSON.stringify(values), "ط": printer.value, "ل": plate, "ص": a.dataset["نزل"] });
    a.href = `/طباعة/ملف?${q}`;
  }
}

function code() {
  $("قسم-الشيفرة").hidden = !!recipe;
  if (recipe) return;
  const written = (v) => (typeof v === "boolean" ? (v ? "صح" : "خطأ") : typeof v === "number" ? arabic(v, 2) : JSON.stringify(v));
  const changed = design["المعاملات"].filter((p) => values[p["الاسم"]] !== p["القيمة"]).map((p) => `"${p["الاسم"]}": ${written(values[p["الاسم"]])}`);
  const name = design["الاسم"];
  $("شيفرة").textContent = `استورد تصاميم\n\nمتغير القطعة = تصاميم.هات("${name}")\nالقطعة.احفظ("${name.replaceAll(" ", "_")}.3mf"${changed.length ? `، {${changed.join("، ")}}` : ""})`;
}

/** رابط الصفحة يحمل التصميم وقيمه، فمن نسخه وجد القطعة نفسها. */
function remember() {
  if (recipe) return history.replaceState(null, "", "/طباعة");
  const changed = Object.fromEntries(design["المعاملات"].filter((p) => values[p["الاسم"]] !== p["القيمة"]).map((p) => [p["الاسم"], values[p["الاسم"]]]));
  const q = new URLSearchParams({ "ت": design["الاسم"] });
  if (Object.keys(changed).length) q.set("ق", JSON.stringify(changed));
  history.replaceState(null, "", `/طباعة?${q}`);
}

function open(name, given = {}) {
  recipe = null;
  design = designs.get(name) ?? designs.values().next().value;
  values = { ...Object.fromEntries(design["المعاملات"].map((p) => [p["الاسم"], p["القيمة"]])), ...given };
  plate = 0;
  $("اسم").textContent = design["الاسم"];
  $("شرح").textContent = design["الشرح"];
  form.replaceChildren(...design["المعاملات"].map(field));
  $("أصلية").hidden = false;
  for (const b of page.querySelectorAll("[data-تصميم]")) b.toggleAttribute("aria-current", b.dataset["تصميم"] === design["الاسم"]);
  fill();
  return build(true);
}

/** قطعة صممها Claude: لا مقاسات لها، وتُعدّل بالكلام. */
function openRecipe(id, name) {
  recipe = id;
  values = {};
  plate = 0;
  $("اسم").textContent = name;
  $("شرح").textContent = "تصميم جديد من Claude، بُني هنا وفُحص.";
  form.replaceChildren();
  $("أصلية").hidden = true;
  for (const b of page.querySelectorAll("[data-تصميم]")) b.removeAttribute("aria-current");
  return build(true);
}

$("أصلية").addEventListener("click", () => open(design["الاسم"]));
printer.addEventListener("change", () => { try { localStorage.setItem("ضاد.طابعتي", printer.value); } catch {} build(true); });
page.addEventListener("click", (e) => {
  const b = e.target.closest("[data-تصميم]");
  if (!b) return;
  open(b.dataset["تصميم"]);
  page.querySelector(".طاولة").scrollIntoView({ block: "start", behavior: calm.matches ? "auto" : "smooth" });
});

// ───── الطلب بالكلام ─────

const ask = $("طلب");
const box = ask.querySelector("textarea");
const send = ask.querySelector("button");
const news = $("خبر");
const grow = () => { box.style.height = "auto"; box.style.height = `${box.scrollHeight}px`; };
box.addEventListener("input", grow);
box.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); ask.requestSubmit(); } });
$("أمثلة").addEventListener("click", (e) => {
  if (e.target.tagName !== "BUTTON") return;
  box.value = e.target.textContent;
  ask.querySelector('[value="جديد"]').checked = true;
  grow();
  ask.requestSubmit();
});
ask.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (send.disabled) return;
  const text = box.value.trim();
  if (!text) { box.focus(); return; }
  const edit = new FormData(ask).get("الفعل") === "عدل";
  send.disabled = true;
  news.textContent = "نفهم طلبك";
  try {
    const r = await post("/طباعة/افهم", { "الطلب": text, "الحالي": edit ? key() : "", "القيم": JSON.stringify(values), "الطابعة": printer.value });
    if (r["الخطأ"]) { news.textContent = r["الخطأ"]; return; }
    const same = edit && !r["الرمز"] && JSON.stringify(r["القيم"]) === JSON.stringify(values);
    if (r["الرمز"]) await openRecipe(r["الرمز"], r["الاسم"]);
    else await open(r["الاسم"], r["القيم"]);
    news.textContent = [same ? "" : edit ? "عدّلناها." : `اخترنا «${r["الاسم"]}». غيّر مقاساتها في الأسفل، أو اختر غيرها من القائمة.`, ...r["الملاحظات"]].filter(Boolean).join(" ");
  } catch (err) {
    news.textContent = err instanceof TypeError ? "تعذر الوصول إلى الخادم. أعد المحاولة." : err.message;
  } finally {
    send.disabled = false;
  }
});

// ───── البداية ─────

try {
  const mine = localStorage.getItem("ضاد.طابعتي");
  if (mine && [...printer.options].some((o) => o.value === mine)) printer.value = mine;
} catch {}
const start = new URLSearchParams(location.search);
let given = {};
try { given = JSON.parse(start.get("ق") ?? "{}"); } catch {}
open(start.get("ت") ?? "", given);
