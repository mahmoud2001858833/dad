// GitHub Pages لا يسمح بترويسات من عندنا، والذاكرة المشتركة (لأجل «اقرأ») تحتاج ترويستين.
// هذا الـ Service Worker يضيفهما إلى ملفات الموقع نفسه.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  const { request } = e;
  if (new URL(request.url).origin !== self.location.origin) return;
  e.respondWith(
    fetch(request).then((r) => {
      if (r.status === 0) return r;
      const headers = new Headers(r.headers);
      headers.set("Cross-Origin-Opener-Policy", "same-origin");
      headers.set("Cross-Origin-Embedder-Policy", "credentialless");
      return new Response(r.body, { status: r.status, statusText: r.statusText, headers });
    }),
  );
});
