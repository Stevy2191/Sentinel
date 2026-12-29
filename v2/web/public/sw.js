// Sentinel has no service worker; this one only removes the one of Sentinel 1.
//
// Browsers that used Sentinel 1 at this address may still have its worker. It
// answers with files it saved back then, so the web app that asks which version
// the server has hears "another one" forever, and "Sentinel was updated" never
// goes away. A missing file does not remove a worker, so this must stay here,
// under this name. Browsers that never had the old one do not load it.

self.addEventListener('install', () => self.skipWaiting())

self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const names = await caches.keys()
      await Promise.all(names.map((name) => caches.delete(name)))
      await self.registration.unregister()
    })(),
  )
})
