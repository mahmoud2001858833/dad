// يضيف التعليق الجديد إلى الصفحة المفتوحة لحظة كتابته. وبلا هذا الملف تعمل الصفحة، ويظهر عند تحديثها.
const list = document.getElementById("list");
new EventSource(list.dataset.news).onmessage = (event) => {
  const comment = JSON.parse(event.data);
  if (list.querySelector(`[data-id="${comment["رقم"]}"]`)) return;
  const item = document.createElement("li");
  const writer = document.createElement("b");
  const text = document.createElement("span");
  item.dataset.id = comment["رقم"];
  // textContent لا innerHTML: التعليق كتبه زائر.
  writer.textContent = comment["الكاتب"];
  text.textContent = comment["النص"];
  item.append(writer, " ", text);
  list.append(item);
};
