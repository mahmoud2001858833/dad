// الـ Worker ينتظر سطراً فعلاً، ويُنهى وهو في حلقة لا تنتهي. بلا WASM.
import { Worker } from "node:worker_threads";
import { expect, test } from "vitest";
import { put, ROOM } from "../src/wasm/line";
import { follow } from "../src/wasm";
import { pairs } from "../src/wasm/page";

const line = new URL("../src/wasm/line.ts", import.meta.url).href.replace(/^http.*?\/src/, "../src");

/** Worker من Node بشكل Worker المتصفح. */
function worker(body: string) {
  const w = new Worker(
    `const { parentPort } = require("node:worker_threads");
     parentPort.once("message", async (start) => {
       const { take, nap } = await import(${JSON.stringify(line)});
       const send = (m) => parentPort.postMessage(m);
       ${body}
     });`,
    { eval: true },
  );
  const it = {
    onmessage: null as any,
    onerror: null as any,
    postMessage: (m: unknown) => w.postMessage(m),
    terminate: () => void w.terminate(),
  };
  w.on("message", (data) => it.onmessage({ data }));
  w.on("error", (e) => it.onerror(e));
  return it;
}

function drive(body: string, answers: (string | null)[], during?: (stop: () => void) => void) {
  return new Promise<{ out: string; error: string; code: number | null }>((done) => {
    let [out, error] = ["", ""];
    const it = follow(worker(body), { base: "", files: {}, main: "", memory: new SharedArrayBuffer(ROOM) }, {
      out: (t) => {
        out += t;
        during?.(() => it.stop());
      },
      error: (t) => (error += t),
      ask: () => it.answer(answers.shift() ?? null),
      exit: (code) => done({ out, error, code }),
    });
  });
}

const read = `const read = () => (send({ kind: "ask" }), take(start.memory));`;

test("السطر يصل والـ Worker متوقف", async () => {
  const got = await drive(
    `${read} send({ kind: "out", text: read() + "|" + read() + "|" + read() + "|" + read() }); send({ kind: "exit", code: 0 });`,
    ["سلمى 😀", "", "٢١", null],
  );
  expect(got).toEqual({ out: "سلمى 😀||٢١|undefined", error: "", code: 0 });
});

test("زر «أوقف» ينهي حلقة لا تنتهي", async () => {
  const got = await drive(`send({ kind: "out", text: "بدأ" }); setImmediate(() => { for (;;); });`, [], (stop) => stop());
  expect(got).toEqual({ out: "بدأ", error: "", code: null });
});

test("النوم يتوقف المدة المطلوبة", async () => {
  const got = await drive(
    `const t = performance.now(); nap(start.memory, 60); send({ kind: "out", text: String(performance.now() - t >= 55) }); send({ kind: "exit", code: 3 });`,
    [],
  );
  expect(got).toMatchObject({ out: "true", code: 3 });
});

test("تعطل ضاد نفسه يُقال", async () => {
  const got = await drive(`send({ kind: "exit", code: null, why: "unreachable" });`, []);
  expect(got.error).toContain("توقف ضاد فجأة");
});

test("سطر أطول من الذاكرة المشتركة لا يعطل شيئاً", () => {
  const memory = new SharedArrayBuffer(16);
  put(memory, "أ".repeat(100));
  expect(new Int32Array(memory, 0, 3)[1]).toBe(4);
});

test("ترويسات الرد أزواج", () => {
  expect(pairs("content-type: text/html; a:b\r\nx-y: 1\r\n")).toEqual(["content-type", "text/html; a:b", "x-y", "1"]);
});
