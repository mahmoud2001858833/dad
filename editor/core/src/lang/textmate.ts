// قواعد TextMate لضاد، من كلمات words.ts نفسها. يستعملها موقع التوثيق، وتصلح لإضافة VS Code.
// الملف dad.tmLanguage.json يُكتب بـ: npm run textmate -w core، ويفحص اختبار أنه مطابق.
import { BUILTINS, CONSTANTS, KEYWORDS, OPERATORS, normalize } from "./words";

const MARKS = "[\\x{064B}-\\x{065F}\\x{0670}\\x{0640}]*";
const EDGE = "[\\p{L}\\p{M}\\p{N}_]";
const NAME = "[\\p{L}_][\\p{L}\\p{M}\\p{N}_]*";

/** الكلمة بكل أشكالها: الهمزات والتشكيل والتطويل لا تغيّرها. */
const forms = (word: string) =>
  [...word].map((c) => (c === "ا" ? "[اأإآٱ]" : c === "ي" ? "[يى]" : c) + MARKS).join("");

export const anyOf = (words: Iterable<string>) => {
  // الأطول أولاً، حتى لا تسبق كلمةٌ كلمةً تبدأ بها.
  const all = [...words].sort((a, b) => b.length - a.length || (a < b ? -1 : 1));
  return `(?<!${EDGE})(?:${all.map(forms).join("|")})(?!${EDGE})`;
};

const self = ["ذات", "الأصل"].map(normalize);
const keywords = [...KEYWORDS].filter((w) => !CONSTANTS.has(w) && !OPERATORS.has(w) && !self.includes(w));
const definers = ["دالة", "صنف"].map(normalize);

const string = (begin: string, end: string, name: string) => ({
  name: `string.quoted.${name}.dad`,
  begin,
  end,
  patterns: [
    { name: "constant.character.escape.dad", match: "\\\\u\\{[0-9a-fA-F]*\\}|\\\\.|\\{\\{|\\}\\}" },
    { name: "meta.interpolation.dad", begin: "\\{", end: "\\}", patterns: [{ include: "#code" }] },
  ],
});

export const textmate = () => ({
  name: "dad",
  displayName: "ضاد",
  scopeName: "source.dad",
  fileTypes: ["dad"],
  patterns: [{ include: "#code" }],
  repository: {
    code: {
      patterns: [
        { include: "#block-comment" },
        { name: "comment.line.documentation.dad", match: "##.*$" },
        { name: "comment.line.number-sign.dad", match: "#.*$" },
        string('"""', '"""', "triple"),
        string('"', '"|$', "double"),
        string("«", "»|$", "other"),
        {
          name: "constant.numeric.dad",
          match: `(?<!${EDGE})(?:0x[0-9a-fA-F_]+|[0-9٠-٩۰-۹][0-9٠-٩۰-۹_]*(?:[.٫][0-9٠-٩۰-۹][0-9٠-٩۰-۹_]*)?(?:[eE][+-]?[0-9٠-٩۰-۹]+)?)`,
        },
        { name: "entity.name.function.decorator.dad", match: `@${NAME}` },
        {
          match: `(${anyOf(definers)})\\s+(${NAME})`,
          captures: {
            1: { name: "keyword.control.dad" },
            2: { name: "entity.name.function.dad" },
          },
        },
        // بعد النقطة اسم دائماً، ولو طابق كلمة من اللغة.
        { name: "variable.other.property.dad", match: `(?<=\\.)${NAME}` },
        { name: "variable.language.dad", match: anyOf(self) },
        { name: "constant.language.dad", match: anyOf(CONSTANTS) },
        { name: "keyword.operator.word.dad", match: anyOf(OPERATORS) },
        { name: "keyword.control.dad", match: anyOf(keywords) },
        { name: "support.function.dad", match: anyOf(BUILTINS) },
        { name: "variable.other.dad", match: NAME },
        { name: "keyword.operator.dad", match: "[+\\-*/%=<>!|&~^]+|[؟?][؟?.]" },
      ],
    },
    "block-comment": {
      name: "comment.block.dad",
      begin: "#\\[",
      end: "\\]#",
      patterns: [{ include: "#block-comment" }],
    },
  },
});

export const text = () => `${JSON.stringify(textmate(), null, 2)}\n`;
