import { defineRouteMiddleware } from "@astrojs/starlight/route-data";

/** أقسام الموقع: اسم القسم في القائمة، وأول جزء من عنوان صفحاته. */
export const SECTIONS = [
  ["الكتاب", "book"],
  ["الأدلة", "guides"],
  ["المكتبة", "std"],
  ["الأخطاء", "errors"],
] as const;

export const sectionOf = (id: string) => {
  const first = id.split("/")[0];
  return first === "install" ? "book" : SECTIONS.find(([, s]) => s === first)?.[1];
};

/** القائمة الجانبية لقسم الصفحة وحده، و«التالي» لا يخرج منه. */
export const onRequest = defineRouteMiddleware((context) => {
  const route = context.locals.starlightRoute;
  const here = sectionOf(route.id);
  const label = SECTIONS.find(([, s]) => s === here)?.[0];
  const group = route.sidebar.find((g) => g.type === "group" && g.label === label);
  if (group?.type === "group") route.sidebar = group.entries;
  const base = import.meta.env.BASE_URL.replace(/\/$/, "");
  const id = (href: string) => decodeURIComponent(href).slice(base.length + 1);
  for (const side of ["prev", "next"] as const) {
    const link = route.pagination[side];
    if (link && (here === "errors" || sectionOf(id(link.href)) !== here)) route.pagination[side] = undefined;
  }
});
