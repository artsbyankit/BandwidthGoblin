"use strict";
const $ = (id) => document.getElementById(id);

function sendable(url) { return /^(https?:\/\/|magnet:\?)/i.test(url || ""); }

async function main() {
  // activeTab: the extension sees this tab's address only because the user opened this menu.
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  const url = tab && tab.url;
  $("link").textContent = url || "No link here";

  if (sendable(url)) {
    $("send").disabled = false;
    $("send").onclick = async () => {
      await browser.runtime.sendMessage({ type: "send", tabId: tab.id, url });
      window.close();
    };
  } else {
    $("note").textContent = "Only web links (https, http) and magnet links can be sent.";
  }

  // Per-site download catching needs permissions.request (Firefox 120+ on Android).
  if (!/^https?:/i.test(url || "") || !browser.permissions.request || !browser.contentScripts) return;
  const host = new URL(url).hostname;
  const origins = ["*://" + host + "/*"];
  $("host").textContent = host;
  $("site").hidden = false;
  $("catch").checked = await browser.permissions.contains({ origins });
  $("catch").onchange = async (e) => {
    try {
      const ok = e.target.checked
        ? await browser.permissions.request({ origins })
        : await browser.permissions.remove({ origins });
      if (!ok) e.target.checked = !e.target.checked;
      await browser.runtime.sendMessage({ type: "sync" });
      // Turning it on: start catching on this page now, not only after a reload.
      if (e.target.checked && browser.tabs.executeScript) {
        await browser.tabs.executeScript(tab.id, { file: "catch.js", allFrames: true }).catch(() => {});
      }
    } catch (err) {
      e.target.checked = !e.target.checked;
      $("note").textContent = "Firefox didn't allow that here.";
    }
  };
}

main().catch(() => { $("note").textContent = "Couldn't read this page's link."; });
