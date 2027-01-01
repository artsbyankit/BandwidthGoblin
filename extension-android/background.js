"use strict";
// Hands a link to the BandwidthGoblin app. No network requests, no storage, no logging.
// The app opens bandwidthgoblin://add?url=<link>, and only for https://, http:// or magnet:? links.

function appLink(url) {
  if (typeof url !== "string") return null;
  url = url.trim();
  if (!/^(https?:\/\/|magnet:\?)/i.test(url) || url.length > 8192) return null;
  return "bandwidthgoblin://add?url=" + encodeURIComponent(url);
}

// Firefox only offers apps for a link opened in a real tab (it then asks "Open in
// BandwidthGoblin?"), so the tab is pointed at the app link; the page itself stays as it is.
async function handOff(tabId, url) {
  const link = appLink(url);
  if (!link || typeof tabId !== "number") return false;
  await browser.tabs.update(tabId, { url: link });
  return true;
}

// Sites where the user turned on "catch downloads": exactly the sites they granted, nothing kept elsewhere.
let registered = null;
let syncing = Promise.resolve();
// Runs one at a time: turning the switch fires both the popup's request and Firefox's
// permission event, and two overlapping runs could leave an extra registration behind.
function syncCatching() {
  syncing = syncing.then(doSync, doSync);
  return syncing;
}
// Open pages with the checker keep a line here, so a switch turned off reaches them at once.
const pages = new Set();
let lastHosts = null;
browser.runtime.onConnect.addListener((port) => {
  if (port.name !== "catch") return;
  pages.add(port);
  port.onDisconnect.addListener(() => pages.delete(port));
  // A page coming back (from the back/forward cache) learns at once whether its site is still on.
  if (lastHosts) { try { port.postMessage({ hosts: lastHosts }); } catch (_) {} }
});

async function doSync() {
  if (registered) { await registered.unregister().catch(() => {}); registered = null; }
  if (!browser.contentScripts) return;
  const { origins = [] } = await browser.permissions.getAll();
  // "*://example.com/*" → "example.com" (also "*" and "*.example.com" if given in Firefox's settings).
  const hosts = origins.map((o) => (/^[^:]+:\/\/([^/]+)\//.exec(o) || [])[1]).filter(Boolean);
  lastHosts = hosts;
  for (const port of pages) { try { port.postMessage({ hosts }); } catch (_) { pages.delete(port); } }
  if (!origins.length) return;
  registered = await browser.contentScripts.register({
    matches: origins,
    js: [{ file: "catch.js" }],
    runAt: "document_start",
    allFrames: true
  });
  // Pages already open on those sites (tabs Firefox reopened at start-up) loaded before this,
  // so they get the checker now. catch.js runs only once per page, so a repeat does nothing.
  const tabs = await browser.tabs.query({ url: origins }).catch(() => []);
  for (const tab of tabs) {
    browser.tabs.executeScript(tab.id, { file: "catch.js", allFrames: true, runAt: "document_start" }).catch(() => {});
  }
}

// A tap from catch.js counts only if its site is still on. If the switch was turned off while the
// page sat in the back/forward cache, the tap goes to Firefox's own download as if never caught.
async function fromCatch(sender, url) {
  let ok = false;
  try { ok = await browser.permissions.contains({ origins: [new URL(sender.url).origin + "/*"] }); } catch (_) {}
  if (ok) return handOff(sender.tab.id, url);
  if (/^https?:\/\//i.test(url)) return browser.tabs.update(sender.tab.id, { url });
}

browser.runtime.onMessage.addListener((msg, sender) => {
  if (!msg || typeof msg !== "object") return;
  if (msg.type === "send") return handOff(msg.tabId, msg.url);
  // From catch.js: only ever the tab the click happened in.
  if (msg.type === "download" && sender.tab) return fromCatch(sender, msg.url);
  if (msg.type === "sync") return syncCatching();
});

if (browser.permissions.onAdded) browser.permissions.onAdded.addListener(syncCatching);
if (browser.permissions.onRemoved) browser.permissions.onRemoved.addListener(syncCatching);
syncCatching();
