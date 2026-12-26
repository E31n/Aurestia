// Only immutable build inputs. No API responses, preferences, media or account data.
const prefix = "aurestia-shell-";
const cacheName = prefix + "BUILD_ID";
const urls = new Set(FILES_TO_CACHE.map(name => new URL(name, self.registration.scope).href));

self.addEventListener("install", event => {
  event.waitUntil(caches.open(cacheName).then(cache =>
    cache.addAll([...urls].map(url => new Request(url, {cache: "reload"})))));
});

self.addEventListener("activate", event => {
  event.waitUntil((async () => {
    for (const name of await caches.keys()) {
      if (name.startsWith(prefix) && name !== cacheName) await caches.delete(name);
    }
    await self.clients.claim();
  })());
});

self.addEventListener("fetch", event => {
  const request = event.request;
  if (request.method !== "GET" || request.headers.has("range")) return;
  const url = new URL(request.url);
  if (url.origin !== location.origin) return;
  url.hash = ""; // Chrome keeps the page after # in a navigation.
  if (request.mode === "navigate" && url.pathname === "/") {
    url.pathname = "/index.html";
    url.search = "";
  }
  if (!urls.has(url.href)) return;
  event.respondWith(caches.open(cacheName).then(async cache => (await cache.match(url.href)) || fetch(request)));
});
