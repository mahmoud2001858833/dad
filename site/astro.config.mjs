import { readFileSync } from "node:fs";
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import { build, sources } from "./scripts/pages.mjs";
import config from "./site.config.mjs";

await build();
const { sidebar } = JSON.parse(readFileSync(new URL("./src/generated.json", import.meta.url), "utf8"));

/** أثناء التطوير: كل تغيير في docs يعيد صنع الصفحات. */
const watch = {
  name: "dad-docs",
  hooks: {
    "astro:server:setup": ({ server }) => {
      let timer;
      server.watcher.add(sources);
      server.watcher.on("change", (file) => {
        if (!sources.some((s) => file.startsWith(s))) return;
        clearTimeout(timer);
        timer = setTimeout(() => build().catch((e) => console.error(e.message)), 100);
      });
    },
  },
};

export default defineConfig({
  site: config.site,
  base: config.base || "/",
  telemetry: false,
  devToolbar: { enabled: false },
  integrations: [
    starlight({
      title: "ضاد",
      description: "لغة برمجة كلماتها عربية، ورسائل أخطائها عربية.",
      locales: { root: { label: "العربية", lang: "ar", dir: "rtl" } },
      disable404Route: false,
      expressiveCode: false,
      credits: false,
      sidebar,
      customCss: ["./src/styles/site.css"],
      routeMiddleware: "./src/section.ts",
      components: Object.fromEntries(
        ["Header", "Sidebar", "PageTitle", "MarkdownContent", "Pagination", "Search"].map((c) => [c, `./src/components/${c}.astro`]),
      ),
      favicon: "/favicon.svg",
    }),
    watch,
  ],
});
