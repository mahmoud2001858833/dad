// إضافة Vite للتطوير: تشغّل dad الأصلي بدل WASM. لا تدخل في الموقع المنشور.
//
// تشغّل شيفرة الصفحة على جهازك بصلاحياتك، فخادم التطوير يبقى على 127.0.0.1 وحده.
import { type ChildProcess, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve, sep } from "node:path";
import type { Plugin, WebSocketClient } from "vite";

export function dadBridge(dad: string): Plugin {
  const running = new Map<string, ChildProcess>();
  /** إجابات وصلت قبل أن يبدأ البرنامج، وبرامج أُوقفت قبل أن تبدأ. */
  const early = new Map<string, (string | null)[]>();
  const answer = (child: ChildProcess, line: string | null) => {
    if (line === null) child.stdin?.end();
    else child.stdin?.write(line + "\n");
  };
  const stop = (id: string) => {
    running.get(id)?.kill("SIGKILL");
    running.delete(id);
    early.delete(id);
  };
  return {
    name: "dad-bridge",
    apply: "serve",
    configureServer(server) {
      if (!existsSync(dad)) server.config.logger.error(`لا يوجد ${dad}. شغّل أولاً: cargo build`);
      server.httpServer?.on("close", () => [...running.keys()].forEach(stop));

      server.ws.on("dad:open", ({ id }: { id: string }, client: WebSocketClient) => {
        const child = spawn(dad, ["lsp"], { stdio: ["pipe", "pipe", "inherit"] });
        child.on("error", () => {});
        child.stdin.on("error", () => {});
        running.set(id, child);
        client.socket.on("close", () => stop(id));
        let rest = Buffer.alloc(0);
        child.stdout.on("data", (chunk: Buffer) => {
          rest = Buffer.concat([rest, chunk]);
          for (;;) {
            const end = rest.indexOf("\r\n\r\n");
            if (end < 0) return;
            const size = Number(/Content-Length: (\d+)/i.exec(rest.subarray(0, end).toString())?.[1]);
            if (rest.length < end + 4 + size) return;
            client.send("dad:lsp", { id, text: rest.subarray(end + 4, end + 4 + size).toString() });
            rest = rest.subarray(end + 4 + size);
          }
        });
      });
      server.ws.on("dad:lsp", ({ id, text }: { id: string; text: string }) => {
        const body = Buffer.from(text);
        running.get(id)?.stdin?.write(Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`), body]));
      });

      type Run = { id: string; files: Record<string, string>; main: string };
      server.ws.on("dad:run", async ({ id, files, main }: Run, client: WebSocketClient) => {
        early.set(id, []);
        const dir = await mkdtemp(join(tmpdir(), "dad-playground-"));
        for (const [name, text] of Object.entries(files)) {
          const path = resolve(dir, name);
          if (!path.startsWith(dir + sep)) continue;
          await mkdir(dirname(path), { recursive: true });
          await writeFile(path, text);
        }
        const waiting = early.get(id);
        early.delete(id);
        if (!waiting) return void rm(dir, { recursive: true, force: true });
        const child = spawn(dad, ["run", main], { cwd: dir });
        running.set(id, child);
        client.socket.on("close", () => stop(id));
        child.stdin.on("error", () => {});
        waiting.forEach((line) => answer(child, line));
        child.stdout.setEncoding("utf8").on("data", (text) => client.send("dad:run", { id, kind: "out", text }));
        child.stderr.setEncoding("utf8").on("data", (text) => client.send("dad:run", { id, kind: "error", text }));
        child.on("error", (e) => client.send("dad:run", { id, kind: "error", text: e.message }));
        child.on("close", (code) => {
          running.delete(id);
          client.send("dad:run", { id, kind: "exit", code });
          void rm(dir, { recursive: true, force: true });
        });
      });
      server.ws.on("dad:answer", ({ id, line }: { id: string; line: string | null }) => {
        const child = running.get(id);
        if (child) answer(child, line);
        else early.get(id)?.push(line);
      });
      server.ws.on("dad:close", ({ id }: { id: string }) => stop(id));
    },
  };
}
