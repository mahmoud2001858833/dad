// يعمل دفتر كاملاً بلا هذا الملف. هنا قائمة الجوال، وسطر جديد في الفاتورة، ومجموع القيد وأنت تكتب.
document.documentElement.classList.add("فيه-جافا");

const الجانب = document.querySelector(".جانب");
const الزر = document.createElement("button");
الزر.className = "قائمة-الجوال";
الزر.type = "button";
الزر.textContent = "الأقسام";
الزر.setAttribute("aria-expanded", "false");
الزر.onclick = () => الزر.setAttribute("aria-expanded", الجانب.classList.toggle("مفتوح"));
الجانب.firstElementChild.after(الزر);

for (const ورقة of document.querySelectorAll("[data-سطور]")) {
  const الجسم = ورقة.querySelector("tbody");
  const زيادة = document.createElement("button");
  زيادة.type = "button";
  زيادة.textContent = "أضف سطراً";
  زيادة.onclick = () => {
    const رقم = الجسم.rows.length + 1;
    const سطر = الجسم.rows[0].cloneNode(true);
    for (const مدخل of سطر.querySelectorAll("input, select")) {
      مدخل.name = مدخل.name.replace(/-[^-]+$/, "-" + رقم.toLocaleString("ar-EG", { useGrouping: false }));
      مدخل.setAttribute("aria-label", مدخل.getAttribute("aria-label").replace(/\S+$/, رقم.toLocaleString("ar-EG")));
      if (مدخل.tagName === "SELECT") مدخل.selectedIndex = 0; else مدخل.value = "";
    }
    الجسم.append(سطر);
    سطر.querySelector("input, select").focus();
  };
  ورقة.after(زيادة);
}
