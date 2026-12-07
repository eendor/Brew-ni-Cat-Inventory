// Keeps the app opening without internet. The build adds a line in front of this file with
// self.__BUILD and self.__PRECACHE (scripts/stamp_sw.py), since the bundler minifies it.
// A new build gets a new cache and the old one is removed.
const BUILD = self.__BUILD || 'dev';
const PRECACHE = self.__PRECACHE || [];
const CACHE = 'stock-' + BUILD;

self.addEventListener('install', (event) => {
  event.waitUntil(caches.open(CACHE).then((c) => c.addAll(PRECACHE)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  // The database is always asked live; the app keeps unsent entries itself.
  if (url.origin !== self.location.origin) return;
  if (req.mode === 'navigate') {
    event.respondWith(
      fetch(req).catch(() => caches.match('/').then((hit) => hit || Response.error()))
    );
    return;
  }
  event.respondWith(caches.match(req).then((hit) => hit || fetch(req)));
});
