// من يحلل ومن يشغّل؟ الواجهة لا تعرف: في الملعب WASM، وعلى الجهاز برنامج dad نفسه.
import type { Transport } from "./lsp/client";

export interface Events {
  out(text: string): void;
  error(text: string): void;
  /** البرنامج ينتظر سطراً. */
  ask(): void;
  /** انتهى. null إن أوقفه المستخدم أو تعطل. */
  exit(code: number | null): void;
}

export interface Running {
  /** سطر من المستخدم، أو null إن أنهى الإدخال. */
  answer(line: string | null): void;
  stop(): void;
}

export interface Backend {
  language(): Transport;
  /** لا يصل أي حدث قبل أن ترجع هذه الدالة. */
  run(files: Record<string, string>, main: string, on: Events): Running;
}
