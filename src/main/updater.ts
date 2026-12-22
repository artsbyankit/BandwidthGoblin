import { reportFailure } from './reporting'
import {
  app,
  dialog,
  Menu,
  shell,
  type BrowserWindow,
  type MenuItemConstructorOptions
} from 'electron'
import { autoUpdater } from 'electron-updater'
import { IpcChannels } from '../shared/ipc-channels'
import { DOWNLOAD_PAGE } from '../shared/links'
import type { UpdateState } from '../shared/types'
import { tMain } from './i18n'
import { loadSettings, saveSettings } from './settings'
import { reportProblem } from './problemReport'
import { autostart } from './autostart'

/** Updates are looked for every 4 months: at launch when that long has passed since the last check
 * that got an answer, and, for an app left running, a look every few hours at whether it has. */
const CHECK_EVERY_MS = 4 * 30 * 24 * 60 * 60_000
const LOOK_EVERY_MS = 6 * 60 * 60_000

/** A check that got an answer, remembered so the next waits 4 months. A failed one (offline)
 * isn't: it's tried again at the next look. */
function checked(): void {
  void saveSettings({ lastUpdateCheck: Date.now() }).catch(() => {})
}

function checkIfDue(): void {
  void loadSettings()
    .then((settings) => {
      const last = settings.lastUpdateCheck ?? 0
      // A time ahead of now is a clock that went back: check rather than wait for it.
      if (last > Date.now() || Date.now() - last >= CHECK_EVERY_MS) check()
    })
    .catch(() => {})
}

let state: UpdateState = { status: 'idle', autoUpdate: true }
let getWindow: () => BrowserWindow | null = () => null
/** A check the user asked for answers even when there's nothing new. */
let asked = false

export function updateState(): UpdateState {
  return state
}

function set(patch: Partial<UpdateState>): void {
  const before = state
  state = { ...state, ...patch }
  getWindow()?.webContents.send(IpcChannels.updateStateChanged, state)
  // Progress alone changes no menu item.
  if (state.status !== before.status || state.autoUpdate !== before.autoUpdate) setAppMenu()
}

function answer(message: string, detail?: string): void {
  if (!asked) return
  asked = false
  void dialog.showMessageBox({ message, detail })
}

/** The Beta app (npm run build:mac:beta) is the version being worked on, built for this Mac only
 * and installed beside the release: it's never published (the script builds with --dir and
 * --publish never; releases are built from electron-builder.yml as BandwidthGoblin). It never
 * updates itself, or the release would replace it. */
const BETA = app.getName().endsWith('Beta')

function check(byUser = false): void {
  if (BETA) {
    if (byUser)
      void dialog.showMessageBox({
        message: 'This is the Beta build',
        detail: "It doesn't update itself. Install a newer Beta build to update it."
      })
    return
  }
  const { status } = state
  // A failed install isn't retried on a timer: on an unsigned Mac it would fail again, after
  // downloading the whole update again.
  if (status === 'checking' || status === 'downloading' || status === 'ready') return
  if (status === 'error' && !byUser) return
  asked = byUser
  // A failure is reported by the 'error' event too. Unpackaged (dev, e2e), this does nothing.
  autoUpdater.checkForUpdates().catch(() => {})
}

function download(): void {
  set({ status: 'downloading', percent: 0 })
  autoUpdater.downloadUpdate().catch(() => {})
}

export function setAutoUpdate(on: boolean): void {
  autoUpdater.autoDownload = on
  set({ autoUpdate: on })
  saveSettings({ autoUpdate: on }).catch((error) => {
    reportFailure('preferences', error)
    console.error('[plexo] failed to save the automatic updates setting', error)
  })
  if (on && state.status === 'available') download()
}

/** The macOS app menu's update items. Windows and Linux windows show no menu bar, so Settings →
 * Updates offers the last two too, and the status bar's button the restart. */
function menuItems(): MenuItemConstructorOptions[] {
  const { status, version } = state
  const items: MenuItemConstructorOptions[] = []
  if (status === 'ready') {
    items.push({ label: tMain('updates.restartToUpdate', { version }), click: restartToUpdate })
  } else if (status === 'downloading') {
    items.push({ label: tMain('updates.downloading', { version }), enabled: false })
  } else if (status === 'available') {
    items.push({ label: tMain('updates.download', { version }), click: download })
  } else if (status === 'error') {
    items.push({
      label: tMain('updates.getFromWebsite', { version }),
      click: () => void shell.openExternal(DOWNLOAD_PAGE)
    })
  }
  items.push(
    {
      label: status === 'checking' ? tMain('updates.checking') : tMain('updates.check'),
      enabled: status === 'idle' || status === 'available' || status === 'error',
      click: () => check(true)
    },
    {
      label: tMain('updates.autoUpdate'),
      type: 'checkbox',
      checked: state.autoUpdate,
      click: (item) => setAutoUpdate(item.checked)
    }
  )
  return items
}

export function checkForUpdates(): void {
  check(true)
}

export function downloadUpdate(): void {
  if (state.status === 'available') download()
}

export function restartToUpdate(): void {
  // Silent, and opened again after: the installer's own pages were all answered the first time.
  if (state.status === 'ready') autoUpdater.quitAndInstall(true, true)
}

export function refreshUpdateMenus(): void {
  setAppMenu()
}

/** Electron's default macOS menu, with the update items under the app's name. */
function setAppMenu(): void {
  if (process.platform !== 'darwin') return
  Menu.setApplicationMenu(
    Menu.buildFromTemplate([
      {
        label: app.name,
        submenu: [
          { role: 'about' },
          { type: 'separator' },
          ...menuItems(),
          { type: 'separator' },
          { role: 'services' },
          { type: 'separator' },
          { role: 'hide' },
          { role: 'hideOthers' },
          { role: 'unhide' },
          { type: 'separator' },
          { role: 'quit' }
        ]
      },
      { role: 'fileMenu' },
      { role: 'editMenu' },
      { role: 'viewMenu' },
      { role: 'windowMenu' },
      {
        role: 'help',
        submenu: [{ label: tMain('help.reportProblem'), click: () => void reportProblem() }]
      }
    ])
  )
}

/** Checks GitHub Releases now and every few hours (see electron-builder.yml's publish), for the
 * release GitHub marks Latest. A downloaded update installs on restart, or on the next quit if
 * there isn't one. */
export function startUpdater(window: () => BrowserWindow | null, autoUpdate: boolean): void {
  getWindow = window
  state = { ...state, autoUpdate }
  autoUpdater.autoDownload = autoUpdate
  autostart.watchUpdates(autoUpdater)
  // On by default for an rc build, and then it only ever looks for newer rc tags: 1.0.0 would
  // never reach it. Off, every build follows Latest, whatever its version. A release marked
  // pre-release on GitHub is never Latest, so it reaches nobody.
  autoUpdater.allowPrerelease = false

  autoUpdater.on('checking-for-update', () => set({ status: 'checking' }))
  autoUpdater.on('update-not-available', () => {
    checked()
    set({ status: 'idle', version: undefined })
    answer(
      tMain('updates.upToDateTitle'),
      tMain('updates.upToDateDetail', { version: app.getVersion() })
    )
  })
  autoUpdater.on('update-available', ({ version }) => {
    // Not marked checked yet: if the download fails or the app closes first, the next start
    // checks again rather than waiting 4 months (see update-downloaded).
    asked = false
    set({ status: autoUpdater.autoDownload ? 'downloading' : 'available', version, percent: 0 })
  })
  autoUpdater.on('download-progress', ({ percent }) => {
    const whole = Math.floor(percent)
    if (whole !== state.percent) set({ status: 'downloading', percent: whole })
  })
  autoUpdater.on('update-downloaded', ({ version }) => {
    checked()
    set({ status: 'ready', version })
  })
  autoUpdater.on('error', (error) => {
    reportFailure('updater', error)
    console.error('[plexo] update failed', error)
    // Before an update is found (offline, GitHub down) there's nothing to show. After, the
    // website still has it — the way an unsigned Mac build, which can't install it, gets it.
    set({ status: state.version ? 'error' : 'idle' })
    answer(tMain('updates.checkFailedTitle'), tMain('updates.checkFailedDetail'))
  })

  setAppMenu()
  checkIfDue()
  setInterval(checkIfDue, LOOK_EVERY_MS)
}
