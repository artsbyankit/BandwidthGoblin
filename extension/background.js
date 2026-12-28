// The app listens on the first of these that is free (crates/bg-core/src/bridge.rs).
const PORTS = [19291, 19292, 19293]

async function appPort() {
  const answers = await Promise.all(
    PORTS.map(async (port) => {
      try {
        const reply = await fetch(`http://127.0.0.1:${port}/ping`, { signal: AbortSignal.timeout(1500) })
        return (await reply.json()).app === 'bandwidthgoblin-rust' ? port : null
      } catch {
        return null
      }
    })
  )
  return answers.find(Boolean)
}

// This computer and the home or office network, by address or by the usual names.
const INSIDE = /^(\[.*\]|[^.]+|.*\.(localhost|local|lan|internal|home\.arpa)|(0|10|127)(\.\d+){3}|(192\.168|169\.254|172\.(1[6-9]|2\d|3[01])|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7]))(\.\d+){2})$/

/** Whether a found file can be one of the page's own. The finder runs among the page's own
 * scripts, which can put anything in its answer: only what it would itself give is passed on. */
function fair(file, page) {
  try {
    const link = new URL(file.url)
    if (!/^https?:$/.test(link.protocol)) return false
    // Only a YouTube page is sent as itself, without a name.
    if (file.name === undefined) return /^((www|m|music)\.)?(youtube\.com|youtu\.be)$/.test(link.hostname)
    if (typeof file.name !== 'string' || !/\.(mp4|webm|mov|m4v|jpg|png|gif|webp)$/i.test(file.name)) return false
    return !INSIDE.test(link.hostname.replace(/\.$/, '')) || link.hostname === new URL(page).hostname
  } catch {
    return false
  }
}

/** What to tell the user about one click: [went well, words]. */
async function send(tabId, page) {
  const [found] = await chrome.scripting.executeScript({ target: { tabId }, world: 'MAIN', files: ['find.js'] })
  const { files: listed, missed = 0 } = found?.result || {}
  const files = (Array.isArray(listed) ? listed : []).filter((f) => fair(f, page)).slice(0, 50).map(({ url, name }) => ({ url, name }))
  if (!files.length && missed) return [false, 'This page gives no complete video file. If it isn’t playing yet, play it and click again.']
  if (!files.length) return [false, 'No video or picture found here. Open the post itself and try again.']
  const port = await appPort()
  if (!port) return [false, 'BandwidthGoblin didn’t answer. Open it, and allow links from your browser in Settings, Permissions.']
  const reply = await fetch(`http://127.0.0.1:${port}/add`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ files }),
    signal: AbortSignal.timeout(5000)
  })
  if (!reply.ok) return [false, 'BandwidthGoblin couldn’t take this one.']
  if (missed) return [false, `Sent ${files.length}, but ${missed} more hadn’t loaded. Play it, then click again.`]
  return [true, files.length > 1 ? `Sent ${files.length} files to BandwidthGoblin` : 'Sent to BandwidthGoblin']
}

function say(words) {
  document.getElementById('bandwidthgoblin-says')?.remove()
  const box = document.createElement('div')
  box.id = 'bandwidthgoblin-says'
  box.setAttribute('role', 'status')
  box.textContent = words
  box.style.cssText = 'position:fixed;top:16px;right:16px;z-index:2147483647;padding:10px 16px;border-radius:999px;background:#17191c;color:#fff;font:500 13px/1.4 system-ui,sans-serif;box-shadow:0 4px 16px rgba(0,0,0,.25)'
  document.documentElement.append(box)
  setTimeout(() => box.remove(), 4000)
}

async function clicked(tab) {
  const [ok, words] = await send(tab.id, tab.url).catch(() => [false, 'This page can’t be read.'])
  chrome.action.setBadgeBackgroundColor({ color: ok ? '#2f7d4f' : '#b3402e' })
  chrome.action.setBadgeText({ tabId: tab.id, text: ok ? '✓' : '!' })
  setTimeout(() => chrome.action.setBadgeText({ tabId: tab.id, text: '' }).catch(() => {}), 4000)
  await chrome.scripting.executeScript({ target: { tabId: tab.id }, func: say, args: [words] }).catch(() => {})
  return words
}

chrome.action.onClicked.addListener(clicked)

// ---- Downloads the browser starts, handed to the app ----

/** The switch in the button's right-click menu; on until it is turned off. */
const catching = async () => (await chrome.storage.local.get({ catch: true })).catch

chrome.runtime.onInstalled.addListener(async () => {
  await chrome.contextMenus.removeAll()
  chrome.contextMenus.create({ id: 'catch', type: 'checkbox', checked: await catching(), title: 'Send browser downloads to BandwidthGoblin', contexts: ['action'] })
  chrome.contextMenus.create({ id: 'link', title: 'Download with BandwidthGoblin', contexts: ['link'], targetUrlPatterns: ['http://*/*', 'https://*/*'] })
})

function badge(ok) {
  chrome.action.setBadgeBackgroundColor({ color: ok ? '#2f7d4f' : '#b3402e' })
  chrome.action.setBadgeText({ text: ok ? '✓' : '!' })
  setTimeout(() => chrome.action.setBadgeText({ text: '' }), 4000)
}

async function ask(port, path, body, wait) {
  const reply = await fetch(`http://127.0.0.1:${port}${path}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(wait)
  })
  return reply.ok ? reply.json() : null
}

chrome.contextMenus.onClicked.addListener(async (info) => {
  if (info.menuItemId === 'catch') return chrome.storage.local.set({ catch: info.checked })
  const port = await appPort()
  const answer = port && (await ask(port, '/add', { files: [{ url: info.linkUrl }] }, 5000).catch(() => null))
  badge(Boolean(answer?.started))
})

/** The app gets a download only after it has seen, by itself, the very same file behind the link.
 * What needs your sign-in, a form or the page's own memory fails that and stays in the browser. */
async function hand(item) {
  // Where the click led first: an address it was sent on to may work only once or for a short time.
  let url = item.url
  // Private windows, other extensions' downloads and torrent files are left alone.
  if (item.state !== 'in_progress' || item.incognito || item.byExtensionId || !/^https?:/.test(url) || [url, item.finalUrl || ''].some((u) => /\.torrent([?#]|$)/i.test(u))) return
  // Firefox also reports what is started again from its list; only what began just now counts.
  if (Date.now() - Date.parse(item.startTime) > 30000 || !(await catching())) return
  const port = await appPort()
  if (!port) return
  // Without a size there is no telling that it is the same file, and without a name the browser is
  // still asking where to save it. Both can come a moment later.
  for (let i = 0; i < 6 && !(item.totalBytes > 0 && item.filename); i++) {
    await new Promise((done) => setTimeout(done, 250))
    item = (await chrome.downloads.search({ id: item.id }))[0] ?? {}
    if (item.state !== 'in_progress') return
  }
  if (!(item.totalBytes > 0 && item.filename)) return
  // It waits while the app looks, so nothing comes in twice. Not in Firefox, where a pause ends the
  // connection: a file that is given out only once would be lost.
  const firefox = chrome.runtime.getURL('').startsWith('moz-')
  const paused = !firefox && await chrome.downloads.pause(item.id).then(() => true, () => false)
  // Noted, in case the browser ends this script before it is done (see `carryOn`).
  if (paused) await chrome.storage.session.set({ [`held-${item.id}`]: true })
  let taken = false
  try {
    const same = async (link) => (await ask(port, '/check', { url: link, size: item.totalBytes }, 9000))?.same
    if (!(await same(url))) {
      if (!item.finalUrl || item.finalUrl === url || !(await same(item.finalUrl))) return
      url = item.finalUrl
    }
    const [now] = await chrome.downloads.search({ id: item.id })
    // Finished or cancelled in the meantime: nothing left to take over.
    if (!now || now.state !== 'in_progress') return
    // What the browser warns about, or is still asking where to save, stays with the browser.
    if ((now.danger && !['safe', 'accepted'].includes(now.danger)) || !now.filename) return
    // The browser's name for it is the one the page gave.
    const name = now.filename?.split(/[\\/]/).pop() || undefined
    taken = Boolean((await ask(port, '/add', { files: [{ url, name }] }, 5000))?.started)
    if (!taken) return
    await chrome.downloads.cancel(item.id)
    await chrome.downloads.erase({ id: item.id })
    badge(true)
  } catch {
    // The app went away or took too long: the browser carries on.
  } finally {
    if (paused && !taken) await chrome.downloads.resume(item.id).catch(() => {})
    if (paused) await chrome.storage.session.remove(`held-${item.id}`)
  }
}

chrome.downloads.onCreated.addListener(hand)

/** Downloads that were waiting for the app when the browser ended this script go on. */
async function carryOn() {
  for (const key of Object.keys(await chrome.storage.session.get(null)).filter((k) => k.startsWith('held-'))) {
    await chrome.downloads.resume(Number(key.slice(5))).catch(() => {})
    await chrome.storage.session.remove(key)
  }
}
carryOn()
