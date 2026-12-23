// عميل LSP صغير: لا يعرف من يكلّم، نسخة WASM في Worker أم `dad lsp` على الجهاز.

/** طريق الرسائل. كل رسالة نص JSON-RPC كامل بلا ترويسة. */
export interface Transport {
  send(message: string): void;
  listen(receive: (message: string) => void): void;
  close(): void;
}

export interface Position {
  line: number;
  character: number;
}
export interface Range {
  start: Position;
  end: Position;
}
export interface TextEdit {
  range: Range;
  newText: string;
}
export interface Problem {
  range: Range;
  severity?: 1 | 2 | 3 | 4;
  code?: string | number;
  message: string;
}

type Waiting = { done: (v: unknown) => void; fail: (e: Error) => void };

/** أُغلق الخادم قبل أن يجيب. */
export class Closed extends Error {}

/** لسؤال لا ينتظر أحد جوابه: إغلاق الصفحة ليس خطأ، وغيره يبقى ظاهراً. */
export function unlessClosed(e: unknown) {
  if (!(e instanceof Closed)) throw e;
}

export class LspClient {
  private next = 1;
  private waiting = new Map<number, Waiting>();
  private heard = new Map<string, (params: any) => void>();
  readonly ready: Promise<void>;

  constructor(private transport: Transport) {
    transport.listen((text) => this.receive(text));
    const capabilities = {
      general: { positionEncodings: ["utf-16"] },
      textDocument: {
        completion: { completionItem: { snippetSupport: true, documentationFormat: ["markdown"] } },
        codeAction: { codeActionLiteralSupport: { codeActionKind: { valueSet: ["quickfix"] } } },
        hover: { contentFormat: ["markdown"] },
      },
    };
    this.ready = this.ask("initialize", { processId: null, rootUri: null, capabilities }).then(() => {
      this.tell("initialized", {});
    });
  }

  on(method: string, f: (params: any) => void) {
    this.heard.set(method, f);
  }

  /** سؤال ينتظر جواباً. يفشل إن رفضه الخادم أو أُغلق. */
  ask<T = any>(method: string, params: unknown): Promise<T> {
    const id = this.next++;
    return new Promise<T>((done, fail) => {
      this.waiting.set(id, { done: done as Waiting["done"], fail });
      this.transport.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
    });
  }

  tell(method: string, params: unknown) {
    this.transport.send(JSON.stringify({ jsonrpc: "2.0", method, params }));
  }

  close() {
    this.transport.close();
    for (const w of this.waiting.values()) w.fail(new Closed("أُغلق خادم اللغة"));
    this.waiting.clear();
  }

  private receive(text: string) {
    const m = JSON.parse(text);
    if (m.method === undefined) {
      const w = this.waiting.get(m.id);
      this.waiting.delete(m.id);
      if (m.error) w?.fail(new Error(m.error.message));
      else w?.done(m.result);
      return;
    }
    this.heard.get(m.method)?.(m.params);
    // الخادم يسأل المحرر، مثل طلب مراقبة الملفات. نجيب كي لا ينتظر.
    if (m.id !== undefined) this.transport.send(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: null }));
  }
}
