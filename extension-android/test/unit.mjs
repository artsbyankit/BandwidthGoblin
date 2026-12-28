// Unit tests for the link logic. Run: node test/unit.mjs (from extension/firefox).
// No dependencies; loads the extension's own scripts with stand-ins for the browser.
import { readFileSync } from "node:fs";
import vm from "node:vm";
import assert from "node:assert/strict";

const dir = new URL("..", import.meta.url);
const read = (f) => readFileSync(new URL(f, dir), "utf8");
let failed = 0;
const test = (name, fn) => { try { fn(); console.log("ok  ", name); } catch (e) { failed++; console.log("FAIL", name, "\n     ", e.message); } };

// background.js
const updates = [];
const bg = {
  origins: [], granted: [], active: new Set(), injected: [],
  browser: {
    tabs: {
      update: async (id, p) => { updates.push([id, p.url]); },
      query: async (q) => [{ id: 1, url: "https://a.org/x" }].filter(() => q.url.length),
      executeScript: async (id, o) => { bg.injected.push([id, o.file]); },
    },
    permissions: { getAll: async () => ({ origins: bg.origins }), contains: async (q) => bg.granted.includes(q.origins[0]), onAdded: { addListener() {} }, onRemoved: { addListener() {} } },
    contentScripts: { register: async (o) => { await new Promise((r) => setTimeout(r, 5)); const reg = { o, unregister: async () => { bg.active.delete(reg); } }; bg.active.add(reg); return reg; } },
    runtime: { onMessage: { addListener(fn) { bg.listener = fn; } }, onConnect: { addListener(fn) { bg.connect = fn; } } },
  },
  encodeURIComponent, URL,
};
vm.createContext(bg);
vm.runInContext(read("background.js"), bg);
const appLink = (u) => vm.runInContext("appLink", bg)(u);

test("https link", () => assert.equal(appLink("https://www.youtube.com/watch?v=a&t=1"), "bandwidthgoblin://add?url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3Da%26t%3D1"));
test("http link", () => assert.equal(appLink("http://x.org/f.zip"), "bandwidthgoblin://add?url=http%3A%2F%2Fx.org%2Ff.zip"));
test("magnet link", () => assert.equal(appLink("magnet:?xt=urn:btih:abc&dn=a b"), "bandwidthgoblin://add?url=magnet%3A%3Fxt%3Durn%3Abtih%3Aabc%26dn%3Da%20b"));
test("upper-case scheme", () => assert.ok(appLink("HTTPS://X.ORG/")));
test("spaces trimmed", () => assert.equal(appLink("  https://x.org/  "), "bandwidthgoblin://add?url=https%3A%2F%2Fx.org%2F"));
test("unicode and # survive", () => {
  const u = "https://x.org/ä ö.mp4?q=1#frag";
  assert.equal(decodeURIComponent(appLink(u).split("url=")[1]), u);
});
test("only one parameter, nothing else", () => assert.equal(appLink("https://x.org/?a=1&b=2").split("?").length, 2));
for (const bad of ["about:blank", "moz-extension://x/popup.html", "file:///sdcard/a", "javascript:alert(1)", "data:text/plain,hi", "ftp://x.org/a", "magnet:xt=nope", "", null, undefined, 42, "https://x.org/" + "a".repeat(9000)])
  test("refuses " + String(bad).slice(0, 30), () => assert.equal(appLink(bad), null));

await (async () => {
  updates.length = 0; bg.granted = ["https://x.org/*"];
  await bg.listener({ type: "send", tabId: 7, url: "https://x.org/a.zip" }, {});
  await bg.listener({ type: "download", url: "https://x.org/b.zip" }, { tab: { id: 9 }, url: "https://x.org/p" });
  await bg.listener({ type: "download", url: "https://x.org/c.zip" }, {});        // no tab: ignored
  await bg.listener({ type: "send", tabId: 7, url: "javascript:alert(1)" }, {});  // refused
  await bg.listener({ type: "other" }, {});
  test("hand-offs go only where they should", () => assert.deepEqual(updates, [
    [7, "bandwidthgoblin://add?url=https%3A%2F%2Fx.org%2Fa.zip"],
    [9, "bandwidthgoblin://add?url=https%3A%2F%2Fx.org%2Fb.zip"],
  ]));
  bg.granted = [];
})();

// Per-site catching: registration follows the granted sites, even when runs overlap.
await (async () => {
  const sync = vm.runInContext("syncCatching", bg);
  await sync();
  test("nothing registered with no sites", () => assert.equal(bg.active.size, 0));
  bg.origins = ["*://a.org/*"];
  await Promise.all([sync(), sync(), sync()]);
  test("one registration after overlapping runs", () => assert.equal(bg.active.size, 1));
  test("registered for exactly the granted sites", () => assert.deepEqual([...bg.active][0].o.matches, ["*://a.org/*"]));
  test("pages already open get the checker", () => assert.deepEqual(bg.injected.at(-1), [1, "catch.js"]));
  const got = [];
  const port = { name: "catch", postMessage: (m) => got.push(m.hosts), onDisconnect: { addListener() {} } };
  bg.connect(port);
  bg.origins = ["*://a.org/*", "*://*.b.org/*", "*://*/*"];
  await sync();
  test("open pages told the sites still on", () => assert.deepEqual(got.at(-1), ["a.org", "*.b.org", "*"]));
  bg.origins = [];
  await Promise.all([sync(), sync()]);
  test("turned off: nothing left registered", () => assert.equal(bg.active.size, 0));
  test("turned off: open pages told", () => assert.deepEqual(got.at(-1), []));
  bg.origins = ["*://a.org/*"];
  await sync();
  const got2 = [];
  bg.connect({ name: "catch", postMessage: (m) => got2.push(m.hosts), onDisconnect: { addListener() {} } });
  test("page coming back hears at once which sites are on", () => assert.deepEqual(got2, [["a.org"]]));
  bg.granted = ["https://a.org/*"];
  updates.length = 0;
  await bg.listener({ type: "download", url: "https://a.org/f.zip" }, { tab: { id: 4 }, url: "https://a.org/page" });
  test("tap on a site still on goes to the app", () => assert.deepEqual(updates, [[4, "bandwidthgoblin://add?url=https%3A%2F%2Fa.org%2Ff.zip"]]));
  bg.granted = [];
  updates.length = 0;
  await bg.listener({ type: "download", url: "https://a.org/f.zip" }, { tab: { id: 4 }, url: "https://a.org/page" });
  test("tap on a site turned off goes to Firefox's own download", () => assert.deepEqual(updates, [[4, "https://a.org/f.zip"]]));
})();

// catch.js: which taps count as downloads
let onClick;
const ctx = {
  window: { addEventListener: (t, fn) => { if (t === "pageshow") ctx.onShow = fn; } }, URL, decodeURIComponent, location: { hostname: "x.org" },
  Element: class {},
  document: { addEventListener: (t, fn) => { if (t === "click") onClick = fn; } },
  browser: { runtime: { sendMessage: (m) => sent.push(m.url), connect: () => { ctx.connects = (ctx.connects || 0) + 1; return { onMessage: { addListener(fn) { ctx.fromBg = fn; } }, onDisconnect: { addListener(fn) { ctx.drop = fn; } } }; } } },
};
const sent = [];
vm.createContext(ctx);
vm.runInContext(read("catch.js"), ctx);
function tap(href, { download = false, button = 0, prevented = false, trusted = true } = {}) {
  const a = Object.assign(new ctx.Element(), { href, hasAttribute: (n) => n === "download" && download });
  a.closest = () => a;
  let stopped = false;
  onClick({ target: a, button, isTrusted: trusted, defaultPrevented: prevented, preventDefault() { stopped = true; }, stopImmediatePropagation() {} });
  return stopped;
}
for (const u of ["https://x.org/a.zip", "https://x.org/A.MP4", "http://x.org/dl/file.apk?token=1", "https://x.org/My%20Film.mkv", "https://x.org/f.torrent", "https://x.org/1Mb.dat", "https://x.org/100%.zip"])
  test("catches " + u, () => assert.equal(tap(u), true));
test("catches download attribute", () => assert.equal(tap("https://x.org/get?id=1", { download: true }), true));
for (const u of ["https://x.org/", "https://x.org/page.html", "https://x.org/zip", "https://x.org/a.zip/more", "magnet:?xt=urn:btih:a", "blob:https://x.org/1", "data:application/zip,xx", "mailto:a@b.c"])
  test("leaves alone " + u, () => assert.equal(tap(u), false));
test("ignores long-press / other buttons", () => assert.equal(tap("https://x.org/a.zip", { button: 1 }), false));
test("ignores taps the page already handled", () => assert.equal(tap("https://x.org/a.zip", { prevented: true }), false));
test("switched off on an open page: lets the tap through", () => { ctx.fromBg({ hosts: ["other.org"] }); assert.equal(tap("https://x.org/a.zip"), false); });
test("added again after switching on: catches again", () => { vm.runInContext(read("catch.js"), ctx); assert.equal(tap("https://x.org/a.zip"), true); });
test("still on: keeps catching", () => { ctx.fromBg({ hosts: ["x.org"] }); assert.equal(tap("https://x.org/a.zip"), true); });
test("subdomain rule *.x.org covers x.org", () => { ctx.fromBg({ hosts: ["*.x.org"] }); assert.equal(tap("https://x.org/a.zip"), true); });
test("all-sites rule", () => { ctx.fromBg({ hosts: ["*"] }); assert.equal(tap("https://x.org/a.zip"), true); });
test("look-alike host doesn't count", () => { ctx.location.hostname = "evilx.org"; ctx.fromBg({ hosts: ["x.org", "*.x.org"] }); const r = tap("https://x.org/a.zip"); ctx.location.hostname = "x.org"; ctx.fromBg({ hosts: ["x.org"] }); assert.equal(r, false); });
test("ignores clicks made by page script", () => assert.equal(tap("https://x.org/a.zip", { trusted: false }), false));
test("put in the back/forward cache: stops catching", () => { ctx.drop(); assert.equal(tap("https://x.org/a.zip"), false); });
test("shown again: reconnects and catches if still on", () => { const n = ctx.connects; ctx.onShow({ persisted: true }); ctx.fromBg({ hosts: ["x.org"] }); assert.equal(ctx.connects, n + 1); assert.equal(tap("https://x.org/a.zip"), true); });
test("shown again after switching off: stays off", () => { ctx.drop(); ctx.onShow({ persisted: true }); ctx.fromBg({ hosts: [] }); assert.equal(tap("https://x.org/a.zip"), false); ctx.fromBg({ hosts: ["x.org"] }); });
test("runs once even if injected twice", () => { const before = onClick; vm.runInContext(read("catch.js"), ctx); assert.equal(onClick, before); });

console.log(failed ? `\n${failed} failed` : "\nall passed");
process.exit(failed ? 1 : 0);
