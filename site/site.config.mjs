// إعدادات الموقع كلها هنا.
export default {
  // عنوان النشر. على GitHub Pages: DAD_SITE_BASE=/dad
  site: process.env.DAD_SITE_URL ?? "http://localhost:4330",
  base: (process.env.DAD_SITE_BASE ?? "").replace(/\/$/, ""),
  // رابط الملعب إن كان مبنياً ومنشوراً، مثل /dad/play/ . إن كان فارغاً فلا يظهر زر «جرّبه» في أي مكان.
  playground: process.env.DAD_PLAYGROUND ?? "",
  // حيث يصل من يضغط رابطاً إلى ملف في المشروع ليس صفحة في الموقع.
  repo: "https://github.com/mahmoud2001858833/dad",
};
