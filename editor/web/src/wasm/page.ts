// ما يطلبه ضاد من المتصفح أثناء التشغيل: الكائن Page في crates/dad_wasm/src/js.rs.
import { nap, take } from "./line";

export type FromWorker =
  | { kind: "out" | "error"; text: string }
  | { kind: "ask" }
  | { kind: "exit"; code: number | null; why?: string };

export interface Answer {
  status: number;
  why: string;
  headers: string[];
  body: Uint8Array;
}

const failed = (why: string): Answer => ({ status: 0, why, headers: [], body: new Uint8Array() });

export function pairs(raw: string): string[] {
  return raw.split(/\r?\n/).flatMap((line) => {
    const at = line.indexOf(":");
    return at > 0 ? [line.slice(0, at), line.slice(at + 1).trim()] : [];
  });
}

export function page(send: (m: FromWorker) => void, memory: SharedArrayBuffer | null) {
  return {
    out: (text: string) => send({ kind: "out", text }),
    error: (text: string) => send({ kind: "error", text }),
    read(): string | undefined {
      // بلا ذاكرة مشتركة لا نستطيع الانتظار، فالإدخال منتهٍ.
      if (!memory) return undefined;
      send({ kind: "ask" });
      return take(memory);
    },
    clock: () => performance.now(),
    wall: () => Date.now() / 1000,
    sleep(ms: number) {
      if (memory) return nap(memory, ms);
      const end = performance.now() + ms;
      while (performance.now() < end);
    },
    seed: () => new Float64Array(crypto.getRandomValues(new Uint32Array(2)).buffer)[0],
    /** طلب متزامن: مسموح داخل Worker، ولا يجمّد الصفحة. */
    fetch(method: string, url: string, headers: string[], body: Uint8Array<ArrayBuffer> | undefined, ms: number): Answer {
      const x = new XMLHttpRequest();
      try {
        x.open(method, url, false);
      } catch {
        return failed("url");
      }
      x.responseType = "arraybuffer";
      x.timeout = Math.min(ms, 2 ** 31 - 1);
      for (let i = 0; i + 1 < headers.length; i += 2) {
        // المتصفح يمنع بعض الترويسات، مثل User-Agent.
        try {
          x.setRequestHeader(headers[i], headers[i + 1]);
        } catch {
          return failed("url");
        }
      }
      try {
        x.send(body ?? null);
      } catch (e) {
        return failed((e as DOMException).name === "TimeoutError" ? "late" : String((e as Error).message));
      }
      return {
        status: x.status,
        why: "",
        headers: pairs(x.getAllResponseHeaders()),
        body: new Uint8Array(x.response as ArrayBuffer),
      };
    },
  };
}
