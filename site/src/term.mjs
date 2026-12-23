/** ما كتبه الباحث، كما نسأل عنه الفهرس. رمز الخطأ يُكتب بأرقام مشرقية، وقد يأتي بلا حرفه. */
export function term(text) {
  const t = text.trim();
  const code = t.match(/^([ضق]?)([0-9٠-٩]{3,4})$/);
  if (!code) return t;
  const digits = code[2].replace(/[0-9]/g, (d) => String.fromCharCode(0x660 + +d));
  return (code[1] || (digits.length === 3 ? "ق" : "ض")) + digits;
}

/** عشرون عنوان خطأ فيها «دالة»، والباحث عنها يريد فصل الدوال: فالعنوان لا يغلب المتن، والصفحة الطويلة لا تُعاقب. */
export const ranking = { metaWeights: { title: 1 }, pageLength: 0.1 };
