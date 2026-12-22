// البرنامج داخل الرابط نفسه، بعد #، فلا يصل إلى أي خادم.
const MARK = "ض1.";
/** أطول برنامج نفتحه من رابط. ملف مضغوط صغير قد يصير هائلاً. */
const MOST = 1 << 20;

async function through(data: Uint8Array, stream: { readable: ReadableStream; writable: WritableStream }, most = Infinity) {
  const writer = stream.writable.getWriter();
  // الخطأ يظهر عند القراءة أيضاً، فلا نتركه بلا من يمسكه هنا.
  writer.write(data).then(() => writer.close()).catch(() => {});
  const reader = stream.readable.getReader();
  const parts: Uint8Array[] = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > most) {
      await reader.cancel();
      throw new Error("البرنامج في الرابط كبير جداً");
    }
    parts.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    all.set(p, at);
    at += p.length;
  }
  return all;
}

export async function encode(code: string): Promise<string> {
  const bytes = await through(new TextEncoder().encode(code), new CompressionStream("deflate-raw"));
  let text = "";
  for (const b of bytes) text += String.fromCharCode(b);
  return encodeURIComponent(MARK) + btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** البرنامج من آخر الرابط. null إن لم يكن فيه برنامج، وخطأ إن كان تالفاً. */
export async function decode(hash: string): Promise<string | null> {
  let text: string;
  try {
    text = decodeURIComponent(hash.replace(/^#/, ""));
  } catch {
    return null;
  }
  if (!text.startsWith(MARK)) return null;
  const raw = atob(text.slice(MARK.length).replace(/-/g, "+").replace(/_/g, "/"));
  const bytes = Uint8Array.from(raw, (c) => c.charCodeAt(0));
  const code = await through(bytes, new DecompressionStream("deflate-raw"), MOST);
  return new TextDecoder("utf-8", { fatal: true }).decode(code);
}
