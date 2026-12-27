// Pholix 离线缓存：同源 GET 先回缓存，再在后台更新；其余请求直接放行。
const CACHE = "pholix-v1";
const CORE = ["./", "./index.html", "./manifest.webmanifest", "./icon-180.png", "./icon-192.png", "./icon-512.png"];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE).then((cache) => cache.addAll(CORE)).then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((key) => key !== CACHE).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

// 只缓存静态产物；/proxy、/cache、/remote 等接口与媒体流必须直连。
function isStatic(request, url) {
  if (request.mode === "navigate") return true;
  return /\.(?:js|mjs|wasm|css|html|png|jpe?g|gif|svg|webp|ico|woff2?|ttf|otf|webmanifest)$/i.test(
    url.pathname,
  );
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (!isStatic(request, url)) return;
  event.respondWith(
    caches.open(CACHE).then(async (cache) => {
      const cached = await cache.match(request);
      const network = fetch(request)
        .then((response) => {
          if (response.ok) cache.put(request, response.clone());
          return response;
        })
        .catch(() => cached);
      return cached || network;
    }),
  );
});
