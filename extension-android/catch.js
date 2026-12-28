"use strict";
// Runs only on sites where the user turned on "catch downloads". It looks at nothing
// until a link is tapped, and then only at that link.
(() => {
  // Already here (added again when the switch is turned back on): just switch it on.
  if (window.__bgCatch) { window.__bgCatch.on = true; window.__bgCatch.connect(); return; }
  const state = window.__bgCatch = { on: true, connect };

  // The extension says which sites are still on, so turning the switch off works on pages
  // that are already open, without a reload. A page put in the back/forward cache loses that
  // line, so it stops catching until it's shown again and hears back.
  let port = null;
  function connect() {
    if (port) return;
    try {
      port = browser.runtime.connect({ name: "catch" });
      port.onMessage.addListener((m) => {
        if (m && Array.isArray(m.hosts)) state.on = hostAllowed(location.hostname, m.hosts);
      });
      port.onDisconnect.addListener(() => { port = null; state.on = false; });
    } catch (_) { port = null; }
  }
  connect();
  window.addEventListener("pageshow", (e) => { if (e.persisted) connect(); });

  function hostAllowed(host, hosts) {
    return hosts.some((h) => h === "*" || h === host || (h.startsWith("*.") && (host === h.slice(2) || host.endsWith(h.slice(1)))));
  }

  const FILE = /\.(zip|rar|7z|tar|gz|tgz|xz|bz2|zst|iso|img|dmg|apk|apks|xapk|exe|msi|deb|rpm|appimage|pkg|mp4|mkv|webm|mov|avi|m4v|ts|mp3|flac|wav|m4a|ogg|opus|aac|pdf|epub|cbz|torrent|bin|dat)$/i;

  function isDownload(a) {
    let u;
    try { u = new URL(a.href); } catch (_) { return false; }
    if (u.protocol !== "https:" && u.protocol !== "http:") return false;
    let path = u.pathname;
    try { path = decodeURIComponent(path); } catch (_) {}
    return a.hasAttribute("download") || FILE.test(path);
  }

  document.addEventListener("click", (e) => {
    // Only real taps: a page calling a.click() itself can't raise the app prompt.
    if (!e.isTrusted || !state.on || e.defaultPrevented || e.button !== 0) return;
    const a = e.target instanceof Element && e.target.closest("a[href]");
    if (!a || !isDownload(a)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    browser.runtime.sendMessage({ type: "download", url: a.href });
  }, true);
})();
