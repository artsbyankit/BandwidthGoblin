import { TypeIcon } from '../components/KindIcons'
import { HEADING_ENTER_MS, RollText } from '../components/RollText'
import { SlidingUnderline } from '../components/SlidingUnderline'
import { shared } from '../utils/sharedMotion'
import { ThemeToggle } from '../components/ThemeToggle'
import { useArrives, useListShown } from '../hooks/useArrival'
import { Check, Plus } from 'lucide-react'
import { SettingsButton } from '../components/SettingsButton'
import { HeaderLine } from '../components/HeaderLine'
import { RollNumber } from '../components/RollNumber'
import { cn } from 'cn'
import { useEffect, useRef, useState } from 'react'
import { ACTION_META } from '../components/downloadActionMeta'
import { useDownloadActions } from '../components/downloadActionsContext'
import { useFormatSpeed } from '../hooks/useFormatSpeed'
import { useAppStore, type DownloadFilter } from '../store/useAppStore'
import { EmptyState } from './DownloadsScreen'
import { isFinished, rowAction, type DownloadItem } from '../utils/downloadActions'
import { downloadType, TYPE_COLOR, TYPE_LABEL } from '../utils/downloadType'
import {
  describeError,
  formatBytes,
  formatEta,
  formatPercent,
  formatWhen,
  sourceOf,
  wantedBytes
} from '../utils/format'
import { windowControls } from '../theme'

type Tab = 'all' | 'active' | 'done'

/** The tabs share Detailed's filter, so a layout switch keeps what's shown: Active is everything
 * not finished (in progress and needing attention), Done is Detailed's Finished. */
const TAB_OF: Record<DownloadFilter, Tab> = {
  all: 'all',
  progress: 'active',
  failed: 'active',
  finished: 'done'
}
const FILTER_OF: Record<Tab, DownloadFilter> = { all: 'all', active: 'progress', done: 'finished' }

const ORDER: Record<string, number> = { downloading: 0, queued: 1, paused: 2, error: 3 }

/**
 * The Simple layout's list, as in the design preview: a heading, three tabs, and every download
 * as a card with its percentage large at the right, a line saying what it is, and a bar in its
 * kind's colour. Everything else (selection, search, networks, the schedule) lives in Detailed.
 */
export function SimpleDownloads(): React.JSX.Element {
  useListShown()
  const downloadsById = useAppStore((store) => store.downloads)
  const history = useAppStore((store) => store.history)
  const openNewDownload = useAppStore((store) => store.openNewDownload)
  const filter = useAppStore((store) => store.downloadFilter)
  const setFilter = useAppStore((store) => store.setDownloadFilter)
  const tab = TAB_OF[filter]
  const setTab = (next: Tab): void => {
    // Keep Detailed's "Needs attention" when it's what Active is already showing
    if (next !== tab) setFilter(FILTER_OF[next])
  }
  const tabRefs = useRef<Partial<Record<Tab, HTMLButtonElement | null>>>({})
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const interval = setInterval(() => setNow(Date.now()), 30_000)
    return () => clearInterval(interval)
  }, [])

  const running = Object.values(downloadsById)
    .filter((d) => d.status !== 'cancelled' && d.status !== 'completed')
    .sort((a, b) => (ORDER[a.status] ?? 9) - (ORDER[b.status] ?? 9))
  const done: DownloadItem[] = [
    ...Object.values(downloadsById).filter((d) => d.status === 'completed'),
    ...history.filter((h) => !downloadsById[h.id])
  ]
  const shown: DownloadItem[] =
    tab === 'active' ? running : tab === 'done' ? done : [...running, ...done]
  const tabs: [Tab, string, number][] = [
    ['all', 'All', running.length + done.length],
    ['active', 'Active', running.length],
    ['done', 'Done', done.length]
  ]
  // Arrow keys move between the tabs (and choose), as tabs do
  const onTabKey = (event: React.KeyboardEvent): void => {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
    if (!step) return
    event.preventDefault()
    const index = tabs.findIndex(([value]) => value === tab)
    const next = tabs[(index + step + tabs.length) % tabs.length][0]
    setTab(next)
    tabRefs.current[next]?.focus()
  }

  return (
    <div className="flex h-full flex-col bg-background">
      <header
        className={cn(
          // The same box as Detailed's header (height, inset, hairline's room), so nothing below
          // it moves on a layout switch
          'relative flex h-[45px] shrink-0 items-center gap-6 border-b-[0.5px] border-transparent px-3 @[640px]:px-5 [-webkit-app-region:drag] [&_button]:[-webkit-app-region:no-drag]',
          // The window buttons sit over the top right only once the title bar goes (at 900px)
          windowControls === 'right' && 'min-[900px]:pr-[150px]!'
        )}
      >
        {/* Simple has no line under its bar: Detailed's retracts into the right edge */}
        <HeaderLine shown={false} />
        <h1 className="text-[22px] leading-none font-medium tracking-[-0.02em]">
          {/* Rolls in from nothing once Detailed's heading has faded away at its own size; its
              own layer, so it isn't crossfaded or resized (main.css) */}
          <span className="vt-shared" style={shared('list-heading-simple')}>
            <RollText id="list-heading" text="Downloads" enter={HEADING_ENTER_MS} />
          </span>
        </h1>
        {/* Simple's alone: on the way to Detailed the tabs roll up and away one after another,
            softening into a blur, and roll back in from below (main.css) */}
        <div
          style={shared('simple-tabs')}
          className="vt-shared relative isolate ml-auto flex items-center text-[15px] tracking-[-0.01em]"
          role="tablist"
          aria-label="Show"
          onKeyDown={onTabKey}
        >
          {tabs.map(([value, label, count], i) => (
            <button
              key={value}
              style={shared(`simple-tab-${i}`)}
              type="button"
              role="tab"
              id={`simple-tab-${value}`}
              ref={(node) => {
                tabRefs.current[value] = node
              }}
              aria-selected={tab === value}
              aria-controls="simple-downloads-panel"
              tabIndex={tab === value ? 0 : -1}
              onClick={() => setTab(value)}
              className={cn(
                // As the Simple / Detailed switch: the chosen one sharp on its pill, the others
                // soft and blurred
                'vt-shared h-8 rounded-full px-3 transition-[color,opacity,filter] duration-300',
                tab === value
                  ? 'text-foreground'
                  : 'text-muted-foreground opacity-80 blur-[1px] hover:opacity-100 hover:blur-none focus-visible:opacity-100 focus-visible:blur-none'
              )}
            >
              {label}
              <span className="sr-only">, </span>
              <sup className="ml-0.5 text-[9px]">
                <RollNumber value={String(count)} />
              </sup>
            </button>
          ))}
          <SlidingUnderline pill />
        </div>
        <button
          type="button"
          aria-label="New download"
          onClick={() => openNewDownload()}
          className="vt-shared flex h-8 shrink-0 items-center gap-1 rounded-full bg-foreground px-4 text-[13px] font-medium text-background hover:opacity-90"
          style={shared('new-download')}
        >
          {/* Just the + when the list is narrow, as in Detailed, so the pill keeps its size on
              a layout switch */}
          <Plus aria-hidden className="size-4 @[780px]:hidden" />
          <span className="hidden @[780px]:inline">New download</span>
        </button>
        {/* Theme and Settings sit together, as on every other screen */}
        <div className="-ml-3 flex items-center gap-3">
          <ThemeToggle />
          <SettingsButton />
        </div>
      </header>
      <div
        id="simple-downloads-panel"
        role="tabpanel"
        aria-labelledby={`simple-tab-${tab}`}
        className="min-h-0 flex-1 overflow-y-auto px-5 pb-5"
      >
        {shown.length === 0 ? (
          tab === 'all' ? (
            // The same empty state as Detailed, in the same place
            <EmptyState diagram={false} goblin />
          ) : (
            <div role="status" className="flex flex-col items-center gap-2 px-5 py-16 text-center">
              <p className="text-[16px] font-semibold">
                {tab === 'done' ? 'Nothing devoured yet' : 'Nothing on the fire right now'}
              </p>
            </div>
          )
        ) : (
          <div className="flex flex-col gap-2.5">
            {shown.map((item) => (
              <Card key={item.id} item={item} now={now} />
            ))}
          </div>
        )}
      </div>
    </div>
  )
}

/** As Detailed's rows, so a card hovers the same in both layouts; the whole card opens it. */
const CARD_HOVER =
  'transition-[background-color,box-shadow] hover:bg-secondary/60 focus-within:bg-secondary/60 dark:hover:bg-white/[0.09] dark:focus-within:bg-white/[0.09]'

function Card({ item, now }: { item: DownloadItem; now: number }): React.JSX.Element {
  const setView = useAppStore((store) => store.setView)
  const { perform } = useDownloadActions()
  const formatSpeed = useFormatSpeed()
  const type = downloadType(item)
  const finished = isFinished(item) || item.status === 'completed'
  const wanted = wantedBytes(item)
  const percent = formatPercent(item.bytesDownloaded, wanted)
  const actionId = rowAction(item)
  const action = actionId ? ACTION_META[actionId] : null
  const open = (): void => setView({ name: 'download', id: item.id })
  const arrives = useArrives()

  const kind = (
    <span className="inline-flex items-center gap-[5px]">
      <TypeIcon type={type} color={TYPE_COLOR[type][0]} className="size-3" />
      {TYPE_LABEL[type]}
    </span>
  )

  if (finished) {
    const missing = isFinished(item) && item.missing
    return (
      <div
        onClick={open}
        className={cn(
          'goblin-card flex items-center gap-3 px-3.5 py-3',
          CARD_HOVER,
          arrives && 'goblin-arrive'
        )}
      >
        <span className="grid size-6 shrink-0 place-items-center rounded-full bg-secondary text-foreground">
          <Check className="size-3.5" strokeWidth={2.4} />
        </span>
        <button type="button" onClick={open} className="no-press min-w-0 flex-1 text-left">
          <div className="truncate text-[13.5px] font-medium">{item.fileName}</div>
          <div className="mt-0.5 truncate text-[11.5px] text-muted-foreground">
            {kind} · {formatBytes(wanted || item.bytesDownloaded)} ·{' '}
            {missing ? 'moved or deleted' : formatWhen(item.completedAt ?? now, now)}
          </div>
        </button>
        {!missing && (
          <button
            type="button"
            aria-label={`Show ${item.fileName} in folder`}
            onClick={(event) => {
              event.stopPropagation()
              void perform('reveal', [item])
            }}
            className="h-7 shrink-0 rounded-full border border-border px-3 text-[12px] text-muted-foreground hover:text-foreground"
          >
            Show
          </button>
        )}
      </div>
    )
  }

  const download = item
  const error = download.status === 'error'
  const moving = download.status === 'downloading'
  const meta =
    download.kind === 'torrent'
      ? `${download.peers.length} peers`
      : download.kind === 'http'
        ? sourceOf(download.url)
        : null
  const what = error
    ? describeError(download.error ?? 'Something went wrong')
    : download.status === 'queued'
      ? 'Queued'
      : download.status === 'paused'
        ? 'Paused'
        : meta
  const sizes =
    wanted > 0
      ? `${formatBytes(download.bytesDownloaded)} of ${formatBytes(wanted)}`
      : formatBytes(download.bytesDownloaded)
  const left =
    moving && download.timeLeftSeconds !== undefined
      ? `${formatEta(download.timeLeftSeconds)} left`
      : moving
        ? formatSpeed(download.speedBytesPerSec)
        : null
  const showBar = download.bytesDownloaded > 0 && !error

  return (
    <div
      onClick={open}
      className={cn(
        'group/card goblin-card goblin-card-lift px-3.5 py-3',
        CARD_HOVER,
        arrives && 'goblin-arrive'
      )}
    >
      <div className="flex items-start gap-3">
        <button type="button" onClick={open} className="no-press min-w-0 flex-1 text-left">
          <div className="truncate pt-1 text-[13.5px] font-medium">{download.fileName}</div>
          <div className="mt-1 truncate text-[11.5px] text-muted-foreground">
            {kind}
            {what && (
              <>
                {' · '}
                <span className={error ? 'text-[var(--color-danger)]' : undefined}>{what}</span>
              </>
            )}
          </div>
        </button>
        {action && !moving ? (
          <button
            type="button"
            aria-label={`${action.label} ${download.fileName}`}
            onClick={(event) => {
              event.stopPropagation()
              void perform(actionId!, [download])
            }}
            className="mt-1 h-7 shrink-0 rounded-full border border-border px-3 text-[12px] text-muted-foreground hover:text-foreground"
          >
            {action.label}
          </button>
        ) : (
          <div
            className={cn(
              'shrink-0 text-[26px] leading-none font-light tracking-[-0.03em] tabular-nums',
              !moving && 'text-muted-foreground/60'
            )}
          >
            <RollNumber value={String(wanted > 0 ? percent : 0)} />
            <small className="ml-0.5 text-[12px] tracking-normal text-muted-foreground">%</small>
          </div>
        )}
      </div>
      {showBar && (
        <>
          <div
            className={cn(
              'mt-3 h-[3px] overflow-hidden rounded-full bg-muted',
              !moving && 'opacity-40'
            )}
          >
            <div
              className="h-full rounded-full transition-transform duration-1000 ease-linear will-change-transform"
              style={{
                transform: `translateX(${Math.min(100, wanted > 0 ? (download.bytesDownloaded / wanted) * 100 : 0) - 100}%)`,
                background: `linear-gradient(90deg, ${TYPE_COLOR[type][1]}, ${TYPE_COLOR[type][0]})`
              }}
            />
          </div>
          <div className="mt-2 flex justify-between text-[11px] text-muted-foreground tabular-nums">
            <span>
              <RollNumber value={sizes} />
            </span>
            {left && (
              <span>
                <RollNumber value={left} />
              </span>
            )}
          </div>
        </>
      )}
    </div>
  )
}
