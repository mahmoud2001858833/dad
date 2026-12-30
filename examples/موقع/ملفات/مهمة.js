// انتظار ما يكتبه النموذج: يعطينا الخادم رقم مهمة، ونسأله عنها كل ثانية حتى تنتهي.

import { eastern, make } from "./موقع.js";

const nap = (ms) => new Promise((done) => setTimeout(done, ms));

/** ينتظر مهمة، ويقول أين وصلت. */
export async function wait(job, tell) {
  const start = Date.now();
  let stage = job["المرحلة"];
  for (let misses = 0; ;) {
    tell(stage, Math.round((Date.now() - start) / 1000));
    await nap(1000);
    try {
      const r = await fetch(`/مهمة/${encodeURIComponent(job["مهمة"])}`, { headers: { Accept: "application/json" } });
      if (r.status === 404) throw new Error(await r.text());
      if (!r.ok) throw new TypeError("تعذر السؤال عن المهمة");
      const now = await r.json();
      if (now["الرد"]) return now["الرد"];
      stage = now["المرحلة"];
      misses = 0;
    } catch (e) {
      // انقطاع لحظة لا يضيع البرنامج.
      if (!(e instanceof TypeError) || ++misses > 5) throw e;
    }
  }
}

/** يعرض أين وصلت المهمة، وكم مضى عليها. */
export function progress(el) {
  const words = make("span");
  const clock = make("span", "ساعة");
  el.replaceChildren(words, clock);
  return (stage, seconds) => {
    if (words.textContent !== `${stage}…`) words.textContent = `${stage}…`;
    clock.textContent = seconds > 2 ? `${eastern(seconds)} ث` : "";
  };
}
