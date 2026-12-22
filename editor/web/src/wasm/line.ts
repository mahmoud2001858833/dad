// سطر يعبر من الصفحة إلى Worker متوقف تماماً ينتظره، عبر ذاكرة مشتركة و Atomics.
//
// [الحالة، الطول، للنوم فقط] ثم بايتات السطر.
const STATE = 0;
const SIZE = 1;
const NAP = 2;
const HEAD = 12;

const EMPTY = 0;
const LINE = 1;
const END = 2;

export const ROOM = 1 << 20;

/** في الصفحة. */
export function put(memory: SharedArrayBuffer, line: string | null) {
  const head = new Int32Array(memory, 0, 3);
  if (line !== null) {
    let bytes = new TextEncoder().encode(line);
    const room = memory.byteLength - HEAD;
    // حرف مقطوع في آخر سطر أطول من ميغابايت يصير �، ولا يتعطل شيء.
    if (bytes.length > room) bytes = bytes.slice(0, room);
    new Uint8Array(memory, HEAD).set(bytes);
    head[SIZE] = bytes.length;
  }
  Atomics.store(head, STATE, line === null ? END : LINE);
  Atomics.notify(head, STATE);
}

/** في الـ Worker: يتوقف حتى يصل سطر. undefined عند نهاية الإدخال. */
export function take(memory: SharedArrayBuffer): string | undefined {
  const head = new Int32Array(memory, 0, 3);
  Atomics.wait(head, STATE, EMPTY);
  if (Atomics.load(head, STATE) === END) return undefined;
  // TextDecoder لا يقبل ذاكرة مشتركة، فننسخ.
  const bytes = new Uint8Array(memory, HEAD, head[SIZE]).slice();
  Atomics.store(head, STATE, EMPTY);
  return new TextDecoder().decode(bytes);
}

export function nap(memory: SharedArrayBuffer, ms: number) {
  if (ms > 0) Atomics.wait(new Int32Array(memory, 0, 3), NAP, 0, ms);
}
