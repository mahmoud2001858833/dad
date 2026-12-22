// ناتج `wasm-bindgen --target web`. يُحمّل وقت التشغيل، لأنه لا يوجد حتى يُبنى (scripts/build-wasm.sh).
export interface Dad {
  default(): Promise<unknown>;
  put(name: string, bytes: Uint8Array): void;
  run(file: string, page: unknown): number;
  Server: new () => { message(text: string): string[]; settle(): string[] };
}

export async function load(base: string): Promise<Dad> {
  const url = new URL("wasm/dad_wasm.js", base).href;
  const dad = (await import(/* @vite-ignore */ url)) as Dad;
  await dad.default();
  return dad;
}
