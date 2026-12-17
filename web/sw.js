// 離線快取（Service Worker）：瀏覽器在背景替網頁存一份檔案，沒網路時拿出來用。
// - 程式本體：先上網拿新版（3 秒內沒回應就用存著的），這樣更新會自動生效
// - 字型：很大又不會變，存過就直接用
const CACHE = "novel-reader-v1";
const APP = ["./", "index.html", "novel-reader.js", "novel-reader_bg.wasm", "manifest.json", "icon-180.png", "icon-192.png"];
const FONTS = ["fonts/NotoSansTC-Regular.otf", "fonts/NotoSerifTC-Regular.otf", "fonts/NotoSansSC-Regular.otf"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll([...APP, ...FONTS])).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

async function networkFirst(req) {
  const cache = await caches.open(CACHE);
  const timeout = new Promise((resolve) => setTimeout(resolve, 3000));
  const network = fetch(req).then((res) => {
    if (res.ok) cache.put(req, res.clone());
    return res;
  });
  const res = await Promise.race([network.catch(() => undefined), timeout]);
  return res || (await cache.match(req, { ignoreSearch: true })) || network;
}

async function cacheFirst(req) {
  const cache = await caches.open(CACHE);
  const hit = await cache.match(req);
  if (hit) return hit;
  const res = await fetch(req);
  if (res.ok) cache.put(req, res.clone());
  return res;
}

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  e.respondWith(url.pathname.includes("/fonts/") ? cacheFirst(e.request) : networkFirst(e.request));
});
