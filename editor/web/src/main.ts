import "@dad/core/style.css";
import "./app.css";
import {
  type Backend,
  createEditor,
  format,
  goToLine,
  languageServer,
  LspClient,
  type Movement,
  type Running,
  setMovement,
  setText,
} from "@dad/core";
import { bridge } from "./bridge";
import { type Example, examples } from "./examples";
import { type Lesson, lessons, solved } from "./lessons";
import { Output } from "./output";
import { DEFAULT_HOST, looksLikeDad, ModelOffline, repair, write } from "./ai";
import { decode, encode } from "./share";
import { wasm } from "./wasm";

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const MAIN = "برنامج.dad";
const uri = `file:///${encodeURIComponent(MAIN)}`;
const WELCOME = '# اكتب برنامجك هنا، ثم اضغط «شغّل»\nمتغير الاسم = اقرأ("ما اسمك؟ ")\nاطبع("أهلاً يا {الاسم}!")\n';

/** المتصفح قد يمنع الحفظ، مثل الوضع الخاص. الملعب يعمل بدونه. */
const saved = {
  get: (key: string) => {
    try {
      return localStorage.getItem(`dad.${key}`);
    } catch {
      return null;
    }
  },
  set: (key: string, value: string) => {
    try {
      localStorage.setItem(`dad.${key}`, value);
    } catch {
      // لا شيء نفعله
    }
  },
};

let quiet = 0;
function say(text: string) {
  $("notice").textContent = text;
  clearTimeout(quiet);
  quiet = window.setTimeout(() => ($("notice").textContent = ""), 6000);
}

/** الصفحة تحتاج عزلاً لتعمل «اقرأ». إن لم يعطه الخادم، فالـ Service Worker يعطيه بعد تحديث واحد. */
async function isolate() {
  if (window.crossOriginIsolated || !("serviceWorker" in navigator) || !window.isSecureContext) return;
  try {
    await navigator.serviceWorker.register("./isolate.js");
    await navigator.serviceWorker.ready;
  } catch {
    return;
  }
  // مرة واحدة: متصفح لا يدعم العزل لا يدور في تحديث لا ينتهي.
  if (sessionStorage.getItem("dad.isolated")) return;
  sessionStorage.setItem("dad.isolated", "1");
  location.reload();
}

async function start() {
  const backend: Backend = __DAD_WASM__ ? wasm(document.baseURI) : bridge(import.meta.hot!);
  if (__DAD_WASM__) await isolate();

  let first = saved.get("code") ?? WELCOME;
  const shared = async () => {
    try {
      return await decode(location.hash);
    } catch {
      say("الرابط ناقص أو تالف. اطلب نسخه مرة أخرى كاملاً");
      return null;
    }
  };
  const fromLink = await shared();
  first = fromLink ?? first;

  const client = new LspClient(backend.language());
  const view = createEditor({
    parent: $("editor"),
    text: first,
    movement: (saved.get("movement") as Movement | null) ?? "visual",
    extensions: languageServer({ client, uri }),
    changed: (text) => {
      if (!lesson) saved.set("code", text);
    },
  });
  const code = () => view.state.doc.toString();

  // ───── التشغيل ─────
  const output = new Output($("output"), (line, column) => goToLine(view, line, column));
  let running: Running | undefined;
  /** آخر ما قاله ضاد عن خطأ: هو أنفع ما يُعطى للنموذج ليصلح. */
  let lastError = "";
  const ask = $<HTMLFormElement>("ask");
  const answer = $<HTMLInputElement>("answer");

  function idle() {
    running = undefined;
    ask.hidden = true;
    $("run").textContent = "شغّل";
    $("run").classList.remove("stop");
  }

  function busy() {
    $("run").textContent = "أوقف";
    $("run").classList.add("stop");
  }

  function run() {
    output.clear();
    lastError = "";
    const began = performance.now();
    let silent = true;
    busy();
    let stopped = false;
    const it = backend.run({ [MAIN]: code() }, MAIN, {
      out: (t) => {
        silent = false;
        output.add(t);
      },
      error: (t) => {
        silent = false;
        lastError += t;
        output.error(t);
      },
      ask: () => {
        ask.hidden = false;
        answer.focus();
      },
      exit: (c) => {
        const seconds = ((performance.now() - began) / 1000).toLocaleString("ar-EG", { maximumFractionDigits: 1 });
        if (stopped) output.add("\nأوقفت البرنامج", "note");
        else if (c === 0) output.add(silent ? "انتهى البرنامج، ولم يطبع شيئاً" : `\nانتهى بعد ${seconds} ثانية`, "note");
        idle();
      },
    });
    running = {
      answer: it.answer,
      stop: () => {
        stopped = true;
        it.stop();
      },
    };
  }

  const toggle = () => (running ? running.stop() : run());
  $("run").addEventListener("click", toggle);
  $("clear").addEventListener("click", () => output.clear());
  ask.addEventListener("submit", (e) => {
    e.preventDefault();
    const line = answer.value;
    answer.value = "";
    ask.hidden = true;
    output.add(line + "\n", "typed");
    running?.answer(line);
  });
  $("end-input").addEventListener("click", () => {
    ask.hidden = true;
    running?.answer(null);
  });
  window.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      toggle();
    }
  }, true);

  // ───── التنسيق والمشاركة ─────
  $("tidy").addEventListener("click", async () => {
    const before = code();
    const done = await format(view, { client, uri }).catch(() => false);
    if (!done && before === code()) say("البرنامج منسّق، أو فيه خطأ كتابة يمنع التنسيق");
  });

  $("share").addEventListener("click", async () => {
    const link = `${location.href.split("#")[0]}#${await encode(code())}`;
    history.replaceState(null, "", link);
    try {
      await navigator.clipboard.writeText(link);
      say("نُسخ الرابط. من يفتحه يرى هذا البرنامج");
    } catch {
      say("الرابط في شريط العنوان، انسخه من هناك");
    }
  });
  window.addEventListener("hashchange", async () => {
    const text = await shared();
    if (text !== null) open(text);
  });

  // ───── الأمثلة والدروس ─────
  const pick = (dialog: string) => {
    $<HTMLDialogElement>(dialog).showModal();
  };
  for (const name of ["examples", "lessons", "settings", "ai"]) $(`open-${name}`).addEventListener("click", () => pick(name));
  for (const b of document.querySelectorAll<HTMLElement>("[data-close]")) {
    b.addEventListener("click", () => b.closest("dialog")!.close());
  }


  // ───── اسأل ضاد ─────
  const host = () => $<HTMLInputElement>("ai-host").value.trim() || DEFAULT_HOST;
  $<HTMLInputElement>("ai-host").value = saved.get("ai-host") ?? DEFAULT_HOST;
  $<HTMLInputElement>("ai-host").addEventListener("change", (e) => saved.set("ai-host", (e.target as HTMLInputElement).value.trim()));

  const state = (text: string) => ($("ai-state").textContent = text);
  let asking = false;

  /** طلب واحد في كل مرة، ونفتح ما يكتبه بلا تشغيل: المراجعة على القارئ. */
  async function fetchCode(what: () => Promise<string>, empty: string) {
    if (asking) return;
    asking = true;
    state("يكتب…");
    try {
      const text = await what();
      if (!text.trim()) {
        state(empty);
        return;
      }
      // برنامج القارئ أثمن من جواب النموذج: لا نمسحه بلغة أخرى.
      if (!looksLikeDad(text)) {
        state("ما كتبه ليس ضاد، فتركنا برنامجك كما هو. اطلب برنامجاً، لا صفحة ولا موقعاً.");
        return;
      }
      open(text);
      $<HTMLDialogElement>("ai").close();
      say("هذا ما كتبه النموذج. راجعه، ثم شغّله. وللرجوع إلى برنامجك: تراجع");
      state("");
    } catch (e) {
      state(
        e instanceof ModelOffline
          ? `لا نموذج يردّ على ${e.host}. افتح «لا يستجيب؟» تحت.`
          : `تعذّر: ${e instanceof Error ? e.message : e}`,
      );
      $<HTMLDetailsElement>("ai-setup").open = true;
    } finally {
      asking = false;
    }
  }

  $<HTMLFormElement>("ai-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const request = $<HTMLTextAreaElement>("ai-request").value.trim();
    if (!request) {
      state("اكتب ما تريده أولاً");
      return;
    }
    void fetchCode(() => write(host(), request), "لم يكتب شيئاً. أعد صياغة الطلب");
  });

  $("ai-repair").addEventListener("click", () => {
    if (!lastError.trim()) {
      state("شغّل برنامجك أولاً، فنعطي النموذج رسالة الخطأ نفسها");
      return;
    }
    void fetchCode(() => repair(host(), code(), lastError), "لم يقترح إصلاحاً");
  });

  /** التراجع (Ctrl+Z) يعيد ما كان، فلا نسأل قبل الفتح. */
  function open(text: string) {
    running?.stop();
    closeLesson();
    setText(view, text);
    output.clear();
    view.focus();
  }

  const item = (label: string, act: () => void) => {
    const li = document.createElement("li");
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    b.addEventListener("click", act);
    li.append(b);
    return li;
  };
  const example = (e: Example) =>
    item(e.name, async () => {
      open(await e.load());
      $<HTMLDialogElement>("examples").close();
      history.replaceState(null, "", location.pathname + location.search);
      say(`فُتح المثال «${e.name}». للرجوع إلى برنامجك: تراجع`);
    });
  $("examples-programs").append(...examples.filter((e) => !e.library).map(example));
  $("examples-library").append(...examples.filter((e) => e.library).map(example));

  let lesson: Lesson | undefined;
  $("lessons-list").append(
    ...lessons.map((l) =>
      item(l.title, () => {
        $<HTMLDialogElement>("lessons").close();
        teach(l);
      }),
    ),
  );

  function teach(l: Lesson) {
    if (!lesson) saved.set("code", code());
    running?.stop();
    lesson = l;
    $("lesson").hidden = false;
    $("lesson-title").textContent = l.title;
    $("lesson-text").replaceChildren(
      ...l.text.map((t) => {
        const p = document.createElement("p");
        t.split("`").forEach((piece, i) => {
          if (i % 2 === 0) return p.append(piece);
          const c = document.createElement("code");
          c.textContent = piece;
          p.append(c);
        });
        return p;
      }),
    );
    $("lesson-result").textContent = "";
    $("lesson-next").hidden = true;
    setText(view, l.start);
    output.clear();
    view.focus();
  }

  function closeLesson() {
    if (!lesson) return;
    lesson = undefined;
    $("lesson").hidden = true;
  }

  $("lesson-close").addEventListener("click", () => {
    closeLesson();
    setText(view, saved.get("code") ?? WELCOME);
    output.clear();
  });
  $("lesson-answer").addEventListener("click", () => lesson && setText(view, lesson.answer));
  $("lesson-next").addEventListener("click", () => {
    const next = lessons[lessons.indexOf(lesson!) + 1];
    if (next) teach(next);
  });
  $("lesson-check").addEventListener("click", () => {
    const l = lesson;
    if (!l) return;
    running?.stop();
    output.clear();
    let text = "";
    let failed = false;
    const answers = [...(l.input ?? [])];
    const result = $("lesson-result");
    result.textContent = "نتحقق…";
    let stopped = false;
    const done = () => {
      clearTimeout(late);
      idle();
      if (lesson !== l) return;
      if (stopped) return void (result.textContent = "");
      if (!failed && solved(l, text)) {
        const last = lessons.indexOf(l) === lessons.length - 1;
        result.textContent = last ? "صحيح! أنهيت الدروس كلها" : "صحيح!";
        $("lesson-next").hidden = last;
      } else {
        result.textContent = failed ? "في البرنامج خطأ. اقرأ الرسالة في الناتج" : "ليس بعد. قارن الناتج بالمطلوب";
      }
    };
    const it = backend.run({ [MAIN]: code() }, MAIN, {
      out: (t) => {
        text += t;
        output.add(t);
      },
      error: (t) => {
        failed = true;
        output.error(t);
      },
      ask: () => it.answer(answers.shift() ?? null),
      exit: done,
    });
    busy();
    running = {
      answer: it.answer,
      stop: () => {
        stopped = true;
        it.stop();
      },
    };
    const late = window.setTimeout(() => {
      failed = true;
      output.add("\nطال البرنامج أكثر من ١٠ ثوانٍ، فأوقفناه", "note");
      it.stop();
    }, 10_000);
  });

  // ───── الإعدادات ─────
  const setting = (id: string, initial: string, apply: (value: string) => void) => {
    const box = $<HTMLSelectElement>(id);
    box.value = saved.get(id) ?? initial;
    if (!box.value) box.value = initial;
    apply(box.value);
    box.addEventListener("change", () => {
      saved.set(id, box.value);
      apply(box.value);
    });
  };
  setting("theme", "auto", (v) => {
    if (v === "auto") delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = v;
  });
  setting("size", "16", (v) => {
    document.documentElement.style.setProperty("--dad-font-size", `${v}px`);
    view.requestMeasure();
  });
  setting("movement", "visual", (v) => setMovement(view, v as Movement));
  $("engine").textContent = __DAD_WASM__
    ? window.crossOriginIsolated
      ? "ضاد يعمل كله داخل متصفحك. لا يُرسل برنامجك إلى أي خادم."
      : "متصفحك لا يسمح بالذاكرة المشتركة، فلا تعمل «اقرأ» هنا."
    : "نسخة التطوير: البرامج تعمل ببرنامج dad على هذا الجهاز.";

  if (fromLink !== null) say("هذا برنامج من رابط. راجعه، ثم شغّله");
  // المحرر يقيس الحروف، فنعيد القياس بعد وصول الخط.
  void document.fonts.ready.then(() => view.requestMeasure());
  view.focus();
}

void start();
