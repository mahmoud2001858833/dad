// `dad lsp` الحقيقي، ليُختبر العميل مع الخادم نفسه.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import type { Transport } from "../src/lsp/client";

export const root = pathToFileURL(resolve(process.cwd(), "../..") + "/");
export const DAD = process.env.DAD_BIN ?? resolve(process.cwd(), "../../target/debug/dad");
export const hasDad = existsSync(DAD);

export function native(): Transport {
  const child = spawn(DAD, ["lsp"], { stdio: ["pipe", "pipe", "inherit"] });
  // الاختبار يغلق الخادم وقد تبقى رسالة في الطريق.
  child.stdin.on("error", () => {});
  let rest = Buffer.alloc(0);
  return {
    send(text) {
      const body = Buffer.from(text);
      child.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
      child.stdin.write(body);
    },
    listen(receive) {
      child.stdout.on("data", (chunk: Buffer) => {
        rest = Buffer.concat([rest, chunk]);
        for (;;) {
          const end = rest.indexOf("\r\n\r\n");
          if (end < 0) return;
          const size = Number(/Content-Length: (\d+)/i.exec(rest.subarray(0, end).toString())?.[1]);
          if (rest.length < end + 4 + size) return;
          receive(rest.subarray(end + 4, end + 4 + size).toString());
          rest = rest.subarray(end + 4 + size);
        }
      });
    },
    close: () => void child.kill(),
  };
}
