// Keeps the editor working offline. Online, the newest version always wins.
const CACHE = "hexatypes";
const FILES = ["./", "main.js", "host.js", "icon.svg", "icon-192.png", "manifest.webmanifest", "pkg/hexatypes.js", "pkg/hexatypes_bg.wasm"];
addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)));
  skipWaiting();
});
addEventListener("activate", (e) => e.waitUntil(clients.claim()));
addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  e.respondWith((async () => {
    const cache = await caches.open(CACHE);
    try {
      const r = await fetch(e.request);
      if (r.ok) cache.put(e.request, r.clone());
      return r;
    } catch (err) {
      const hit = await cache.match(e.request, { ignoreSearch: true });
      if (hit) return hit;
      throw err;
    }
  })());
});
