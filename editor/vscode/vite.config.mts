import { copyFileSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig } from "vitest/config";

const here = import.meta.dirname;

export default defineConfig({
  build: {
    ssr: "src/extension.ts",
    outDir: "dist",
    target: "node22",
    minify: true,
    license: { fileName: "licenses.md" },
    rollupOptions: { external: ["vscode"], output: { format: "cjs", entryFileNames: "extension.js" } },
  },
  // كل المكتبات داخل الملف، فلا node_modules في الحزمة.
  ssr: { noExternal: true, external: ["vscode"] },
  plugins: [
    {
      name: "grammar",
      apply: "build",
      closeBundle: () =>
        copyFileSync(resolve(here, "../core/src/lang/dad.tmLanguage.json"), resolve(here, "dist/dad.tmLanguage.json")),
    },
  ],
  test: { include: ["test/**/*.test.ts"] },
});
