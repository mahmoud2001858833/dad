// VS Code حقيقي بمجلد إعدادات مؤقت: يفتح ملفاً، ويسأل الإضافة ما يسأله المستخدم.
// محلياً: VSCODE_BIN=مسار البرنامج المثبت، ولا تُلمس إعداداته. وبدونه تُنزَّل نسخة للاختبار.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const here = resolve(import.meta.dirname, "..");
// DAD_EXTENSION لتجربة حزمة مفكوكة بدل هذا المجلد.
const extension = process.env.DAD_EXTENSION ?? here;
const bin = process.env.VSCODE_BIN ?? (await (await import("@vscode/test-electron")).downloadAndUnzipVSCode());
// مسار قصير: المقبس الذي ينشئه VS Code لا يقبل مساراً طويلاً.
const home = realpathSync(mkdtempSync(join(process.platform === "darwin" ? "/tmp" : tmpdir(), "dad-vs-")));
const work = join(home, "عمل");
mkdirSync(work);
mkdirSync(join(home, "user-data", "User"), { recursive: true });
const dad = process.env.DAD_BIN ?? resolve(here, "../../target/debug", process.platform === "win32" ? "dad.exe" : "dad");
writeFileSync(
  join(home, "user-data", "User", "settings.json"),
  JSON.stringify({ "dad.path": dad, "telemetry.telemetryLevel": "off", "update.mode": "none", "extensions.autoUpdate": false }),
);

// VSCODE_PORTABLE ينقل كل ما يكتبه إلى مجلدنا، حتى ~/.vscode.
const env = { ...process.env, VSCODE_PORTABLE: home, DAD_TEST_WORK: work };
// موجود في طرفية VS Code نفسه، ويجعله يعمل كأنه node.
delete env.ELECTRON_RUN_AS_NODE;
const child = spawn(
  bin,
  [
    work,
    `--extensionDevelopmentPath=${extension}`,
    `--extensionTestsPath=${join(here, "test", "suite.cjs")}`,
    "--disable-workspace-trust",
    "--skip-welcome",
    "--skip-release-notes",
    "--disable-extensions",
    "--disable-updates",
    "--no-sandbox",
    "--disable-gpu",
  ],
  { env, stdio: "inherit" },
);
const late = setTimeout(() => child.kill("SIGKILL"), 240_000);
const code = await new Promise((done) => child.on("exit", (c) => done(c ?? 1)));
clearTimeout(late);
if (code !== 0) {
  // سجل الإضافة هو ما يقول السبب.
  for (const f of readdirSync(join(home, "user-data", "logs"), { recursive: true, encoding: "utf8" })) {
    if (/exthost\.log$|dad-lang.*\.log$/.test(f)) console.error(`── ${f}\n${readFileSync(join(home, "user-data", "logs", f), "utf8")}`);
  }
}
rmSync(home, { recursive: true, force: true, maxRetries: 5 });
console.log(code === 0 ? "نجحت الإضافة في VS Code" : `فشلت: ${code}`);
process.exit(code);
