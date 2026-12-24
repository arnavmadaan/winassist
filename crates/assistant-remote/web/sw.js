// Minimal service worker: makes the app installable. Network first, so a new
// WinAssist version is picked up immediately; the shell is cached for offline open.
const CACHE = "winassist-shell-v9";
const SHELL = ["./", "index.html", "style.css", "app.js", "settings.js", "control.js", "voice.js", "mic-worklet.js", "vendor/nacl-fast.min.js", "vendor/archivo.woff2", "vendor/wall.jpg", ...["mic", "up", "back", "stop", "check", "cross", "down", "right", "done", "failed", "denied"].map((i) => `icons/${i}.svg`), "icon-192.png"];
self.addEventListener("install", (e) => e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting())));
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  if (e.request.method !== "GET" || new URL(e.request.url).pathname === "/ws") return;
  e.respondWith(fetch(e.request).then((r) => { const copy = r.clone(); caches.open(CACHE).then((c) => c.put(e.request, copy)); return r; }).catch(() => caches.match(e.request)));
});
