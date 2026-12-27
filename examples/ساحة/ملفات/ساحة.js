// ما يحتاجه المتصفح وحده: النسخ، وعدّاد الحروف، والأخبار المباشرة من الخادم.

const انسخ = document.getElementById("انسخ");
if (انسخ) {
  انسخ.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(انسخ.dataset["شيفرة"]);
      const كان = انسخ.textContent;
      انسخ.textContent = "نُسخت";
      setTimeout(() => (انسخ.textContent = كان), 1600);
    } catch {
      انسخ.textContent = "تعذّر النسخ";
    }
  });
}

const حقل = document.querySelector('textarea[name="الشيفرة"]');
const عدّاد = document.getElementById("عدّاد-حروف");
if (حقل && عدّاد) {
  const عدّ = () => {
    const أسطر = حقل.value === "" ? 0 : حقل.value.split("\n").length;
    عدّاد.textContent = `${أسطر.toLocaleString("ar-EG")} سطراً`;
  };
  حقل.addEventListener("input", عدّ);
  عدّ();
  // Ctrl+Enter ينشر، فلا تترك يدك لوحة المفاتيح.
  حقل.addEventListener("keydown", (ح) => {
    if ((ح.metaKey || ح.ctrlKey) && ح.key === "Enter") حقل.form.requestSubmit();
  });
}

// الأخبار: برنامج ينشره أحدهم الآن يظهر في السجل بلا تحديث.
const حالة = document.getElementById("حالة-المباشر");
const سجل = document.getElementById("سجل");
const أخبار = new EventSource("/مباشر");

أخبار.addEventListener("open", () => {
  if (حالة) حالة.textContent = "الساحة مفتوحة";
});
أخبار.addEventListener("error", () => {
  if (حالة) حالة.textContent = "انقطع الاتصال";
});
أخبار.addEventListener("جديد", (ح) => {
  const ب = JSON.parse(ح.data);
  if (!سجل) return;
  const قيد = document.createElement("li");
  قيد.className = "قيد وصل-الآن";
  قيد.innerHTML = `
    <a class="رقم" href="/برنامج/${ب.الرقم}"></a>
    <div class="متن-قيد">
      <h3><a href="/برنامج/${ب.الرقم}"></a></h3>
      <p class="بيانات">الآن · وصل ونحن ننظر</p>
    </div>`;
  قيد.querySelector(".رقم").textContent = ب.الرقم.toLocaleString("ar-EG");
  قيد.querySelector("h3 a").textContent = ب.العنوان;
  قيد.querySelector(".بيانات").textContent = `${ب.الكاتب} · الآن`;
  سجل.prepend(قيد);
});

// «شغّله»: البرنامج يسافر داخل الرابط بعد #، فلا يصل إلى أي خادم.
// الترميز نفسه الذي يقرؤه الملعب: deflate-raw ثم base64url بعد العلامة «ض1.».
const شغله = document.getElementById("شغله");
if (شغله && انسخ && "CompressionStream" in window) {
  (async () => {
    try {
      const بايتات = new TextEncoder().encode(انسخ.dataset["شيفرة"]);
      const مضغوط = new Response(
        new Blob([بايتات]).stream().pipeThrough(new CompressionStream("deflate-raw")),
      );
      const خام = new Uint8Array(await مضغوط.arrayBuffer());
      let نص = "";
      for (const ب of خام) نص += String.fromCharCode(ب);
      const رمز = btoa(نص).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
      شغله.href = `/ملعب/#${encodeURIComponent("ض1.")}${رمز}`;
      شغله.hidden = false;
    } catch {
      // بلا ملعب أفضل من رابط لا يفتح شيئاً.
    }
  })();
}
