/**
 * «اسأل ضاد»: طلب بالعربية، فبرنامج ضاد في المحرر.
 *
 * يكلّم نموذجاً يعمل على جهاز القارئ نفسه، بواجهة OpenAI التي يرفعها
 * `mlx_lm server`. لا مفتاح، ولا حساب، ولا يخرج الطلب من الجهاز. وإن لم
 * يكن الخادم مرفوعاً قلنا ذلك وكيف يُرفع، ولا نرسل شيئاً إلى أي مكان آخر.
 *
 * انظر docs/guides/ai.md و docs/ai/README.md.
 */

/** العنوان الافتراضي: ما يرفعه `mlx_lm server --port 8477` على الجهاز. */
export const DEFAULT_HOST = "http://127.0.0.1:8477";

const ASK =
  "اكتب بلغة البرمجة ضاد. أجب بملف واحد كامل بين ```dad و```، فيه المطلوب فقط،" +
  " بلا شرح ولا أمثلة استعمال. أغلق كل كتلة بـ«انتهى».";

export class ModelOffline extends Error {
  constructor(readonly host: string) {
    super(`لا نموذج على ${host}`);
  }
}

/** أطول كتلة شيفرة في الجواب، أو الجواب كله إن لم تكن فيه كتلة. */
export function codeIn(answer: string): string {
  const blocks = [...answer.matchAll(/```[^\n]*\n([\s\S]*?)(?:```|$)/g)].map((m) => m[1]);
  const code = blocks.length ? blocks.reduce((a, b) => (b.length > a.length ? b : a)) : answer;
  return code.trimEnd() + "\n";
}

/** لغات يقع فيها النموذج حين لا يعرف الجواب بضاد: علامة قاطعة أن ما كتبه ليس ضاد. */
const FOREIGN =
  /<\/?[a-z]+[\s>]|<!DOCTYPE|^\s*(?:def|function|class|import|const|let|var|public|print)\s|console\.log|System\.out|#include/im;

/**
 * هل هذا نص ضاد؟ فحص خشن يسبق المحرر، لا يغني عن `dad`.
 *
 * النموذج ضعيف، وحين يُطلب منه ما ليس برنامج ضاد يكتب لغة أخرى واثقاً.
 * فبرنامج القارئ لا يُمسح إلا بشيء يشبه ضاد على الأقل.
 */
export function looksLikeDad(code: string): boolean {
  const text = code.replace(/^\s*#.*$/gm, "").trim(); // التعليقات بالعربية في كل لغة
  if (!text) return false;
  if (FOREIGN.test(text)) return false;
  return /[\u0621-\u064A]/.test(text); // بلا حرف عربي واحد، ليست ضاد
}

async function chat(host: string, messages: { role: string; content: string }[], signal?: AbortSignal) {
  let answer: Response;
  try {
    answer = await fetch(`${host}/v1/chat/completions`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      // بلا «model»: الخادم يجيب بالنموذج المرفوع. تسميته تجعله يحمّل غيره.
      body: JSON.stringify({ messages, temperature: 0.2, max_tokens: 900, stream: false }),
      signal,
    });
  } catch {
    throw new ModelOffline(host);
  }
  if (!answer.ok) throw new Error(`ردّ النموذج بـ ${answer.status}`);
  const data = await answer.json();
  return String(data?.choices?.[0]?.message?.content ?? "");
}

/** برنامج ضاد من طلب بالعربية. */
export async function write(host: string, request: string, signal?: AbortSignal): Promise<string> {
  const said = await chat(host, [
    { role: "system", content: ASK },
    { role: "user", content: request },
  ], signal);
  return codeIn(said);
}

/** إصلاح برنامج برسالة ضاد نفسها: هي أنفع ما يُعطى للنموذج. */
export async function repair(host: string, code: string, error: string, signal?: AbortSignal): Promise<string> {
  const said = await chat(host, [
    { role: "system", content: ASK },
    { role: "user", content: `هذا البرنامج فيه خطأ:\n\n\`\`\`dad\n${code}\`\`\`\n\n\`\`\`text\n${error}\n\`\`\`\n\nأصلحه واكتب الملف كاملاً.` },
  ], signal);
  return codeIn(said);
}

/** هل في هذا العنوان نموذج يردّ؟ */
export async function online(host: string): Promise<boolean> {
  try {
    const answer = await fetch(`${host}/v1/models`, { method: "GET" });
    return answer.ok;
  } catch {
    return false;
  }
}
