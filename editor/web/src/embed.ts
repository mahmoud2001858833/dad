/**
 * محرر ضاد وتشغيله لصفحة أخرى، في ملف واحد ثابت الاسم: `import { mount } from "/ملعب/embed.js"`.
 *
 * الصفحة تعطي ثلاثة أماكن: للمحرر، وللناتج، ولنموذج «اقرأ»، وتبني أزرارها بنفسها.
 * يستعمله examples/معلم. وألوانه من المتغيرات `--dad-*`، فللصفحة أن تغيّرها.
 */
import style from "@dad/core/style.css?inline";
import { createEditor, format, goToLine, languageServer, LspClient, type Running, setText } from "@dad/core";
import { Output } from "./output";
import { wasm } from "./wasm";

const MAIN = "برنامج.dad";

export interface Places {
  editor: HTMLElement;
  output: HTMLElement;
  /** نموذج يظهر حين ينتظر البرنامج سطراً، وفيه حقل واحد. */
  ask: HTMLFormElement;
}

export interface Options {
  text: string;
  /** أين ملفات الملعب: مجلد فيه wasm/. */
  base: string;
  label?: string;
  changed?(text: string): void;
  /** تغيّرت حال التشغيل. */
  running?(yes: boolean): void;
}

export function mount(places: Places, options: Options) {
  const sheet = document.createElement("style");
  sheet.textContent = style;
  // في الأول، فما تكتبه الصفحة بعده يغلبه.
  document.head.prepend(sheet);

  const backend = wasm(new URL(options.base, location.href).href);
  const uri = `file:///${encodeURIComponent(MAIN)}`;
  const client = new LspClient(backend.language());
  const view = createEditor({
    parent: places.editor,
    text: options.text,
    label: options.label,
    extensions: languageServer({ client, uri }),
    changed: options.changed,
  });
  void document.fonts.ready.then(() => view.requestMeasure());

  const output = new Output(places.output, (line, column) => goToLine(view, line, column));
  const field = places.ask.querySelector("input")!;
  let current: Running | undefined;

  function idle() {
    current = undefined;
    places.ask.hidden = true;
    options.running?.(false);
  }

  places.ask.addEventListener("submit", (e) => {
    e.preventDefault();
    const line = field.value;
    field.value = "";
    places.ask.hidden = true;
    output.add(line + "\n", "typed");
    current?.answer(line);
  });

  return {
    /** هل تعمل «اقرأ» هنا؟ تحتاج صفحة معزولة على https أو على هذا الجهاز. */
    canRead: globalThis.crossOriginIsolated === true,
    output,
    code: () => view.state.doc.toString(),
    setCode: (text: string) => setText(view, text),
    goTo: (line: number, column = 1) => goToLine(view, line, column),
    tidy: () => format(view, { client, uri }).catch(() => false),
    focus: () => view.focus(),
    stop: () => current?.stop(),
    run() {
      current?.stop();
      output.clear();
      let silent = true;
      let stopped = false;
      options.running?.(true);
      const it = backend.run({ [MAIN]: view.state.doc.toString() }, MAIN, {
        out: (t) => {
          silent = false;
          output.add(t);
        },
        error: (t) => {
          silent = false;
          output.error(t);
        },
        ask: () => {
          places.ask.hidden = false;
          field.focus();
        },
        exit: (c) => {
          if (stopped) output.add("\nأوقفت البرنامج", "note");
          else if (c === 0 && silent) output.add("انتهى البرنامج، ولم يطبع شيئاً", "note");
          idle();
        },
      });
      current = {
        answer: it.answer,
        stop: () => {
          stopped = true;
          it.stop();
        },
      };
    },
  };
}

export type Tutor = ReturnType<typeof mount>;
