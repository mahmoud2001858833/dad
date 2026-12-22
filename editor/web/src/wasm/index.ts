// ضاد داخل المتصفح.
import type { Backend, Events, Running, Transport } from "@dad/core";
import { put, ROOM } from "./line";
import type { FromWorker } from "./page";
import type { Start } from "./run.worker";

export function wasm(base: string): Backend {
  return {
    language(): Transport {
      const worker = new Worker(new URL("./language.worker.ts", import.meta.url), { type: "module" });
      worker.postMessage({ base });
      return {
        send: (m) => worker.postMessage(m),
        listen: (f) => worker.addEventListener("message", (e) => f(e.data)),
        close: () => worker.terminate(),
      };
    },
    run(files, main, on): Running {
      const worker = new Worker(new URL("./run.worker.ts", import.meta.url), { type: "module" });
      const memory = globalThis.crossOriginIsolated ? new SharedArrayBuffer(ROOM) : null;
      return follow(worker, { base, files, main, memory }, on);
    },
  };
}

/** يتبع Worker حتى ينتهي برنامجه. منفصلة لتُختبر بـ Worker مزيف. */
export function follow(
  worker: Pick<Worker, "postMessage" | "terminate"> & { onmessage: unknown; onerror: unknown },
  start: Start,
  on: Events,
): Running {
  let over = false;
  const finish = (code: number | null) => {
    if (over) return;
    over = true;
    worker.terminate();
    on.exit(code);
  };
  worker.onmessage = ({ data: m }: MessageEvent<FromWorker>) => {
    if (over) return;
    if (m.kind === "ask") return on.ask();
    if (m.kind !== "exit") return on[m.kind](m.text);
    // تعطل ضاد نفسه، لا البرنامج: ذاكرة المتصفح انتهت غالباً.
    if (m.code === null) on.error(`توقف ضاد فجأة، وربما انتهت ذاكرة المتصفح\n${m.why ?? ""}`);
    finish(m.code);
  };
  worker.onerror = () => {
    if (over) return;
    on.error("تعذر تشغيل ضاد في هذا المتصفح. جرّب تحديث الصفحة، أو متصفحاً أحدث");
    finish(null);
  };
  worker.postMessage(start);
  return {
    answer: (line) => start.memory && put(start.memory, line),
    stop: () => finish(null),
  };
}
