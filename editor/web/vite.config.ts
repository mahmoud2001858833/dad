import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig } from "vitest/config";
import { dadBridge } from "./dev/bridge.ts";

const wasm = resolve(import.meta.dirname, process.env.DAD_WASM ?? "public/wasm", "dad_wasm_bg.wasm");
const dad = process.env.DAD_BIN ?? resolve(import.meta.dirname, "../../target/debug/dad");

export default defineConfig(({ command, mode }) => {
  const ready = existsSync(wasm) && !process.env.DAD_NATIVE;
  if (command === "build" && !ready && mode !== "test") {
    throw new Error("لا يوجد public/wasm. ابنِه أولاً: scripts/build-wasm.sh");
  }
  return {
    // الموقع في مجلد فرعي على GitHub Pages.
    base: "./",
    define: { __DAD_WASM__: JSON.stringify(ready) },
    plugins: ready ? [] : [dadBridge(dad)],
    worker: { format: "es" as const },
    build: {
      target: "es2023",
      rolldownOptions: {
        // الملعب صفحة، و embed.js وحدة تستوردها صفحات أخرى: اسمها ثابت، وما تصدّره يبقى.
        input: { index: resolve(import.meta.dirname, "index.html"), embed: resolve(import.meta.dirname, "src/embed.ts") },
        preserveEntrySignatures: "exports-only" as const,
        output: { entryFileNames: (c: { name: string }) => (c.name === "embed" ? "embed.js" : "assets/[name]-[hash].js") },
      },
    },
    server: {
      host: "127.0.0.1",
      fs: { allow: ["../.."] },
      headers: {
        "Cross-Origin-Opener-Policy": "same-origin",
        "Cross-Origin-Embedder-Policy": "credentialless",
      },
    },
    test: { include: ["test/**/*.test.ts"] },
  };
});
