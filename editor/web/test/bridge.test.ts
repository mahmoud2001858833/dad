// جسر التطوير من طرفيه: إضافة Vite وعميل الصفحة، مع برنامج dad الحقيقي وبلا متصفح.
import { EventEmitter } from "node:events";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, test } from "vitest";
import { dadBridge } from "../dev/bridge";
import { bridge } from "../src/bridge";

const dad = process.env.DAD_BIN ?? resolve(import.meta.dirname, "../../../target/debug/dad");

function connect() {
  const [up, down] = [new EventEmitter(), new EventEmitter()];
  const client = { send: (e: string, m: unknown) => down.emit(e, m), socket: new EventEmitter() };
  const ws = { on: (e: string, f: (m: any, c: unknown) => void) => up.on(e, (m) => f(m, client)) };
  const server = { ws, httpServer: null, config: { logger: { error: () => {} } } };
  (dadBridge(dad).configureServer as (s: unknown) => void)(server);
  const hot = { send: (e: string, m: unknown) => up.emit(e, m), on: down.on.bind(down), off: down.off.bind(down) };
  return bridge(hot as any);
}

function run(code: string, answers: (string | null)[], stop = false) {
  return new Promise<{ out: string; error: string; code: number | null }>((done) => {
    let [out, error] = ["", ""];
    const it = connect().run({ "أ.dad": code }, "أ.dad", {
      out: (t) => (out += t),
      error: (t) => (error += t),
      // تُستعمل it هنا مباشرة: لا حدث يصل قبل أن ترجع run.
      ask: () => (stop ? it.stop() : it.answer(answers.shift() ?? null)),
      exit: (code) => done({ out, error, code }),
    });
  });
}

describe.skipIf(!existsSync(dad))("جسر التطوير", () => {
  test("الجواب يصل ولو سبق بداية البرنامج", async () => {
    const got = await run('اطبع(عدد(اقرأ("؟ ")) * ٢)\n', ["٢١"]);
    expect(got).toEqual({ out: "؟ ٤٢\n", error: "", code: 0 });
  });
  test("الخطأ ورمز الخروج يصلان", async () => {
    const got = await run("اطبع(س)\n", [null]);
    expect(got.error).toContain("ض٠٣٠١");
    expect(got.code).toBe(1);
  });
  test("الإيقاف قبل أن يبدأ البرنامج", async () => {
    expect(await run("طالما صح\n    تجاوز\nانتهى\n", [], true)).toEqual({ out: "", error: "", code: null });
  });
});
