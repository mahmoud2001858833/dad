// إضافة رقيقة حول `dad`: الخادم يفهم اللغة، وهنا تشغيله وأوامر المحرر فقط.
import { execFile } from "node:child_process";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import * as vscode from "vscode";
import { LanguageClient } from "vscode-languageclient/node";

const INSTALL = "https://github.com/mahmoud2001858833/dad#readme";
const t = vscode.l10n.t;

let client: LanguageClient | undefined;
let log: vscode.LogOutputChannel;
let running: vscode.TaskExecution | undefined;
/** التشغيل والإيقاف واحد بعد الآخر، ولو تغيّر الإعداد أثناء البدء. */
let turn: Promise<void> = Promise.resolve();

const setting = (name: string) => vscode.workspace.getConfiguration("dad").get<string>(name, "").trim();

const works = (path: string) =>
  new Promise<boolean>((done) => {
    execFile(path, ["--version"], { timeout: 20_000 }, (error) => done(!error));
  });

/** برنامج dad الذي سنستعمله، أو undefined بعد أن نسأل المستخدم. */
async function find(): Promise<string | undefined> {
  const own = setting("path").replace(/^~(?=[\\/])/, homedir());
  const all = own ? [own] : ["dad", join(homedir(), ".cargo", "bin", "dad")];
  for (const path of all) if (await works(path)) return path;
  // لا ننتظر الجواب: الرسالة قد تبقى مفتوحة، وبقية الإضافة تعمل.
  void ask(own);
  return undefined;
}

async function ask(own: string) {
  const install = t("طريقة التثبيت");
  const choose = t("حدد المسار");
  const text = own
    ? t("المسار في الإعداد dad.path لا يعمل: {0}", own)
    : t("لم أجد برنامج ضاد. الألوان تعمل، والأخطاء والإكمال والتشغيل تحتاجه.");
  const answer = await vscode.window.showWarningMessage(text, install, choose);
  if (answer === install) await vscode.env.openExternal(vscode.Uri.parse(INSTALL));
  if (answer === choose) await vscode.commands.executeCommand("workbench.action.openSettings", "dad.path");
}

function restart(): Promise<void> {
  turn = turn
    .then(async () => {
      const old = client;
      client = undefined;
      // خادم لا يُغلق كما يجب لا يمنع بدء غيره.
      await old?.dispose().catch((e) => log.warn(String(e)));
      const command = await find();
      if (!command) return;
      const made = new LanguageClient(
        "dad",
        "ضاد",
        { command, args: ["lsp"] },
        {
          documentSelector: [{ scheme: "file", language: "dad" }, { scheme: "untitled", language: "dad" }],
          initializationOptions: { digits: setting("format.digits") },
          outputChannel: log,
        },
      );
      await made.start();
      client = made;
    })
    .catch((e) => log.error(String(e)));
  return turn;
}

/** الملف المفتوح بعد حفظه، والمجلد الذي يعمل فيه. */
async function current(): Promise<{ file: string; folder: string } | undefined> {
  const doc = vscode.window.activeTextEditor?.document;
  if (doc?.languageId !== "dad") {
    void vscode.window.showInformationMessage(t("افتح ملف ‎.dad أولاً."));
    return undefined;
  }
  // ملف جديد: يسأل VS Code أين يُحفظ.
  const uri = doc.isUntitled || doc.isDirty ? await vscode.workspace.save(doc.uri) : doc.uri;
  if (uri?.scheme !== "file") {
    void vscode.window.showInformationMessage(t("احفظ الملف أولاً ليعمل."));
    return undefined;
  }
  return { file: uri.fsPath, folder: dirname(uri.fsPath) };
}

/** في الطرفية، حتى تعمل «اقرأ». المعاملات منفصلة، فلا يفسرها أي shell. */
async function launch(name: string, args: (at: { file: string; folder: string }) => string[]) {
  const at = await current();
  const command = at && (await find());
  if (!at || !command) return;
  running?.terminate();
  const work = new vscode.ProcessExecution(command, args(at), { cwd: at.folder });
  const task = new vscode.Task({ type: "dad", name }, vscode.TaskScope.Workspace, name, "ضاد", work);
  task.presentationOptions = { focus: true, clear: true, panel: vscode.TaskPanelKind.Dedicated, showReuseMessage: false };
  running = await vscode.tasks.executeTask(task);
}

/** VS Code يكلم `dad debug` مباشرة، فلا شيء هنا غير تشغيله. */
const adapter: vscode.DebugAdapterDescriptorFactory = {
  async createDebugAdapterDescriptor() {
    const command = await find();
    // إلغاء هادئ: `find` سأل المستخدم عن المسار.
    if (!command) throw new vscode.CancellationError();
    return new vscode.DebugAdapterExecutable(command, ["debug"]);
  },
};

const configurations: vscode.DebugConfigurationProvider = {
  provideDebugConfigurations: () => [{ type: "dad", request: "launch", name: "ضاد", program: "${file}" }],
  /** F5 بلا launch.json يصل هنا فارغاً. */
  async resolveDebugConfiguration(_folder, config) {
    if (config.type) return config;
    const at = await current();
    return at && { type: "dad", request: "launch", name: "ضاد", program: at.file };
  },
  resolveDebugConfigurationWithSubstitutedVariables(_folder, config) {
    if (typeof config.program === "string") config.cwd ??= dirname(config.program);
    return config;
  },
};

/** ما يُحسب عند التمرير: الاسم الذي تحت المؤشر وما قبله من `أ.ب`، بلا الفاصلة العربية بعده. */
const hovered: vscode.EvaluatableExpressionProvider = {
  provideEvaluatableExpression(doc, at) {
    const word = doc.getWordRangeAtPosition(at, /[\p{L}\p{M}\p{N}_]+/u);
    const chain = doc.getWordRangeAtPosition(at, /[\p{L}_][\p{L}\p{M}\p{N}_]*(\.[\p{L}_][\p{L}\p{M}\p{N}_]*)*/u);
    return word && chain && new vscode.EvaluatableExpression(new vscode.Range(chain.start, word.end));
  },
};

async function debug() {
  const at = await current();
  if (!at) return;
  const config = { type: "dad", request: "launch", name: "ضاد", program: at.file };
  await vscode.debug.startDebugging(vscode.workspace.getWorkspaceFolder(vscode.Uri.file(at.file)), config);
}

export async function activate(context: vscode.ExtensionContext) {
  log = vscode.window.createOutputChannel("ضاد", { log: true });
  const command = (id: string, f: () => unknown) => vscode.commands.registerCommand(id, f);
  context.subscriptions.push(
    log,
    command("dad.run", () => launch(t("تشغيل"), ({ file }) => ["--error-format", setting("run.errorFormat"), "run", file])),
    command("dad.debug", debug),
    vscode.debug.registerDebugAdapterDescriptorFactory("dad", adapter),
    vscode.debug.registerDebugConfigurationProvider("dad", configurations),
    vscode.languages.registerEvaluatableExpressionProvider("dad", hovered),
    command("dad.test", () => launch(t("اختبارات"), ({ folder }) => ["test", folder])),
    command("dad.format", () => vscode.commands.executeCommand("editor.action.formatDocument")),
    command("dad.restart", restart),
    command("dad.log", () => log.show()),
    vscode.tasks.onDidEndTask((e) => {
      if (e.execution === running) running = undefined;
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("dad.path") || e.affectsConfiguration("dad.format")) void restart();
    }),
  );
  await restart();
}

export async function deactivate() {
  await turn;
  await client?.dispose();
}
