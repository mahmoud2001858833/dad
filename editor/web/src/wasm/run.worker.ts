// برنامج واحد، ثم ينتهي هذا الـ Worker. زر «أوقف» ينهيه في أي لحظة، حتى داخل حلقة لا تنتهي.
import { load } from "./module";
import { type FromWorker, page } from "./page";

export interface Start {
  base: string;
  files: Record<string, string>;
  main: string;
  memory: SharedArrayBuffer | null;
}

const send = (m: FromWorker) => postMessage(m);

addEventListener("message", async (e: MessageEvent<Start>) => {
  const { base, files, main, memory } = e.data;
  try {
    const dad = await load(base);
    for (const [name, text] of Object.entries(files)) dad.put(name, new TextEncoder().encode(text));
    send({ kind: "exit", code: dad.run(main, page(send, memory)) });
  } catch (e) {
    send({ kind: "exit", code: null, why: String(e) });
  }
});
