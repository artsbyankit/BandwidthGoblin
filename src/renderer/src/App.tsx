import type { DownloadState, FinishedDownload } from '@shared/types'
import { DownloadActionsProvider } from './components/DownloadActionsProvider'
import { WelcomeDialog } from './components/ReportingPreference'
import { LimitsDialog } from './components/LimitsDialog'
import { NetworkBindingDialog } from './components/NetworkBindingDialog'
import { NewDownloadDialog } from './components/NewDownloadDialog'
import { StatusBar } from './components/StatusBar'
import { TelegramDialog } from './components/TelegramDialog'
import { TitleBar } from './components/TitleBar'
import { TooltipProvider } from './components/ui/tooltip'
import { useDownloadEvents } from './hooks/useDownloadEvents'
import { useNetworkEvents } from './hooks/useNetworks'
import {
  useNewDownloadShortcuts,
  useOpenedLinks,
  useSettingsShortcuts
} from './hooks/useOpenedLinks'
import { CompleteScreen } from './screens/CompleteScreen'
import { DownloadingScreen } from './screens/DownloadingScreen'
import { DownloadsScreen } from './screens/DownloadsScreen'
import { HeroPanel } from './components/hero/HeroPanel'
import { SimpleDownloadPage } from './screens/SimpleDownloadPage'
import { SimpleDownloads } from './screens/SimpleDownloads'
import { useLayout } from './store/useLayout'
import { ErrorScreen } from './screens/ErrorScreen'
import { useAppStore } from './store/useAppStore'

function assertNever(status: never): never {
  throw new Error(`Unhandled download status: ${String(status)}`)
}

/** One screen per download.status — a switch with an assertNever default so a new
 * DownloadStatus value is a compile error here instead of silently falling into whichever branch
 * happened to be last. */
function renderDownload(
  download: DownloadState | FinishedDownload,
  simple: boolean
): React.JSX.Element {
  if ('unitsWritten' in download)
    return simple ? (
      <SimpleDownloadPage download={download} />
    ) : (
      <CompleteScreen download={download} />
    )
  switch (download.status) {
    case 'queued':
    case 'downloading':
    case 'paused':
      return simple ? (
        <SimpleDownloadPage download={download} />
      ) : (
        <DownloadingScreen download={download} />
      )
    case 'completed':
      return simple ? (
        <SimpleDownloadPage download={download} />
      ) : (
        <CompleteScreen download={download} />
      )
    case 'error':
    case 'cancelled':
      return <ErrorScreen download={download} />
    default:
      return assertNever(download.status)
  }
}

/** The download shown, or the list. Only this re-renders on a progress update — App, the title
 * bar, the status bar and the dialogs around it don't. */
function useShown(): DownloadState | FinishedDownload | null {
  // Just the one shown: an update to any other download leaves this selector's result alone.
  const shown = useAppStore((store) => {
    const { view } = store
    if (view.name !== 'download') return null
    // A download that's gone (removed, deleted) leaves the list showing.
    return store.downloads[view.id] ?? store.history.find((entry) => entry.id === view.id) ?? null
  })
  const cancelled = shown && !('unitsWritten' in shown) && shown.status === 'cancelled'
  return shown && !cancelled ? shown : null
}

function CurrentScreen(): React.JSX.Element {
  const shown = useShown()
  const layout = useLayout((store) => store.layout)
  // A new screen eases in: a download's page from the right, the list back from the left
  const screen = shown ? `download:${shown.id}` : 'list'
  if (shown)
    return (
      <div key={screen} className="goblin-screen-in h-full">
        {renderDownload(shown, layout === 'simple')}
      </div>
    )
  // The list, as in the design preview: the left panel the window's full height (it carries the
  // window buttons, the name and the layout switch), the list beside it. Too narrow for both,
  // the panel goes and an ordinary title bar comes back.
  return (
    <div className="flex h-full min-h-0 overflow-hidden">
      <HeroPanel />
      <div key={screen} className="goblin-screen-back @container flex min-w-0 flex-1 flex-col">
        <TitleBar className="min-[900px]:hidden" />
        <div className="min-h-0 flex-1">
          {layout === 'simple' ? <SimpleDownloads /> : <DownloadsScreen />}
        </div>
        {/* Empty in Simple, so switching rolls the free-space note in and back out */}
        <StatusBar />
      </div>
    </div>
  )
}

function OnScreens({
  children,
  detailedOnly
}: {
  children: React.ReactNode
  detailedOnly?: boolean
}): React.JSX.Element | null {
  const layout = useLayout((store) => store.layout)
  const shown = useShown()
  if (detailedOnly && layout !== 'detailed') return null
  return shown ? <>{children}</> : null
}

function SettingsModal(): React.JSX.Element {
  const open = useAppStore((store) => store.settingsOpen)
  const page = useAppStore((store) => store.settingsPage)
  const showSchedule = useAppStore((store) => store.settingsShowSchedule)
  const setPage = useAppStore((store) => store.setSettingsPage)
  const close = useAppStore((store) => store.closeSettings)

  return (
    <LimitsDialog
      open={open}
      showSchedule={showSchedule}
      onOpenChange={(next) => !next && close()}
      page={page}
      onPageChange={setPage}
    />
  )
}

function AppDialogs(): React.JSX.Element {
  useOpenedLinks()
  useNewDownloadShortcuts()
  useSettingsShortcuts()
  return (
    <>
      <NewDownloadDialog />
      <TelegramDialog />
      <NetworkBindingDialog />
      <SettingsModal />
    </>
  )
}

/** The window's edges and corners stay free for resizing. The top bars are drag areas, and one
 * reaching an edge takes the pointer before the window's resize handle can. Drag areas are
 * applied in page order, so these come last, where they win. */
function ResizeEdges(): React.JSX.Element {
  const free = 'fixed z-[100] [-webkit-app-region:no-drag]'
  return (
    <div aria-hidden>
      <div className={`${free} inset-x-0 top-0 h-1.5`} />
      <div className={`${free} top-0 left-0 h-12 w-1.5`} />
      <div className={`${free} top-0 right-0 h-12 w-1.5`} />
      {/* The corners, for a diagonal resize */}
      <div className={`${free} top-0 left-0 size-4`} />
      <div className={`${free} top-0 right-0 size-4`} />
      <div className={`${free} bottom-0 left-0 size-4`} />
      <div className={`${free} right-0 bottom-0 size-4`} />
    </div>
  )
}

function App(): React.JSX.Element {
  useDownloadEvents()
  useNetworkEvents()
  const needsWelcome = useAppStore((store) => store.v1ErrorReporting === undefined)

  return (
    <TooltipProvider>
      <DownloadActionsProvider>
        <div className="flex h-full flex-col">
          <OnScreens>
            <TitleBar settings />
          </OnScreens>
          {/* Clipped: a screen easing in sideways never makes the window scroll */}
          <div className="min-h-0 flex-1 overflow-hidden">
            <CurrentScreen />
          </div>
          {/* Free space: a faint note in Detailed; Simple keeps it empty, so it rolls in and out */}
          <OnScreens>
            <StatusBar />
          </OnScreens>
          {needsWelcome ? <WelcomeDialog /> : <AppDialogs />}
          <ResizeEdges />
        </div>
      </DownloadActionsProvider>
    </TooltipProvider>
  )
}

export default App
