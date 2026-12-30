// يرسم مشهداً بنته وحدة «مشهد». الأشكال محسوبة في ضاد، وهنا الضوء والظل والكاميرا والحركة.
// يُلصق كما هو في صفحة «إلى_html»، فلا يستعمل مكتبة ولا يطلب شيئاً من الشبكة.
(() => {
"use strict";
const data = JSON.parse(document.getElementById("scene").textContent);
const canvas = document.querySelector("canvas");
const layer = document.getElementById("labels");
const bar = document.getElementById("bar");
const embedded = window.parent !== window;
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
if (!gl) {
  document.getElementById("sorry").hidden = false;
  return;
}

// ───── الحساب: متجهات ومصفوفات عمودية الترتيب ─────

const RAD = Math.PI / 180;
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const unit = (a) => { const l = Math.hypot(...a) || 1; return a.map((x) => x / l); };
const linear = (c) => c.map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4));

function mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++)
    for (let r = 0; r < 4; r++)
      o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
  return o;
}

function look(eye, to) {
  const z = unit(sub(eye, to));
  const x = unit(cross(Math.abs(z[1]) > 0.9999 ? [0, 0, -1] : [0, 1, 0], z));
  const y = cross(z, x);
  return [x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1];
}

/** دوران: حول ص، ثم س، ثم ع. */
function turn(r) {
  const [cx, cy, cz] = r.map((d) => Math.cos(d * RAD));
  const [sx, sy, sz] = r.map((d) => Math.sin(d * RAD));
  return [
    cy * cz + sy * sx * sz, cx * sz, -sy * cz + cy * sx * sz, 0,
    -cy * sz + sy * sx * cz, cx * cz, sy * sz + cy * sx * cz, 0,
    sy * cx, -sx, cy * cx, 0,
    0, 0, 0, 1,
  ];
}

const AXES = [0, 1, 2].map((k) => (d) => turn([0, 1, 2].map((i) => (i === k ? d : 0))));

// ───── الحركة: موضع كل جسم في لحظة ─────

const wave = (t, period) => Math.sin((t / period) * 2 * Math.PI);

/** نقطة على طريق يمر بالنقاط كلها، بسرعة ثابتة بينها. */
function along({ pts, len, t: period, back }, time) {
  const total = len[len.length - 1];
  if (!total) return pts[0];
  let k = (time / period) % 1;
  if (back) {
    k = k < 0.5 ? k * 2 : 2 - k * 2;
    k = k * k * (3 - 2 * k);
  }
  const at = k * total;
  let i = 1;
  while (i < len.length - 1 && len[i] < at) i++;
  const part = (at - len[i - 1]) / (len[i] - len[i - 1] || 1);
  return pts[i].map((x, c) => pts[i - 1][c] + (x - pts[i - 1][c]) * part);
}

const nodes = data.nodes;
for (const n of nodes) {
  n.rot = turn(n.r);
  n.world = new Float32Array(16);
  n.color = [...linear(n.c.slice(0, 3)), n.c[3]];
  for (const a of n.a)
    if (a.k === "path") {
      if (!a.back) a.pts = [...a.pts, a.pts[0]];
      a.len = [0];
      for (let i = 1; i < a.pts.length; i++) a.len.push(a.len[i - 1] + Math.hypot(...sub(a.pts[i], a.pts[i - 1])));
    }
}
const moving = nodes.some((n) => n.a.length) || data.spin > 0;

function place(time) {
  for (const n of nodes) {
    let p = n.p;
    let r = n.rot;
    let s = 1;
    for (const a of n.a) {
      if (a.k === "path") p = along(a, time);
      else if (a.k === "spin") r = mul(r, AXES[a.ax](((time / a.t) * 360) % 360));
      else if (a.k === "swing") r = mul(r, AXES[a.ax](a.deg * wave(time, a.t)));
      else s *= 1 + (a.by - 1) * (0.5 - 0.5 * Math.cos((time / a.t) * 2 * Math.PI));
    }
    const m = Float32Array.from(r);
    for (let c = 0; c < 3; c++) for (let i = 0; i < 3; i++) m[c * 4 + i] *= n.s[c] * s;
    m[12] = p[0]; m[13] = p[1]; m[14] = p[2];
    n.world = n.up < 0 ? m : mul(nodes[n.up].world, m);
    if (n.mesh < 0) continue;
    // المقاس للشكل وحده، ولا يرثه أبناء الجسم.
    n.body = n.world.slice();
    for (let c = 0; c < 3; c++) for (let i = 0; i < 3; i++) n.body[c * 4 + i] *= n.size[c];
  }
}

// ───── حدود المشهد: منها الكاميرا والظل ─────

for (const m of data.meshes) {
  m.n ??= m.p; // كرة نصف قطرها ١: العمود هو الموضع نفسه
  m.lo = [Infinity, Infinity, Infinity];
  m.hi = [-Infinity, -Infinity, -Infinity];
  m.p.forEach((x, i) => {
    m.lo[i % 3] = Math.min(m.lo[i % 3], x);
    m.hi[i % 3] = Math.max(m.hi[i % 3], x);
  });
}
const lo = [Infinity, Infinity, Infinity];
const hi = [-Infinity, -Infinity, -Infinity];
let wide = 0;
const longest = Math.min(60, Math.max(0, ...nodes.flatMap((n) => n.a.map((a) => a.t))));
const looks = moving ? 24 : 1;
for (let k = 0; k < looks; k++) {
  place((k / looks) * longest);
  for (const n of nodes) {
    if (n.mesh < 0 && !n.label) continue;
    const box = n.mesh < 0 ? { lo: [0, 0, 0], hi: [0, 0, 0] } : data.meshes[n.mesh];
    const w = n.body ?? n.world;
    for (let c = 0; c < 8; c++) {
      const [x, y, z] = [0, 1, 2].map((i) => (c >> i & 1 ? box.hi[i] : box.lo[i]));
      const q = [0, 1, 2].map((i) => w[i] * x + w[4 + i] * y + w[8 + i] * z + w[12 + i]);
      wide = Math.max(wide, Math.hypot(...q));
      if (n.ground) continue;
      q.forEach((v, i) => { lo[i] = Math.min(lo[i], v); hi[i] = Math.max(hi[i], v); });
    }
  }
}
if (lo[0] > hi[0]) { lo.fill(-1); hi.fill(1); }
const middle = lo.map((v, i) => (v + hi[i]) / 2);
const radius = Math.max(0.01, Math.hypot(...sub(hi, lo)) / 2);

// ───── البرامج ─────

const COMMON = `#version 300 es
precision highp float;
uniform vec3 skyTop, skyLow;
vec3 sky(vec3 d) { return mix(skyLow, skyTop, smoothstep(0.0, 0.7, d.y)); }
vec3 finish(vec3 c) {
  float x = min(c.r, min(c.g, c.b));
  c -= x < 0.08 ? x - 6.25 * x * x : 0.04;
  float peak = max(c.r, max(c.g, c.b));
  if (peak > 0.76) {
    float now = 1.0 - 0.0576 / (peak - 0.52);
    c = mix(c * now / peak, vec3(now), 1.0 - 1.0 / (0.15 * (peak - now) + 1.0));
  }
  return mix(c * 12.92, 1.055 * pow(max(c, 0.0), vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
`;

const BODY_V = `#version 300 es
layout(location=0) in vec3 p;
layout(location=1) in vec3 n;
layout(location=2) in mat4 M;
layout(location=6) in vec4 color;
layout(location=7) in vec3 matter;
uniform mat4 view;
out vec3 at, normal;
out vec4 paint;
out vec3 kind;
void main() {
  vec4 w = M * vec4(p, 1.0);
  at = w.xyz;
  normal = transpose(inverse(mat3(M))) * n;
  paint = color;
  kind = matter;
  gl_Position = view * w;
}`;

const LAMPS = 8;
const BODY_F = `${COMMON}
precision highp sampler2DShadow;
in vec3 at, normal;
in vec4 paint;
in vec3 kind;
uniform vec3 eye, sunDir, sunColor;
uniform float fog, clear, texel;
uniform mat4 sunView;
uniform sampler2DShadow shade;
uniform int lamps;
uniform vec3 lampAt[${LAMPS}], lampColor[${LAMPS}];
uniform float lampReach[${LAMPS}];
out vec4 result;

float lit(vec3 n) {
  vec4 q = sunView * vec4(at + n * texel * 1.5, 1.0);
  vec3 s = q.xyz * 0.5 + 0.5;
  if (s.x < 0.0 || s.x > 1.0 || s.y < 0.0 || s.y > 1.0) return 1.0;
  s.z = min(s.z - 0.0006, 0.9999);
  vec2 size = 1.0 / vec2(textureSize(shade, 0));
  float sum = 0.0;
  for (int x = -1; x <= 1; x++) for (int y = -1; y <= 1; y++) sum += texture(shade, s + vec3(vec2(x, y) * size, 0.0));
  return sum / 9.0;
}

vec3 light(vec3 n, vec3 v, vec3 l, vec3 power, vec3 base, vec3 f0, float rough) {
  float nl = max(dot(n, l), 0.0);
  if (nl == 0.0) return vec3(0.0);
  vec3 h = normalize(l + v);
  float nv = max(dot(n, v), 0.001), nh = max(dot(n, h), 0.0), a = rough * rough;
  float d = nh * nh * (a * a - 1.0) + 1.0;
  float spread = a * a / (3.14159 * d * d);
  float k = a * 0.5;
  float mask = 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
  vec3 f = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
  return (base * (1.0 - f) / 3.14159 + spread * mask * f) * power * nl;
}

void main() {
  vec3 v = normalize(eye - at);
  vec3 n = normalize(normal);
  if (dot(n, v) < 0.0 && !gl_FrontFacing) n = -n;
  float rough = kind.x, metal = kind.y;
  vec3 base = paint.rgb * (1.0 - metal);
  vec3 f0 = mix(vec3(0.04), paint.rgb, metal);
  vec3 around = mix(skyLow * vec3(0.42, 0.4, 0.38), mix(skyLow, skyTop, 0.35), n.y * 0.5 + 0.5);
  vec3 edge = f0 + (max(vec3(1.0 - rough), f0) - f0) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
  vec3 mirror = reflect(-v, n);
  vec3 seen = mix(mix(skyLow * 0.4, sky(mirror), smoothstep(-0.25, 0.1, mirror.y)), around, rough);
  vec3 c = base * around * 0.75 + seen * edge;
  c += light(n, v, sunDir, sunColor * lit(n), base, f0, rough);
  for (int i = 0; i < lamps; i++) {
    vec3 to = lampAt[i] - at;
    float far = length(to);
    float fade = clamp(1.0 - pow(far / lampReach[i], 4.0), 0.0, 1.0);
    c += light(n, v, to / far, lampColor[i] * fade * fade / (far * far + 0.05), base, f0, rough);
  }
  c += paint.rgb * kind.z;
  c = mix(skyLow, c, exp(-pow(max(length(eye - at) - clear, 0.0) * fog, 2.0)));
  result = vec4(finish(c), paint.a);
}`;

const SHADE_V = `#version 300 es
layout(location=0) in vec3 p;
layout(location=2) in mat4 M;
uniform mat4 view;
void main() { gl_Position = view * M * vec4(p, 1.0); }`;
const SHADE_F = `#version 300 es
void main() {}`;

const SKY_V = `#version 300 es
uniform vec3 right, up, ahead;
out vec3 ray;
void main() {
  vec2 q = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
  ray = ahead + right * q.x + up * q.y;
  gl_Position = vec4(q, 1.0, 1.0);
}`;
const SKY_F = `${COMMON}
in vec3 ray;
out vec4 result;
void main() { result = vec4(finish(sky(normalize(ray))), 1.0); }`;

function program(vertex, fragment) {
  const p = gl.createProgram();
  for (const [kind, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
    const s = gl.createShader(kind);
    gl.shaderSource(s, text);
    gl.compileShader(s);
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost())
    throw new Error([...gl.getAttachedShaders(p).map((s) => gl.getShaderInfoLog(s)), gl.getProgramInfoLog(p)].join("\n"));
  const at = {};
  for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i++) {
    const name = gl.getActiveUniform(p, i).name;
    at[name.replace("[0]", "")] = gl.getUniformLocation(p, name);
  }
  return { p, at };
}

// ───── ما في بطاقة الرسوم ─────

const STRIDE = 23; // مصفوفة ١٦، ولون ٤، ومادة ٣
const SHADOW = 2048;
let g;

function build() {
  g = {
    body: program(BODY_V, BODY_F),
    shade: program(SHADE_V, SHADE_F),
    sky: program(SKY_V, SKY_F),
    empty: gl.createVertexArray(),
  };
  const batches = new Map();
  const glass = [];
  nodes.forEach((n) => {
    if (n.mesh < 0) return;
    if (n.c[3] < 1) return void glass.push(n);
    const key = `${n.mesh} ${n.ground}`;
    if (!batches.has(key)) batches.set(key, []);
    batches.get(key).push(n);
  });
  g.batches = [...batches.values()].map((list) => batch(list[0].mesh, list));
  g.glass = glass.map((n) => batch(n.mesh, [n]));

  g.depth = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, g.depth);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT24, SHADOW, SHADOW);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  g.frame = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, g.frame);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, g.depth, 0);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.enable(gl.DEPTH_TEST);
  gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
}

/** أجسام لها الشكل نفسه تُرسم بأمر واحد. */
function batch(mesh, list) {
  const m = data.meshes[mesh];
  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  const fill = (target, values) => {
    gl.bindBuffer(target, gl.createBuffer());
    gl.bufferData(target, values, gl.STATIC_DRAW);
  };
  fill(gl.ARRAY_BUFFER, new Float32Array(m.p));
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  fill(gl.ARRAY_BUFFER, new Float32Array(m.n));
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
  fill(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(m.i));
  const each = new Float32Array(list.length * STRIDE);
  const buffer = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  gl.bufferData(gl.ARRAY_BUFFER, each.byteLength, gl.DYNAMIC_DRAW);
  const parts = [[2, 4, 0], [3, 4, 4], [4, 4, 8], [5, 4, 12], [6, 4, 16], [7, 3, 20]];
  for (const [slot, size, from] of parts) {
    gl.enableVertexAttribArray(slot);
    gl.vertexAttribPointer(slot, size, gl.FLOAT, false, STRIDE * 4, from * 4);
    gl.vertexAttribDivisor(slot, 1);
  }
  gl.bindVertexArray(null);
  list.forEach((n, k) => {
    each.set(n.color, k * STRIDE + 16);
    each.set(n.m, k * STRIDE + 20);
  });
  return { vao, list, each, buffer, count: m.i.length, ground: list[0].ground };
}

function send(b) {
  b.list.forEach((n, k) => b.each.set(n.body, k * STRIDE));
  gl.bindBuffer(gl.ARRAY_BUFFER, b.buffer);
  gl.bufferSubData(gl.ARRAY_BUFFER, 0, b.each);
}

function paint(b) {
  gl.bindVertexArray(b.vao);
  gl.drawElementsInstanced(gl.TRIANGLES, b.count, gl.UNSIGNED_INT, 0, b.list.length);
}

// ───── الكاميرا: تدور حول هدفها ─────

const tan = Math.tan(((data.camera?.fov ?? 40) * RAD) / 2);
const start = (() => {
  const to = data.camera?.to ?? middle;
  let off = data.camera ? sub(data.camera.from, to) : null;
  if (!off) {
    // أقرب مكان ترى منه الكاميرا أركان المشهد كلها.
    const back = unit([0.75, 0.55, 1]);
    const m = look(back, [0, 0, 0]);
    let need = radius / 4;
    for (let c = 0; c < 8; c++) {
      const q = [0, 1, 2].map((i) => (c >> i & 1 ? hi[i] : lo[i]) - middle[i]);
      const [x, y, z] = [0, 1, 2].map((i) => m[i] * q[0] + m[4 + i] * q[1] + m[8 + i] * q[2]);
      need = Math.max(need, z + (Math.max(Math.abs(x), Math.abs(y)) * 1.08) / tan);
    }
    off = back.map((x) => x * need);
  }
  const far = Math.hypot(...off);
  return { to: [...to], far, yaw: Math.atan2(off[0], off[2]), pitch: Math.asin(off[1] / far) };
})();
let goal = { ...start, to: [...start.to] };
let now = { ...start, to: [...start.to] };
const limit = 89 * RAD;
const floor = Math.max(-Infinity, ...nodes.filter((n) => n.ground).map((n) => n.world[13]));

function steer(change) {
  change();
  goal.far = Math.min(start.far * 6, Math.max(start.far / 20, goal.far));
  goal.to[1] = Math.max(goal.to[1], Math.min(floor, start.to[1]));
  // لا تنزل الكاميرا تحت الأرض، إلا إن وضعها صاحب المشهد هناك.
  const lowest = Math.min(start.pitch, Math.asin(Math.max(-1, Math.min(1, (floor - goal.to[1]) / goal.far + 0.03))));
  goal.pitch = Math.min(limit, Math.max(-limit, lowest, goal.pitch));
  wake();
}
function slide(dx, dy) {
  const step = (2 * goal.far * tan) / canvas.clientHeight;
  const [s, c] = [Math.sin(goal.yaw), Math.cos(goal.yaw)];
  goal.to[0] -= c * dx * step;
  goal.to[2] += s * dx * step;
  goal.to[1] += dy * step;
}

const fingers = new Map();
canvas.style.touchAction = embedded ? "pan-y" : "none";
canvas.addEventListener("pointerdown", (e) => {
  fingers.set(e.pointerId, [e.clientX, e.clientY]);
  canvas.setPointerCapture(e.pointerId);
  canvas.classList.add("held");
});
canvas.addEventListener("pointermove", (e) => {
  const was = fingers.get(e.pointerId);
  if (!was) return;
  const spot = [e.clientX, e.clientY];
  const [dx, dy] = [spot[0] - was[0], spot[1] - was[1]];
  if (fingers.size === 1) {
    steer(() => {
      if (e.shiftKey || e.buttons === 2) return slide(dx, dy);
      goal.yaw -= dx * 0.008;
      goal.pitch += dy * 0.008;
    });
  } else if (fingers.size === 2) {
    const other = [...fingers].find(([id]) => id !== e.pointerId)[1];
    const gap = (a) => Math.hypot(a[0] - other[0], a[1] - other[1]) || 1;
    steer(() => {
      goal.far *= gap(was) / gap(spot);
      slide(dx / 2, dy / 2);
    });
  }
  fingers.set(e.pointerId, spot);
});
for (const end of ["pointerup", "pointercancel"])
  canvas.addEventListener(end, (e) => {
    fingers.delete(e.pointerId);
    if (!fingers.size) canvas.classList.remove("held");
  });
canvas.addEventListener("contextmenu", (e) => e.preventDefault());
canvas.addEventListener("wheel", (e) => {
  // داخل صفحة أخرى: العجلة للصفحة، حتى يضغط الزائر المشهد.
  if (embedded && document.activeElement !== canvas && !e.ctrlKey) return;
  e.preventDefault();
  steer(() => (goal.far *= Math.exp(Math.max(-60, Math.min(60, e.deltaY)) * 0.002)));
}, { passive: false });
const KEYS = {
  ArrowLeft: () => (goal.yaw -= 0.12),
  ArrowRight: () => (goal.yaw += 0.12),
  ArrowUp: () => (goal.pitch += 0.09),
  ArrowDown: () => (goal.pitch -= 0.09),
  "+": () => (goal.far *= 0.88),
  "=": () => (goal.far *= 0.88),
  "-": () => (goal.far /= 0.88),
  0: home,
};
canvas.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || !(e.key in KEYS)) return;
  e.preventDefault();
  steer(KEYS[e.key]);
});
function home() {
  const turns = Math.round((goal.yaw - start.yaw) / (2 * Math.PI)) * 2 * Math.PI;
  goal = { ...start, to: [...start.to], yaw: start.yaw + turns };
}
canvas.addEventListener("dblclick", () => steer(home));

// ───── اللافتات: نص فوق الرسم ─────

const labels = nodes.filter((n) => n.label).map((n) => {
  const el = document.createElement("div");
  el.textContent = n.label;
  el.dir = "auto";
  el.style.color = `rgb(${n.c.slice(0, 3).map((x) => Math.round(x * 255)).join(" ")})`;
  layer.append(el);
  return { n, el };
});

// ───── الإطار ─────

const lamps = nodes.filter((n) => n.lamp).slice(0, LAMPS);
const tops = data.sky.map(linear);
const sunDir = unit(data.sun.d);
const sunColor = linear(data.sun.c).map((x) => x * data.sun.i * Math.PI);
let time = 0;
let playing = moving && !calm;
let ticking = false;
let shown = true;
let last = 0;

function draw() {
  const w = canvas.clientWidth;
  const h = canvas.clientHeight;
  if (!w || !h || gl.isContextLost()) return;
  const ratio = Math.min(devicePixelRatio || 1, 2);
  const [pw, ph] = [Math.round(w * ratio), Math.round(h * ratio)];
  if (canvas.width !== pw || canvas.height !== ph) [canvas.width, canvas.height] = [pw, ph];

  place(time);
  for (const b of g.batches) send(b);
  for (const b of g.glass) send(b);

  const yaw = now.yaw + (data.spin > 0 ? (time / data.spin) * 2 * Math.PI : 0);
  const cos = Math.cos(now.pitch);
  const off = [Math.sin(yaw) * cos, Math.sin(now.pitch), Math.cos(yaw) * cos];
  const eye = now.to.map((x, i) => x + off[i] * now.far);
  const seen = look(eye, now.to);
  // في شاشة طولية تبقى الرؤية العرضية كما هي، فلا يُقص المشهد من جانبيه.
  const ty = tan * Math.max(1, h / w);
  const tx = (ty * w) / h;
  const near = now.far / 100;
  const far = (now.far + wide + radius) * 2;
  const lens = [1 / tx, 0, 0, 0, 0, 1 / ty, 0, 0, 0, 0, (far + near) / (near - far), -1, 0, 0, (2 * far * near) / (near - far), 0];
  const view = mul(lens, seen);

  const span = radius * 1.05;
  const sunAt = middle.map((x, i) => x + sunDir[i] * span * 2);
  const flat = [1 / span, 0, 0, 0, 0, 1 / span, 0, 0, 0, 0, -1 / (span * 1.5), 0, 0, 0, -4 / 3, 1];
  const sunView = mul(flat, look(sunAt, middle));
  gl.bindFramebuffer(gl.FRAMEBUFFER, g.frame);
  gl.viewport(0, 0, SHADOW, SHADOW);
  gl.clear(gl.DEPTH_BUFFER_BIT);
  gl.useProgram(g.shade.p);
  gl.uniformMatrix4fv(g.shade.at.view, false, sunView);
  for (const b of g.batches) if (!b.ground) paint(b);

  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.viewport(0, 0, pw, ph);
  gl.clear(gl.DEPTH_BUFFER_BIT);
  const { p, at } = g.body;
  gl.useProgram(p);
  gl.uniformMatrix4fv(at.view, false, view);
  gl.uniformMatrix4fv(at.sunView, false, sunView);
  gl.uniform3fv(at.eye, eye);
  gl.uniform3fv(at.sunDir, sunDir);
  gl.uniform3fv(at.sunColor, sunColor);
  gl.uniform3fv(at.skyTop, tops[0]);
  gl.uniform3fv(at.skyLow, tops[1]);
  gl.uniform1f(at.fog, data.fog);
  // الضباب يبدأ من أول المشهد، فلا يبتلعه كله إن ابتعدت الكاميرا.
  gl.uniform1f(at.clear, Math.max(0, Math.hypot(...sub(eye, middle)) - radius));
  gl.uniform1f(at.texel, (2 * span) / SHADOW);
  gl.uniform1i(at.lamps, lamps.length);
  if (lamps.length) {
    gl.uniform3fv(at.lampAt, lamps.flatMap((n) => [...n.world.slice(12, 15)]));
    gl.uniform3fv(at.lampColor, lamps.flatMap((n) => n.color.slice(0, 3).map((x) => x * n.lamp[0] * 10)));
    gl.uniform1fv(at.lampReach, lamps.map((n) => n.lamp[1]));
  }
  gl.activeTexture(gl.TEXTURE0);
  gl.bindTexture(gl.TEXTURE_2D, g.depth);
  gl.uniform1i(at.shade, 0);
  for (const b of g.batches) paint(b);

  gl.useProgram(g.sky.p);
  gl.uniform3fv(g.sky.at.skyTop, tops[0]);
  gl.uniform3fv(g.sky.at.skyLow, tops[1]);
  gl.uniform3f(g.sky.at.right, seen[0] * tx, seen[4] * tx, seen[8] * tx);
  gl.uniform3f(g.sky.at.up, seen[1] * ty, seen[5] * ty, seen[9] * ty);
  gl.uniform3f(g.sky.at.ahead, -seen[2], -seen[6], -seen[10]);
  gl.depthFunc(gl.LEQUAL);
  gl.bindVertexArray(g.empty);
  gl.drawArrays(gl.TRIANGLES, 0, 3);

  if (g.glass.length) {
    const away = (b) => Math.hypot(...sub([...b.list[0].world.slice(12, 15)], eye));
    g.glass.sort((a, b) => away(b) - away(a));
    gl.useProgram(p);
    gl.enable(gl.BLEND);
    gl.depthMask(false);
    for (const b of g.glass) paint(b);
    gl.depthMask(true);
    gl.disable(gl.BLEND);
  }

  for (const { n, el } of labels) {
    const [x, y, z] = n.world.slice(12, 15);
    const depth = view[3] * x + view[7] * y + view[11] * z + view[15];
    el.hidden = depth <= near;
    if (el.hidden) continue;
    const sx = ((view[0] * x + view[4] * y + view[8] * z + view[12]) / depth * 0.5 + 0.5) * w;
    const sy = (0.5 - (view[1] * x + view[5] * y + view[9] * z + view[13]) / depth * 0.5) * h;
    el.style.transform = `translate(${sx}px, ${sy}px) translate(-50%, -50%)`;
  }
}

function frame(stamp) {
  ticking = false;
  const dt = Math.min(0.1, (stamp - (last || stamp)) / 1000);
  last = stamp;
  if (playing) time += dt;
  const ease = calm ? 1 : 1 - Math.exp(-dt * 14);
  let rest = 0;
  for (const k of ["yaw", "pitch", "far"]) {
    const gap = goal[k] - now[k];
    now[k] += gap * ease;
    rest += Math.abs(k === "far" ? gap / start.far : gap);
  }
  goal.to.forEach((v, i) => {
    rest += Math.abs(v - now.to[i]) / start.far;
    now.to[i] += (v - now.to[i]) * ease;
  });
  draw();
  if (playing || rest > 0.0005) wake();
  else last = 0;
}
function wake() {
  if (ticking || !shown) return;
  ticking = true;
  requestAnimationFrame(frame);
}

function button(text, act) {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = text;
  b.addEventListener("click", act);
  bar.append(b);
  return b;
}
if (moving) {
  const word = () => (playing ? "أوقف الحركة" : "حرّك");
  const b = button(word(), () => {
    playing = !playing;
    b.textContent = word();
    wake();
  });
}
button("أعد الكاميرا", () => steer(home));
if (document.fullscreenEnabled) {
  const b = button("املأ الشاشة", () => (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()));
  document.addEventListener("fullscreenchange", () => (b.textContent = document.fullscreenElement ? "صغّر" : "املأ الشاشة"));
}

canvas.addEventListener("webglcontextlost", (e) => e.preventDefault());
canvas.addEventListener("webglcontextrestored", () => {
  build();
  wake();
});
build();
new ResizeObserver(draw).observe(canvas);
new IntersectionObserver(([e]) => {
  shown = e.isIntersecting;
  last = 0;
  wake();
}).observe(canvas);
wake();
})();
