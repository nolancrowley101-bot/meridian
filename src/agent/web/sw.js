"use strict";
/* Shows notifications from the computer. It stays on the phone when the computer's address has changed: every message
   brings the address of that moment, and a tap opens it with this phone's own key. */
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", e => e.waitUntil(self.clients.claim()));
self.addEventListener("push", e => e.waitUntil((async () => {
  let m; try { m = e.data.json(); } catch { m = { title: "Meridian", body: "Your computer has news for you.", to: "/" }; }
  await self.registration.showNotification(String(m.title), { body: String(m.body || ""), tag: String(m.tag || "meridian"), renotify: true, icon: "/icon-192.png", badge: "/icon-192.png", data: { url: String(m.url || ""), to: String(m.to || "/") } });
})()));
self.addEventListener("notificationclick", e => { e.notification.close(); e.waitUntil((async () => {
  const { url, to } = e.notification.data || {}, here = self.location.origin; let there = here; try { const u = new URL(url); if (u.protocol === "https:") there = u.origin; } catch {}
  if (there === here) { for (const c of await self.clients.matchAll({ type: "window" })) { try { await c.focus(); c.postMessage({ to }); return; } catch {} } return self.clients.openWindow("/#" + to); }
  let me = null; try { const r = await (await caches.open("me")).match("/me"); if (r) me = await r.json(); } catch {}
  return self.clients.openWindow(there + "/" + (me ? "#k=" + encodeURIComponent(btoa(JSON.stringify(me))) + to : "#" + to));
})()); });
