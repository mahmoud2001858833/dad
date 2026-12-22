// خادم اللغة في الخلفية، فلا تتأخر الكتابة مهما كبر الملف.
import { type Dad, load } from "./module";

let server: InstanceType<Dad["Server"]> | undefined;
const early: string[] = [];
let timer = 0;

const send = (all: string[]) => {
  for (const m of all) postMessage(m);
};

function receive(text: string) {
  if (!server) return void early.push(text);
  send(server.message(text));
  // الأخطاء بعد أن تهدأ الكتابة، لا مع كل حرف.
  clearTimeout(timer);
  timer = self.setTimeout(() => send(server!.settle()), 30);
}

addEventListener("message", async (e: MessageEvent<{ base: string } | string>) => {
  if (typeof e.data === "string") return receive(e.data);
  const dad = await load(e.data.base);
  server = new dad.Server();
  early.splice(0).forEach(receive);
});
