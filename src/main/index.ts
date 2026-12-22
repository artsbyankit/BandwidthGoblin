// First: sizes Node's thread pool to this computer's cores before anything uses it
import './threadPool'
import { checkTorrentPiecesOffThread } from './workers/cpuPool'
import { electronApp, is, optimizer } from '@electron-toolkit/utils'
import {
  app,
  BrowserWindow,
  Menu,
  nativeImage,
  nativeTheme,
  Notification,
  shell,
  Tray
} from 'electron'
import { join } from 'path'
import iconDark from '../../resources/icon-dark.png?asset'
import iconLight from '../../resources/icon-light.png?asset'
// The same mark macOS tints for the menu bar; Electron picks up the @2x file next to it.
import trayIcon from '../../resources/trayTemplate.png?asset'
import { registerIpcHandlers } from './ipc/handlers'
import { keepsRunningForBrowser, startBridge } from './browserBridge'
import { acceptedLink, bringForward, linkFromArgs, offerLink, pendingLinks } from './openLinks'
import { autostart } from './autostart'
import {
  loadLanguage,
  loadSettings,
  loadThemeSource,
  migrateLegacyNetworkPreferences,
  sealProxyPasswords
} from './settings'
import { initMainI18n, tMain } from './i18n'
import { refreshUpdateMenus, startUpdater } from './updater'
import { testKnobs } from './testKnobs'
import type { AppSettings } from '../shared/types'
import type { DownloadManager } from './download/downloadManager'

import { observeExit, reportFailure, setReporting } from './reporting'
import { watchForProblems } from './problemReport'
import { windowControls } from '../shared/windowControls'

checkTorrentPiecesOffThread()

// In dev mode the app runs as the raw `electron` binary, which otherwise shows "Electron" in
// the Dock tooltip/menu bar — must be set before the app is ready. Packaged builds already get
// this from electron-builder's productName, but setting it here keeps dev and packaged in sync.
// The Beta build (npm run build:mac:beta) is packaged as "BandwidthGoblin Beta": it keeps that name,
// so it has its own settings and downloads folder and runs beside the release. Everything else,
// the packaged release included, is BandwidthGoblin (a packaged build would otherwise be named
// after package.json's lowercase "bandwidthgoblin", moving its settings folder on Linux).
const BETA = app.getName().endsWith('Beta')
app.setName(BETA ? 'BandwidthGoblin Beta' : 'BandwidthGoblin')

// Each e2e test runs against its own throwaway userData folder (downloads, manifests, settings).
if (testKnobs.userDataDir) app.setPath('userData', testKnobs.userDataDir)

// One Plexo at a time (per userData folder, so parallel e2e runs each have their own): a second
// launch — a magnet link clicked, a .torrent opened — hands its link to the first and exits.
if (!app.requestSingleInstanceLock()) app.exit(0)

// The graphics card draws the window everywhere: Chromium already does on macOS (Metal) and
// Windows (Direct3D, on NVIDIA, AMD and Intel alike), but on Linux it leaves page drawing on the
// processor unless told. Drivers it knows to be broken still fall back to software on their own.
if (process.platform === 'linux') {
  app.commandLine.appendSwitch('enable-gpu-rasterization')
  app.commandLine.appendSwitch('enable-zero-copy')
}

let mainWindow: BrowserWindow | null = null
let downloadManager: DownloadManager | null = null
let quitAfterSuspending = false
let tray: Tray | null = null
let isQuitting = false
let hasShownTrayNotification = false

function buildTrayMenu(): Menu {
  return Menu.buildFromTemplate([
    { label: tMain('tray.open'), click: () => bringForward(ensureWindow()) },
    { type: 'separator' },
    {
      label: tMain('tray.quit'),
      click: () => {
        isQuitting = true
        app.quit()
      }
    }
  ])
}

function refreshTrayMenu(): void {
  if (tray && !tray.isDestroyed()) tray.setContextMenu(buildTrayMenu())
}

function ensureTray(): Tray {
  if (tray && !tray.isDestroyed()) return tray
  const trayImage =
    process.platform === 'darwin'
      ? nativeImage.createFromPath(trayIcon)
      : nativeImage.createFromPath(appIcon()).resize({ width: 16, height: 16 })
  if (process.platform === 'darwin') trayImage.setTemplateImage(true)
  tray = new Tray(trayImage)
  tray.setToolTip('BandwidthGoblin')
  tray.on('click', () => bringForward(ensureWindow()))
  tray.on('double-click', () => bringForward(ensureWindow()))
  tray.setContextMenu(buildTrayMenu())
  return tray
}

/** The app icon for the system's look: a black cat on white in light mode, a white cat on black
 * in dark mode. */
function appIcon(): string {
  return nativeTheme.shouldUseDarkColors ? iconDark : iconLight
}

/** Keep the Dock icon (macOS) and the window icon (Windows, Linux) in step with the system's look. */
function applyAppIcon(): void {
  // The Beta keeps its own blueprint icon from its bundle
  if (process.platform === 'darwin' && !BETA)
    app.dock?.setIcon(nativeImage.createFromPath(appIcon()))
  else mainWindow?.setIcon(appIcon())
}

/** Only once the app is ready. */
function ensureWindow(): BrowserWindow {
  if (!mainWindow || mainWindow.isDestroyed()) createWindow()
  return mainWindow as BrowserWindow
}

/** A link the OS handed over goes to the window's link field (see openLinks.ts). */
function offer(candidate: string): void {
  const link = acceptedLink(candidate)
  if (!link) return
  // Before the app is ready the link waits; the window takes it once it opens.
  offerLink({ url: link }, app.isReady() ? ensureWindow() : null)
}

// A bandwidthgoblin:// link from the browser extension arrives here too, with no link in it.
app.on('second-instance', (_event, argv) => {
  const link = linkFromArgs(argv)
  if (link) return offer(link)
  bringForward(ensureWindow())
})
// macOS hands links over as events, and may do so before the app is ready.
app.on('open-url', (event, url) => {
  event.preventDefault()
  offer(url)
})
app.on('open-file', (event, path) => {
  event.preventDefault()
  offer(path)
})
// Windows and Linux put the first launch's link on its command line.
const launchLink = linkFromArgs(process.argv)
if (launchLink) offer(launchLink)

/** The Windows/Linux window controls, in the title bar's colors (main.css's --bg-secondary and
 * --text) for the theme in use, at its height. */
const CONTROLS = windowControls(process.platform, process.env)

function titleBarOverlay(): Electron.TitleBarOverlayOptions {
  const dark = nativeTheme.shouldUseDarkColors
  return {
    color: dark ? '#000000' : '#ffffff',
    symbolColor: dark ? '#f5f5f5' : '#111111',
    height: 44
  }
}

function shouldStartMinimized(settings: AppSettings): boolean {
  return autostart.shouldStartMinimized(
    settings,
    process.argv,
    Boolean(linkFromArgs(process.argv) || pendingLinks().length)
  )
}

function createWindow(startMinimized = false): void {
  mainWindow = new BrowserWindow({
    width: 1120,
    height: 720,
    minWidth: 720,
    // Room under the download screen's pinned block grid for a network row and a few of its rows.
    minHeight: 620,
    show: false,
    autoHideMenuBar: true,
    title: 'BandwidthGoblin',
    // Matches the renderer's dark-mode background so a live window resize
    // (which briefly exposes the raw window background) doesn't flash white.
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#1c1c1e' : '#ffffff',
    ...(process.platform !== 'darwin' ? { icon: appIcon() } : {}),
    // One title bar on every OS: the renderer's own strip (see TitleBar.tsx), with the OS's
    // window controls over it — macOS's traffic lights, or the minimize/maximize/close that
    // Windows and Linux draw over the strip's right end.
    // On a tiling window manager there are no buttons to draw: the window has no frame at all.
    titleBarStyle: 'hidden',
    ...(process.platform === 'darwin'
      ? // Center the 14px native buttons in the renderer’s 44px title bar (and the left panel's top).
        { trafficLightPosition: { x: 18, y: 15 } }
      : CONTROLS === 'none'
        ? { frame: false }
        : { titleBarOverlay: titleBarOverlay() }),
    webPreferences: {
      preload: join(__dirname, '../preload/index.js'),
      // A hidden e2e window would otherwise have its timers throttled.
      backgroundThrottling: !testKnobs.hideWindow
    }
  })

  mainWindow.webContents.on('preload-error', (_event, _path, error) =>
    reportFailure('preload', error)
  )

  mainWindow.on('ready-to-show', () => {
    if (startMinimized && pendingLinks().length === 0) {
      ensureTray()
      return
    }
    if (!testKnobs.hideWindow) mainWindow?.show()
  })

  mainWindow.on('session-end', () => {
    isQuitting = true
  })
  mainWindow.on('query-session-end', () => {
    isQuitting = true
  })

  mainWindow.on('close', (event) => {
    if (isQuitting || process.platform === 'darwin') return

    const activeCount = downloadManager?.activeDownloadCount() ?? 0
    const runsForBrowser = keepsRunningForBrowser()

    if (activeCount > 0 || runsForBrowser) {
      event.preventDefault()
      mainWindow?.hide()
      ensureTray()
      if (!hasShownTrayNotification && activeCount > 0) {
        hasShownTrayNotification = true
        if (!testKnobs.userDataDir && Notification.isSupported()) {
          new Notification({
            title: tMain('tray.stillDownloadingTitle'),
            body: tMain('tray.stillDownloadingBody')
          }).show()
        }
      }
    }
  })

  mainWindow.on('closed', () => {
    mainWindow = null
  })

  mainWindow.webContents.setWindowOpenHandler((details) => {
    // Only hand http(s) links to the OS shell — an arbitrary scheme (e.g. a custom protocol
    // handler) reaching shell.openExternal is a known Electron risk if this ever fires with
    // attacker- or server-influenced data.
    if (/^https?:/i.test(details.url)) void shell.openExternal(details.url)
    return { action: 'deny' }
  })

  // Electron shows no right-click menu of its own: give every text field Cut/Copy/Paste, and any
  // selected text Copy.
  mainWindow.webContents.on('context-menu', (_, { isEditable, selectionText, editFlags }) => {
    const template: Electron.MenuItemConstructorOptions[] = isEditable
      ? [
          { role: 'cut', enabled: editFlags.canCut },
          { role: 'copy', enabled: editFlags.canCopy },
          { role: 'paste', enabled: editFlags.canPaste },
          { type: 'separator' },
          { role: 'selectAll', enabled: editFlags.canSelectAll }
        ]
      : selectionText.trim()
        ? [{ role: 'copy' }]
        : []
    if (template.length) Menu.buildFromTemplate(template).popup()
  })

  if (is.dev && process.env['ELECTRON_RENDERER_URL']) {
    mainWindow.loadURL(process.env['ELECTRON_RENDERER_URL'])
  } else {
    mainWindow.loadFile(join(__dirname, '../renderer/index.html'))
  }
}

// Errors from here on are kept in memory for Report a problem (no log files are written).
watchForProblems()

app.whenReady().then(async () => {
  observeExit()
  await setReporting((await loadSettings()).v1ErrorReporting === true)
  // The same id as the installer's shortcut (electron-builder's appId), not Plexo's
  electronApp.setAppUserModelId(
    BETA ? 'com.artsbyankit.bandwidthgoblin.beta' : 'com.artsbyankit.bandwidthgoblin'
  )

  // A failed move keeps the old file, to retry next launch — it must never stop the window opening.
  await migrateLegacyNetworkPreferences().catch((error) => {
    reportFailure('preferences', error)
    console.error('[plexo] failed to migrate network-preferences.json', error)
  })
  // Proxy passwords an older version saved in the clear. Failing, they stay as they were, to be
  // sealed by the next save or launch.
  await sealProxyPasswords().catch((error) =>
    console.error('[plexo] failed to seal proxy passwords', error)
  )

  // The macOS About window (Plexo › About Plexo); its copyright comes from electron-builder.yml.
  app.setAboutPanelOptions({
    credits:
      'BandwidthGoblin combines two open-source projects, with full credit to their authors:\n' +
      'Plexo by Anmol Kapil (MIT) — github.com/anmolkapil/plexo · getplexo.app\n' +
      'yt-dlp by the yt-dlp contributors (Unlicense) — github.com/yt-dlp/yt-dlp\n' +
      'Videos are merged with FFmpeg — ffmpeg.org'
  })

  // Applied before the window is created so the initial background/icon already match —
  // the saved preference otherwise only takes effect on the next 'updated' event.
  nativeTheme.themeSource = await loadThemeSource()
  await initMainI18n(await loadLanguage())

  app.on('browser-window-created', (_, window) => {
    optimizer.watchWindowShortcuts(window)
  })

  downloadManager = registerIpcHandlers(
    () => mainWindow,
    () => {
      refreshTrayMenu()
      refreshUpdateMenus()
    }
  )
  void startBridge({
    manager: downloadManager,
    offer: (link) => offerLink(link, ensureWindow())
  }).catch((error) => {
    reportFailure('bridge', error)
    console.error('[plexo] browser bridge failed to start', error)
  })
  // Unlike magnet:, bandwidthgoblin:// is the app's own, so registering it takes nothing from another app. A
  // development build has no fixed path to register.
  // The Beta leaves bandwidthgoblin:// links to the release
  if (app.isPackaged && !BETA) app.setAsDefaultProtocolClient('bandwidthgoblin')

  nativeTheme.on('updated', () => {
    mainWindow?.setBackgroundColor(nativeTheme.shouldUseDarkColors ? '#1c1c1e' : '#ffffff')
    if (CONTROLS === 'right') mainWindow?.setTitleBarOverlay(titleBarOverlay())
    applyAppIcon()
  })

  const settings = await loadSettings()
  autostart.syncOnStartup(settings)
  const startMinimized = shouldStartMinimized(settings)
  createWindow(startMinimized)
  applyAppIcon()
  if (testKnobs.hideWindow) app.dock?.hide()
  startUpdater(() => mainWindow, settings.autoUpdate !== false)

  app.on('activate', function () {
    if (mainWindow && !mainWindow.isDestroyed()) {
      if (mainWindow.isMinimized()) mainWindow.restore()
      mainWindow.show()
      mainWindow.focus()
    } else if (BrowserWindow.getAllWindows().length === 0) {
      createWindow()
    }
  })
})

app.on('before-quit', (event) => {
  isQuitting = true
  if (quitAfterSuspending || !downloadManager) return

  event.preventDefault()

  // Guarantee the process exits even if suspending hangs
  const forceQuitTimeout = setTimeout(() => {
    app.exit(0)
  }, 3000)

  void downloadManager.suspendAll().finally(() => {
    clearTimeout(forceQuitTimeout)
    quitAfterSuspending = true
    app.exit(0)
  })
})

app.on('window-all-closed', () => {
  if (process.platform === 'darwin') return
  const activeCount = downloadManager?.activeDownloadCount() ?? 0
  if (!keepsRunningForBrowser() && activeCount === 0) return app.quit()
  ensureTray()
})
