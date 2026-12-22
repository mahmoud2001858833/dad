// أثناء التطوير فقط: برنامج dad على جهازك بدل WASM، عبر خادم Vite (dev/bridge.ts).
import type { Backend, Events, Running, Transport } from "@dad/core";

export function bridge(hot: NonNullable<ImportMeta["hot"]>): Backend {
  let next = 0;
  const id = () => `${Math.random()}-${++next}`;
  return {
    language(): Transport {
      const me = id();
      hot.send("dad:open", { id: me });
      return {
        send: (text) => hot.send("dad:lsp", { id: me, text }),
        listen: (f) => hot.on("dad:lsp", (m: { id: string; text: string }) => m.id === me && f(m.text)),
        close: () => hot.send("dad:close", { id: me }),
      };
    },
    run(files, main, on: Events): Running {
      const me = id();
      let over = false;
      const finish = (code: number | null) => {
        if (over) return;
        over = true;
        hot.off("dad:run", hear);
        on.exit(code);
      };
      const hear = (m: { id: string; kind: "out" | "error" | "exit"; text: string; code: number | null }) => {
        if (m.id !== me || over) return;
        if (m.kind === "exit") finish(m.code);
        else on[m.kind](m.text);
      };
      hot.on("dad:run", hear);
      hot.send("dad:run", { id: me, files, main });
      // برنامج الجهاز لا يخبرنا متى ينتظر، فالحقل مفتوح طوال تشغيله.
      queueMicrotask(() => !over && on.ask());
      return {
        answer(line) {
          hot.send("dad:answer", { id: me, line });
          if (line !== null) queueMicrotask(() => !over && on.ask());
        },
        stop() {
          hot.send("dad:close", { id: me });
          finish(null);
        },
      };
    },
  };
}
