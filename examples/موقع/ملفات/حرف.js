// يعرض مجسم الضاد الذي حسبته ضاد (مجسم.dad). هنا الضوء والمادة والحركة فقط.
// اسحبه ليدور، واضغط نقطته ليعمل البرنامج.
import * as THREE from "three";
import { RoomEnvironment } from "./three/RoomEnvironment.js";

const stage = document.getElementById("المسرح");
const calm = matchMedia("(prefers-reduced-motion: reduce)");

function solid(data, material) {
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(data["المواضع"], 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(data["الأعمدة"], 3));
  g.setIndex(data["المثلثات"]);
  return new THREE.Mesh(g, material);
}

/** بقعة ظل ناعمة تحت الحرف: صورة صغيرة أرخص من ظل محسوب كل إطار. */
function shade() {
  const c = document.createElement("canvas");
  c.width = c.height = 128;
  const x = c.getContext("2d");
  const g = x.createRadialGradient(64, 64, 4, 64, 64, 64);
  g.addColorStop(0, "rgba(16,33,74,.42)");
  g.addColorStop(0.55, "rgba(16,33,74,.13)");
  g.addColorStop(1, "rgba(16,33,74,0)");
  x.fillStyle = g;
  x.fillRect(0, 0, 128, 128);
  return new THREE.CanvasTexture(c);
}

async function show() {
  const data = await (await fetch("/ضاد.json")).json();
  const canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.toneMapping = THREE.NeutralToneMapping;
  renderer.toneMappingExposure = 1.05;

  const scene = new THREE.Scene();
  const pmrem = new THREE.PMREMGenerator(renderer);
  scene.environment = pmrem.fromScene(new RoomEnvironment(), 0.03).texture;
  scene.environmentIntensity = 0.75;
  const key = new THREE.DirectionalLight(0xffffff, 2.6);
  key.position.set(-3, 5, 6);
  const rim = new THREE.DirectionalLight(0x7fd6dc, 2.2);
  rim.position.set(6, 1, -4);
  scene.add(key, rim);

  // خزف مزجج: لون تحت طبقة لامعة شفافة.
  const glaze = { roughness: 0.32, metalness: 0, clearcoat: 1, clearcoatRoughness: 0.06 };
  const letter = solid(data["الحرف"], new THREE.MeshPhysicalMaterial({ color: 0x143c9e, ...glaze }));
  const dot = solid(data["النقطة"], new THREE.MeshPhysicalMaterial({ color: 0xdd3519, ...glaze }));
  // النقطة تدور وتكبر حول نفسها لا حول أصل الرسم.
  dot.geometry.computeBoundingBox();
  const mid = dot.geometry.boundingBox.getCenter(new THREE.Vector3());
  dot.geometry.translate(-mid.x, -mid.y, -mid.z);
  dot.position.copy(mid);

  const body = new THREE.Group();
  body.add(letter, dot);
  const box = new THREE.Box3().setFromObject(body);
  const size = box.getSize(new THREE.Vector3());
  const center = box.getCenter(new THREE.Vector3());
  for (const m of [letter, dot]) m.position.sub(center);
  const home = dot.position.clone();
  const turn = new THREE.Group();
  turn.add(body);
  turn.scale.setScalar(4 / size.x);
  scene.add(turn);

  const floor = new THREE.Mesh(
    new THREE.PlaneGeometry(4.6, 1.4),
    new THREE.MeshBasicMaterial({ map: shade(), transparent: true, depthWrite: false }),
  );
  floor.rotation.x = -Math.PI / 2.25;
  floor.position.y = (-size.y / 2) * turn.scale.x - 0.42;
  scene.add(floor);

  const camera = new THREE.PerspectiveCamera(28, 1, 0.1, 60);
  function fit() {
    const { clientWidth: w, clientHeight: h } = stage;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    // الحرف كاملاً مع دورانه، في شاشة عريضة وفي هاتف.
    const half = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2));
    camera.position.set(0, 0.25, Math.max(2.35 / half, 2.35 / (half * camera.aspect)));
    camera.lookAt(0, -0.1, 0);
    camera.updateProjectionMatrix();
    draw();
  }

  // ───── الحركة: دوران هادئ حول وضعه، وسحب، وقفزة للنقطة ─────
  const REST = { x: 0.1, y: -0.42 };
  let yaw = calm.matches ? REST.y : REST.y - 1.5;
  let pitch = REST.x;
  let toYaw = REST.y;
  let toPitch = REST.x;
  let held = null;
  let jump = 0;
  let speed = 0;
  let press = 0;
  let running = false;
  let seen = true;
  let last = 0;

  function draw() {
    turn.rotation.set(pitch, yaw, 0);
    dot.position.set(home.x, home.y + jump, home.z - press * 46);
    dot.rotation.y = jump / 90;
    renderer.render(scene, camera);
  }

  function frame(now) {
    if (!seen) return void (last = 0);
    requestAnimationFrame(frame);
    const dt = Math.min(0.04, (now - (last || now)) / 1000);
    last = now;
    const sway = held ? 0 : Math.sin(now / 2600) * 0.16;
    yaw += (toYaw + sway - yaw) * Math.min(1, dt * (held ? 16 : 3.2));
    pitch += (toPitch - pitch) * Math.min(1, dt * 6);
    if (!held) {
      toYaw += (REST.y - toYaw) * Math.min(1, dt * 0.9);
      toPitch += (REST.x - toPitch) * Math.min(1, dt * 0.9);
    }
    press += ((over ? 0.35 : 0) - press) * Math.min(1, dt * 14);
    // كرة تقفز وترتد، وما دام البرنامج يعمل تعيد القفز.
    speed -= 2600 * dt;
    jump += speed * dt;
    if (jump <= 0) {
      jump = 0;
      speed = speed < -160 ? -speed * 0.45 : running ? 620 : 0;
    }
    draw();
  }

  const ray = new THREE.Raycaster();
  const at = new THREE.Vector2();
  function onDot(e) {
    const r = canvas.getBoundingClientRect();
    at.set(((e.clientX - r.left) / r.width) * 2 - 1, -((e.clientY - r.top) / r.height) * 2 + 1);
    ray.setFromCamera(at, camera);
    return ray.intersectObject(dot).length > 0;
  }
  let over = false;
  canvas.addEventListener("pointerdown", (e) => {
    held = { x: e.clientX, y: e.clientY, yaw: toYaw, pitch: toPitch, moved: false, dot: onDot(e) };
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener("pointermove", (e) => {
    if (!held) {
      over = onDot(e);
      canvas.classList.toggle("على-النقطة", over);
      return;
    }
    const dx = e.clientX - held.x;
    const dy = e.clientY - held.y;
    if (Math.hypot(dx, dy) > 6) held.moved = true;
    if (!held.moved) return;
    toYaw = held.yaw + dx / 130;
    toPitch = THREE.MathUtils.clamp(held.pitch + dy / 220, -0.6, 0.7);
    if (calm.matches) {
      yaw = toYaw;
      pitch = toPitch;
      draw();
    }
  });
  const release = () => {
    if (held?.dot && !held.moved) document.querySelector("[data-أول] [data-شغل]")?.click();
    held = null;
  };
  canvas.addEventListener("pointerup", release);
  canvas.addEventListener("pointercancel", () => (held = null));
  canvas.addEventListener("pointerleave", () => (over = false));
  document.addEventListener("ضاد:تشغيل", (e) => {
    running = e.detail.yes;
    if (running && !calm.matches) speed = 1050;
  });

  await renderer.compileAsync(scene, camera);
  stage.append(canvas);
  new ResizeObserver(fit).observe(stage);
  fit();
  stage.classList.add("مجسم");
  canvas.classList.add("جاهز");
  if (!calm.matches) {
    const start = () => requestAnimationFrame(frame);
    new IntersectionObserver(([e]) => {
      const was = seen;
      seen = e.isIntersecting;
      if (seen && !was) start();
    }).observe(stage);
    start();
  }
}

// بلا WebGL يبقى الحرف المسطح المرسوم في الصفحة.
show().catch((e) => console.warn("تعذر عرض المجسم:", e));
