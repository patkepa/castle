const cache = "castle-cloud-shell-v3";
const shell = [
  "/",
  "/castle.css",
  "/castle.js",
  "/replica.js",
  "/manifest.webmanifest",
  "/castle-192.png",
  "/castle-512.png",
];
self.addEventListener("install", (event) =>
  event.waitUntil(caches.open(cache).then((store) => store.addAll(shell))),
);
self.addEventListener("activate", (event) =>
  event.waitUntil(
    caches
      .keys()
      .then((keys) =>
        Promise.all(
          keys
            .filter((k) => k.startsWith("castle-cloud-shell-") && k !== cache)
            .map((k) => caches.delete(k)),
        ),
      ),
  ),
);
self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (
    event.request.method === "GET" &&
    url.origin === location.origin &&
    shell.includes(url.pathname)
  ) {
    event.respondWith(
      caches.match(url.pathname).then((hit) => hit || fetch(event.request)),
    );
  }
});
