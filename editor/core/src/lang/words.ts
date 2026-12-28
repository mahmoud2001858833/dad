// كلمات ضاد: أي كلمة هذه، وهل تفتح كتلة أو تغلقها؟
import { ExternalTokenizer, type InputStream, type Stack } from "@lezer/lr";
import * as t from "./parser.terms";

/** الشكل الموحد للكلمة، كما في crates/dad_lexer/src/normalize.rs. */
export function normalize(word: string): string {
  return word
    .normalize("NFC")
    .replace(/[\u064B-\u065F\u0670\u0640\u200B-\u200F\u061C\u2060\uFEFF]/g, "")
    .replace(/[أإآٱ]/g, "ا")
    .replace(/ى/g, "ي");
}

const set = (words: string) => new Set(words.split(" ").map(normalize));

/** تفتح كتلة حين تبدأ السطر. «دالة» و«صنف» بعدهما اسم، و«عامل» بعدها رمز. */
export const OPENERS = set("إذا طالما لكل حاول مع طابق");
export const DEFINERS = set("دالة صنف");
/** تفصل بين أجزاء الكتلة، ولها إزاحة أول الكتلة. */
export const MIDDLES = set("وإلا التقط أخيراً حالة");
export const END = normalize("انتهى");
export const CONSTANTS = set("صح خطأ عدم");
export const OPERATORS = set("و أو ليس هو في");
export const KEYWORDS = set(
  "متغير ثابت إذا وإلا طالما لكل في توقف تابع دالة أرجع انتهى صح خطأ عدم و أو ليس هو صنف يرث الأصل حاول التقط أخيراً ارفع باسم استورد من خارجي عام أنتج غير_متزامن انتظر مع طابق حالة تجاوز أكد احذف",
);
export const BUILTINS = set(
  "اطبع اقرأ طول نوع نص بايتات تمثيل عدد صحيح عشري منطقي مدى قائمة صف قاموس مجموعة مرجع_ضعيف ضبط_الأرقام مجموع أكبر أصغر مرتبة رتب معكوس مرقّمة ادمج خريطة مصفّاة أي كل هو_من لديه_خاصية احصل_خاصية ضع_خاصية خواص مكرر التالي تجزئة مساعدة اخرج خاصية ثابتة صنفية",
);
const SELF = set("ذات الأصل");
const ASYNC = normalize("غير_متزامن");
const OPERATOR_DEF = normalize("عامل");
/** «عامل + (ذات، آخر)» تعريف. و«عامل *= (س + ١)» متغير اسمه «عامل». */
const DEFINES_OPERATOR = /^ *[+\-*/%=<>![\]]+ *\( *(ذات *[،,)]|$)/;

const start = /[\p{L}_]/u;
const more = /[\p{L}\p{M}\p{N}_\u200B-\u200F\u061C\u2060\uFEFF]/u;
const char = (code: number) => (code < 0 ? "" : String.fromCodePoint(code));

/** ما قبل الكلمة في سطرها. نكتفي بما يكفي لنعرف هل هي أول السطر. */
function before(input: InputStream): string {
  let text = "";
  for (let i = -1; i > -200; i--) {
    const c = input.peek(i);
    if (c < 0 || c === 10) return text;
    text = char(c) + text;
  }
  return text;
}

/** ما بقي من السطر بعد الكلمة. */
function rest(input: InputStream): string {
  let text = "";
  for (let i = 0; i < 200; i++) {
    const c = input.peek(i);
    if (c < 0 || c === 10) break;
    text += char(c);
  }
  return text;
}

export const words = new ExternalTokenizer(
  (input: InputStream, stack: Stack) => {
    if (input.next === 64 && start.test(char(input.peek(1)))) {
      input.advance();
      while (/[\p{L}\p{M}\p{N}_.]/u.test(char(input.next))) input.advance();
      return input.acceptToken(t.Decorator);
    }
    if (!start.test(char(input.next))) return;
    const line = before(input);
    let word = "";
    while (more.test(char(input.next))) {
      word += char(input.next);
      input.advance();
    }
    word = normalize(word);
    let after = 0;
    while (input.peek(after) === 32) after++;
    const next = char(input.peek(after));

    if (/\.\s*$/.test(line)) return input.acceptToken(t.Property);
    const lead = normalize(line.trim());
    const first = lead === "" || lead === ASYNC;
    if (first && stack.canShift(t.Open)) {
      if (OPENERS.has(word)) return input.acceptToken(t.Open);
      // «دالة(س) => س» في أول السطر قيمة، لا تعريف.
      if (DEFINERS.has(word) && next !== "(") return input.acceptToken(t.DefOpen);
      if (word === OPERATOR_DEF && DEFINES_OPERATOR.test(rest(input))) return input.acceptToken(t.Open);
      if (MIDDLES.has(word)) return input.acceptToken(t.Middle);
    }
    if (word === END && lead === "") return input.acceptToken(t.End);
    if (SELF.has(word)) return input.acceptToken(t.Self);
    if (CONSTANTS.has(word)) return input.acceptToken(t.Constant);
    if (OPERATORS.has(word)) return input.acceptToken(t.WordOperator);
    if (KEYWORDS.has(word)) return input.acceptToken(t.Keyword);
    const previous = lead.split(/\s+/).pop() ?? "";
    if (DEFINERS.has(previous)) return input.acceptToken(t.Definition);
    if (BUILTINS.has(word)) return input.acceptToken(t.Builtin);
    input.acceptToken(next === "(" ? t.Call : t.Name);
  },
  { contextual: true },
);

/** تعليق متعدد الأسطر. قد يكون بداخله مثله. */
export const comments = new ExternalTokenizer((input: InputStream) => {
  if (input.next !== 35 || input.peek(1) !== 91) return;
  let depth = 0;
  while (input.next >= 0) {
    const [a, b] = [input.next, input.peek(1)];
    if (a === 35 && b === 91) depth++;
    else if (a === 93 && b === 35) depth--;
    else {
      input.advance();
      continue;
    }
    input.advance(2);
    if (depth === 0) break;
  }
  input.acceptToken(t.BlockComment);
});
