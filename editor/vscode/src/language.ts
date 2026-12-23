// language-configuration.json من كلمات المحرر نفسها. يُكتب بـ: npm run bless، ويفحص اختبار أنه مطابق.
import { DEFINERS, END, MIDDLES, OPENERS } from "../../core/src/lang/words";
import { anyOf } from "../../core/src/lang/textmate";

/** قواعد TextMate تكتب المحرف \x{0640}، وJavaScript تكتبه \u{0640}. */
const words = (all: Iterable<string>) => anyOf(all).replace(/\\x\{/g, "\\u{");
const pattern = (pattern: string) => ({ pattern, flags: "u" });

export const configuration = () => ({
  comments: { lineComment: "#" },
  brackets: [["(", ")"], ["[", "]"], ["{", "}"]],
  autoClosingPairs: [
    { open: "(", close: ")" },
    { open: "[", close: "]" },
    { open: "{", close: "}" },
    { open: '"', close: '"', notIn: ["comment"] },
    { open: "«", close: "»", notIn: ["string", "comment"] },
  ],
  surroundingPairs: [["(", ")"], ["[", "]"], ["{", "}"], ['"', '"'], ["«", "»"]],
  wordPattern: pattern("[\\p{L}_][\\p{L}\\p{M}\\p{N}_]*|[\\p{N}][\\p{N}_.٫]*"),
  indentationRules: {
    increaseIndentPattern: pattern(
      `^\\s*(?:${words(["غير_متزامن"])}\\s+)?(?:${words([...OPENERS, ...MIDDLES])}|${words(DEFINERS)}\\s+[\\p{L}_]|${words(["عامل"])}\\s+\\S+\\s*\\(\\s*${words(["ذات"])})`,
    ),
    decreaseIndentPattern: pattern(`^\\s*${words([...MIDDLES, END])}`),
  },
});

export const text = () => JSON.stringify(configuration(), null, 2) + "\n";
