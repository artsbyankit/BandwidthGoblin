import type { DownloadState, DownloadUnitState } from '@shared/types'
import { Cable, Folder, ListMinus, Network, Smartphone, Wifi, X } from 'lucide-react'
import { cn } from 'cn'
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useDownloadActions } from '../downloadActionsContext'
import { Switch } from '../ui/switch'
import { useNetworkVisuals } from '../../hooks/useNetworkVisuals'
import { useFormatSpeed } from '../../hooks/useFormatSpeed'
import { useAppStore } from '../../store/useAppStore'
import { useLayout } from '../../store/useLayout'
import { downloadType, TYPE_COLOR, TYPE_LABEL, type DownloadType } from '../../utils/downloadType'
import {
  dirnameOf,
  formatBytes,
  formatEta,
  formatPercent,
  sourceOf,
  toDisplayPath,
  wantedBytes,
  averageSpeed
} from '../../utils/format'
import { Pet, type PetSituation } from './Pet'
import { Brand, LayoutSwitch } from '../TitleBar'
import './hero.css'

/** "48.2 MB/s" as its number and its unit, so the number can be big and the unit small. */
function splitSpeed(text: string): [string, string] {
  const at = text.lastIndexOf(' ')
  return at < 0 ? [text, ''] : [text.slice(0, at), text.slice(at + 1)]
}

/**
 * The left side of the downloads screen: what's going on right now, at a glance. Its glow takes
 * the colour of what's downloading (several kinds: a slow rainbow), turns grey while paused and
 * a muted red on a link problem. Simple shows the speed and the pet to pause everything;
 * Detailed shows the focused download's chart, networks and chunk map.
 */
export function HeroPanel(): React.JSX.Element {
  const downloadsById = useAppStore((store) => store.downloads)
  const historyCount = useAppStore((store) => store.history.length)
  const historyLoaded = useAppStore((store) => store.historyLoaded)
  const layout = useLayout((store) => store.layout)
  const setView = useAppStore((store) => store.setView)
  const openNewDownload = useAppStore((store) => store.openNewDownload)
  const { perform } = useDownloadActions()
  const formatSpeed = useFormatSpeed()

  const all = Object.values(downloadsById).filter((d) => d.status !== 'cancelled')
  const by = (status: DownloadState['status']): DownloadState[] =>
    all.filter((d) => d.status === status)
  const downloading = by('downloading')
  const queued = by('queued')
  const paused = by('paused')
  const failed = by('error')
  const completed = by('completed')
  const active = [...downloading, ...queued, ...paused, ...failed]

  const situation: PetSituation =
    active.length === 0
      ? 'empty'
      : downloading.length > 0 || queued.length > 0
        ? ''
        : failed.length > 0
          ? 'error'
          : 'paused'

  const types = [...new Set((downloading.length ? downloading : active).map(downloadType))]
  const glow = types.length === 1 ? TYPE_COLOR[types[0]] : TYPE_COLOR.other
  // On a link problem the failed one is in front, so the panel and the red glow agree
  const focused =
    situation === 'error' ? failed[0] : (downloading[0] ?? paused[0] ?? failed[0] ?? queued[0])
  const speed = downloading.reduce((sum, d) => sum + d.speedBytesPerSec, 0)
  const timeLeft = Math.max(0, ...downloading.map((d) => d.timeLeftSeconds ?? 0))

  const status =
    situation === 'empty'
      ? 'Nothing downloading'
      : situation === 'paused'
        ? `Paused · ${paused.length} ${paused.length === 1 ? 'file' : 'files'}`
        : situation === 'error'
          ? `${failed.length} ${failed.length === 1 ? 'download needs' : 'downloads need'} attention`
          : downloading.length > 0
            ? `Downloading ${downloading.length} ${downloading.length === 1 ? 'file' : 'files'}`
            : 'Waiting for a turn'

  const petLabel =
    situation === 'empty'
      ? 'Add a download'
      : situation === 'paused'
        ? 'Resume all'
        : situation === 'error'
          ? 'See what went wrong'
          : 'Pause all'
  const onPet = (): void => {
    if (situation === 'empty') openNewDownload()
    else if (situation === 'paused') void perform('resume', paused)
    else if (situation === 'error') setView({ name: 'download', id: failed[0].id })
    else void perform('pause', [...downloading, ...queued])
  }

  // Detailed: the cat pauses or resumes the download in front, and looks the way it is
  const detailed = layout === 'detailed' && situation !== 'empty' ? focused : undefined
  const running = detailed?.status === 'downloading' || detailed?.status === 'queued'
  const detailedSituation: PetSituation = running
    ? ''
    : detailed?.status === 'error'
      ? 'error'
      : 'paused'
  const actionLabel = detailed ? (running ? 'Pause' : 'Resume') : petLabel
  const onAction = (): void => {
    if (detailed) void perform(running ? 'pause' : 'resume', [detailed])
    else onPet()
  }

  return (
    <aside
      aria-label="Now downloading"
      className={cn('hero @container', types.length > 1 && situation === '' && 'hero-rainbow')}
      data-situation={situation}
      // Whether Simple and Detailed show different things here (TitleBar's switchTo reads it)
      data-focus={focused ? '' : undefined}
      style={{ '--g1': glow[0], '--g2': glow[1] } as React.CSSProperties}
    >
      <div className="hero-glow" aria-hidden="true" />
      {/* The window's top, as in the preview: macOS's buttons, the cat and the name, the switch */}
      <div className={cn('hero-bar', `controls-${window.plexo.windowControls}`)}>
        <Brand />
        <LayoutSwitch />
      </div>
      <div className="hero-scroll">
        {situation === 'empty' ? (
          <div className="hero-top">
            <div className="hero-status">Nothing downloading</div>
            <div className="hero-ready">Ready</div>
          </div>
        ) : layout === 'simple' || !focused ? (
          <SimpleView
            status={status}
            // Nothing moving: a word, not "0 B/s"
            still={
              downloading.length > 0
                ? null
                : situation === 'paused'
                  ? 'Paused'
                  : situation === 'error'
                    ? 'Stuck'
                    : 'Waiting'
            }
            speed={formatSpeed(speed)}
            timeLeft={downloading.length > 0 && timeLeft > 0 ? formatEta(timeLeft) : null}
            downloads={downloading}
            activeCount={downloading.length}
            totalCount={active.length}
          />
        ) : (
          <DetailedView download={focused} />
        )}
      </div>
      {/* The cat is always there, as in the preview: asleep with nothing to do. One cat for both
          layouts, the same size in the same place, so the switch never shows two of it; Detailed
          only adds the folder and cancel buttons on either side. */}
      <div className="hero-actions">
        <div className="flex flex-col items-center gap-2.5">
          <div className="flex items-center justify-center gap-4">
            {detailed && (
              <button
                type="button"
                className="hero-round"
                aria-label="Show in folder"
                title="Show in folder"
                onClick={() => void perform('reveal', [detailed])}
              >
                <Folder className="size-4" />
              </button>
            )}
            <Pet
              label={actionLabel}
              situation={detailed ? detailedSituation : situation}
              finishedCount={historyCount + completed.length}
              historyLoaded={historyLoaded}
              size="lg"
              ears
              onPress={onAction}
            />
            {detailed && (
              <HoldButton
                label="Hold to cancel"
                onTap={() => void perform('cancel', [detailed])}
                onDone={() => void perform('cancel', [detailed], true)}
              >
                <X className="size-4" />
              </HoldButton>
            )}
          </div>
          <span className="hero-pet-label text-[13px] font-medium text-white">{actionLabel}</span>
        </div>
      </div>
    </aside>
  )
}

function SimpleView({
  status,
  still,
  speed,
  timeLeft,
  downloads,
  activeCount,
  totalCount
}: {
  status: string
  still: string | null
  speed: string
  timeLeft: string | null
  downloads: DownloadState[]
  activeCount: number
  totalCount: number
}): React.JSX.Element {
  const formatSpeed = useFormatSpeed()
  const networkVisual = useNetworkVisuals()
  const [number, unit] = splitSpeed(speed)
  // Each network's speed across everything downloading, fastest first
  const nets = new Map<string, { name: string; speed: number; kind: string }>()
  for (const d of downloads)
    for (const n of d.networks) {
      if (!n.enabled) continue
      const entry = nets.get(n.id) ?? {
        name: networkVisual(n.id, n.kind, n.label).name,
        speed: 0,
        kind: n.kind
      }
      entry.speed += n.speedBytesPerSec
      nets.set(n.id, entry)
    }
  const top = [...nets.values()].sort((a, b) => b.speed - a.speed).slice(0, 2)

  return (
    <div className="hero-top">
      {/* No vt-title: a different line from Detailed's file name, so it fades, not morphs */}
      <div className="hero-status">{status}</div>
      {still ? (
        <div className="hero-ready">{still}</div>
      ) : (
        <div className="hero-speed vt-speed">
          <span className="sr-only">Speed </span>
          {number}
          <small>{unit}</small>
        </div>
      )}
      {timeLeft && <div className="hero-sub">About {timeLeft} left</div>}
      <div className="hero-stats vt-card">
        {top.map((net) => (
          <div key={net.name}>
            <NetIcon kind={net.kind} />
            <b>{formatSpeed(net.speed)}</b>
            <span>{net.name}</span>
          </div>
        ))}
        <div>
          <ListMinus aria-hidden="true" className="hero-stat-icon" strokeWidth={1.4} />
          <b>
            {activeCount} of {totalCount}
          </b>
          <span>Downloads</span>
        </div>
      </div>
    </div>
  )
}

function DetailedView({ download }: { download: DownloadState }): React.JSX.Element {
  const setView = useAppStore((store) => store.setView)
  const formatSpeed = useFormatSpeed()
  const networkVisual = useNetworkVisuals()
  const type: DownloadType = downloadType(download)
  const wanted = wantedBytes(download)
  const [number, unit] = splitSpeed(formatSpeed(download.speedBytesPerSec))
  const total = download.networks.reduce((sum, n) => sum + n.speedBytesPerSec, 0) || 1
  const units: DownloadUnitState[] | undefined =
    download.kind === 'torrent'
      ? download.pieces
      : download.kind === 'telegram'
        ? download.blocks
        : download.blocks
  const streams =
    download.kind === 'torrent'
      ? `${download.peers.length} peers`
      : download.kind === 'telegram'
        ? `${download.readers.length} connections`
        : `${download.streams.length} streams`
  const homeDir = useAppStore((store) => store.homeDir)
  const folder = toDisplayPath(dirnameOf(download.destinationPath), homeDir)
  // Nothing moving: a word, as in Simple, not a giant "0 B/s"
  const still =
    download.status === 'downloading'
      ? null
      : download.status === 'paused'
        ? 'Paused'
        : download.status === 'error'
          ? 'Stuck'
          : 'Waiting'
  // The same average and peak as the download's own page (DownloadingScreen)
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (still) return
    const interval = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(interval)
  }, [still])

  return (
    <div className="hero-top">
      {/* Its name opens its own page */}
      <button
        type="button"
        className="hero-file vt-title"
        title={download.fileName}
        onClick={() => setView({ name: 'download', id: download.id })}
      >
        {download.fileName}
      </button>
      <div className="hero-status">
        {still && `${still} · `}
        {TYPE_LABEL[type]} · {sourceOf(download.url)}
      </div>
      {still ? (
        <div className="hero-ready">{still}</div>
      ) : (
        <div className="hero-speed hero-speed-md vt-speed">
          <span className="sr-only">Speed </span>
          {number}
          <small>{unit}</small>
        </div>
      )}
      <div className="hero-sub">
        {wanted > 0 && <b>{formatPercent(download.bytesDownloaded, wanted)}%</b>}
        <span>
          {wanted > 0
            ? `${formatBytes(download.bytesDownloaded)} of ${formatBytes(wanted)}`
            : formatBytes(download.bytesDownloaded)}
        </span>
        {download.timeLeftSeconds !== undefined && download.status === 'downloading' && (
          <span>{formatEta(download.timeLeftSeconds)} left</span>
        )}
      </div>
      <SpeedChart
        download={download}
        average={averageSpeed(download, now)}
        peak={download.peakSpeedBytesPerSec}
      />
      <div className="hero-nets vt-card">
        {download.networks.map((n) => {
          const visual = networkVisual(n.id, n.kind, n.label)
          return (
            <div key={n.id} className={cn('hero-net', !n.enabled && 'off')}>
              <i />
              <span className="truncate">{visual.name}</span>
              <span className="tabular-nums">
                {n.enabled ? formatSpeed(n.speedBytesPerSec) : 'Off'}
              </span>
              <span className="hero-share">
                {n.enabled ? `${Math.round((n.speedBytesPerSec / total) * 100)}%` : '—'}
              </span>
              <Switch
                aria-label={`Use ${visual.name} for ${download.fileName}`}
                checked={n.enabled}
                onCheckedChange={(on) =>
                  void window.plexo.setDownloadNetwork(download.id, n.id, on)
                }
              />
            </div>
          )
        })}
      </div>
      {units && units.length > 0 && (
        <div className="quiet-group mt-4">
          <div className="hero-caption quiet truncate" title={folder}>
            {streams} · Saving to {folder}
          </div>
          <ChunkMap units={units} />
        </div>
      )}
    </div>
  )
}

const HOLD_MS = 1100
/** Let go sooner than this and it was a tap: it asks instead, as the page's Cancel does */
const TAP_MS = 220

/** A button you hold down to confirm: a ring fills around it; let go early and it drains away.
 * A tap (or a screen reader's click) asks with the confirm dialog instead, like DetailHeader's
 * HoldToConfirm. */
function HoldButton({
  label,
  onTap,
  onDone,
  children
}: {
  label: string
  onTap: () => void
  onDone: () => void
  children: React.ReactNode
}): React.JSX.Element {
  const ref = useRef<HTMLButtonElement>(null)
  const percent = useRef<HTMLSpanElement>(null)
  const frame = useRef(0)
  const began = useRef<number | null>(null)
  const keyAt = useRef(0)
  const paint = (t: number): void => {
    ref.current?.style.setProperty('--hold', String(t))
    if (percent.current) percent.current.textContent = `${Math.round(t * 100)}%`
  }
  /** Stops the hold; how long it was held, or Infinity if it wasn't */
  const stop = (): number => {
    const held = began.current === null ? Infinity : performance.now() - began.current
    cancelAnimationFrame(frame.current)
    began.current = null
    ref.current?.removeAttribute('data-holding')
    paint(0)
    return held
  }
  const release = (): void => {
    if (stop() < TAP_MS) onTap()
  }
  const start = (): void => {
    // Already held (a key and the mouse at once): one hold, never two
    if (began.current !== null) return
    const at = performance.now()
    began.current = at
    ref.current?.setAttribute('data-holding', '')
    const tick = (now: number): void => {
      if (began.current !== at) return
      const t = Math.max(0, Math.min(1, (now - at) / HOLD_MS))
      paint(t)
      if (t < 1) frame.current = requestAnimationFrame(tick)
      else {
        stop()
        onDone()
      }
    }
    frame.current = requestAnimationFrame(tick)
  }
  useEffect(() => () => cancelAnimationFrame(frame.current), [])
  const isHoldKey = (key: string): boolean => key === 'Enter' || key === ' '
  return (
    <button
      ref={ref}
      type="button"
      className="hero-round hero-hold"
      aria-label={label}
      title={label}
      onPointerDown={(e) => {
        if (e.button === 0) start()
      }}
      onPointerUp={release}
      onPointerLeave={() => void stop()}
      onPointerCancel={() => void stop()}
      onBlur={() => void stop()}
      onKeyDown={(e) => {
        if (isHoldKey(e.key)) {
          e.preventDefault()
          if (!e.repeat) start()
        }
      }}
      onKeyUp={(e) => {
        if (!isHoldKey(e.key)) return
        e.preventDefault()
        keyAt.current = performance.now()
        release()
      }}
      onClick={(e) => {
        // A click with no press behind it: a screen reader, Voice Control or switch access
        if (e.detail === 0 && began.current === null && performance.now() - keyAt.current > 100)
          onTap()
      }}
    >
      {children}
      {/* 0 to 100% under the button while it's held */}
      <span ref={percent} aria-hidden className="hero-hold-pct">
        0%
      </span>
    </button>
  )
}

/** The last minute of speed as a smooth line in the download's colour, fading out on the left;
 * it ends exactly at a dot that is the speed now. */
/** The preview's speed line: smooth, fading in from the left, a dot where it is now. Its colour is
 * --g1 from wherever it sits. Average and peak can come from the caller, who may know better. */
export function SpeedChart({
  download,
  average: knownAverage,
  peak: knownPeak
}: {
  download: DownloadState
  average?: number
  peak?: number
}): React.JSX.Element | null {
  const series = Object.values(download.speedHistory ?? {})
  const length = Math.max(0, ...series.map((s) => s.length))
  if (length < 2) return null
  const values = Array.from({ length }, (_, i) =>
    series.reduce((sum, s) => sum + (s[i] ?? 0), 0)
  ).slice(-40)
  const peak = Math.max(...values, 1)
  const average = values.reduce((a, b) => a + b, 0) / values.length
  const W = 328
  const H = 84
  // Inset by the dot's radius on both sides, so the line ends flush with the labels
  const INSET = 4
  const points = values.map((v, i) => [
    INSET + (i / (values.length - 1)) * (W - 2 * INSET),
    10 + (1 - v / (peak * 1.1)) * (H - 22)
  ])
  let line = `M${points[0][0]} ${points[0][1]}`
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[Math.max(0, i - 1)]
    const p1 = points[i]
    const p2 = points[i + 1]
    const p3 = points[Math.min(points.length - 1, i + 2)]
    line += ` C${p1[0] + (p2[0] - p0[0]) / 6} ${p1[1] + (p2[1] - p0[1]) / 6} ${p2[0] - (p3[0] - p1[0]) / 6} ${p2[1] - (p3[1] - p1[1]) / 6} ${p2[0]} ${p2[1]}`
  }
  const end = points[points.length - 1]
  const shownAverage = knownAverage ?? average
  return (
    <ChartSvg
      line={line}
      end={end}
      width={W}
      height={H}
      average={shownAverage}
      // The peak is never below the average it sits beside
      peak={Math.max(knownPeak ?? peak, shownAverage)}
    />
  )
}

function ChartSvg({
  line,
  end,
  width,
  height,
  average,
  peak
}: {
  line: string
  end: number[]
  width: number
  height: number
  average: number
  peak: number
}): React.JSX.Element {
  const formatSpeed = useFormatSpeed()
  const fade = useId()
  return (
    <div className="hero-chart">
      <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <linearGradient id={fade} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stopColor="var(--g1)" stopOpacity="0.38" />
            <stop offset="0.6" stopColor="var(--g1)" stopOpacity="0.08" />
            <stop offset="1" stopColor="var(--g1)" stopOpacity="0" />
          </linearGradient>
        </defs>
        <path d={`${line} L${end[0]} ${height} L4 ${height} Z`} fill={`url(#${fade})`} />
        <path
          d={line}
          fill="none"
          stroke="var(--g1)"
          strokeWidth="2"
          vectorEffect="non-scaling-stroke"
        />
      </svg>
      <i
        className="hero-dot"
        style={{ left: `${(end[0] / width) * 100}%`, top: `${(end[1] / height) * 100}%` }}
      />
      <div className="hero-chart-labels">
        <span>
          Average <b>{formatSpeed(average)}</b>
        </span>
        <span>
          Peak <b>{formatSpeed(peak)}</b>
        </span>
      </div>
    </div>
  )
}

const COLUMNS = 22
const ROWS = 4
const MAX_CELLS = COLUMNS * 16

/** The download's chunks as Plexo-style tiles: empty ones a hairline outline, ones downloading
 * filling left to right, done ones solid. Thousands of blocks are grouped into at most a few
 * hundred tiles. Exactly four whole rows show, and the map moves up one row at a time to keep
 * the work in the second row. */
function ChunkMap({ units }: { units: DownloadUnitState[] }): React.JSX.Element {
  const cells = useMemo(() => {
    const per = Math.max(1, Math.ceil(units.length / MAX_CELLS))
    const out: { fill: number; active: boolean }[] = []
    for (let i = 0; i < units.length; i += per) {
      let got = 0
      let size = 0
      let active = false
      for (const u of units.slice(i, i + per)) {
        const length =
          u.rangeEnd === null ? Math.max(u.bytesDownloaded, 1) : u.rangeEnd - u.rangeStart + 1
        size += length
        got += u.status === 'completed' || u.status === 'skipped' ? length : u.bytesDownloaded
        if (u.status === 'downloading') active = true
      }
      out.push({ fill: size ? Math.min(1, got / size) : 0, active })
    }
    return out
  }, [units])

  const win = useRef<HTMLDivElement>(null)
  const grid = useRef<HTMLDivElement>(null)
  const [stride, setStride] = useState(0)
  const [tile, setTile] = useState(0)
  // Measured exactly (tiles are fractional pixels), so the fourth row is never cut off
  useLayoutEffect(() => {
    const el = grid.current!
    const measure = (): void => {
      const first = el.children[0] as HTMLElement | undefined
      const below = el.children[COLUMNS] as HTMLElement | undefined
      if (!first) return
      const t = first.getBoundingClientRect().height
      setTile(t)
      setStride(
        below ? below.getBoundingClientRect().top - first.getBoundingClientRect().top : t + 3
      )
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [cells.length])

  const firstWork = cells.findIndex((c) => c.fill < 1)
  const row = firstWork < 0 ? 0 : Math.floor(firstWork / COLUMNS)
  const rows = Math.ceil(cells.length / COLUMNS)
  const top = Math.max(0, Math.min(row - 1, rows - ROWS))

  return (
    <div
      ref={win}
      className="hero-chunks-win quiet"
      style={{ height: stride ? Math.ceil((ROWS - 1) * stride + tile) + 1 : undefined }}
    >
      <div
        ref={grid}
        className="hero-chunks"
        style={{ transform: `translateY(${-Math.round(top * stride)}px)` }}
      >
        {cells.map((cell, i) => (
          <i key={i} className={cell.fill >= 1 ? 'done' : undefined}>
            {cell.fill > 0 && cell.fill < 1 && <b style={{ transform: `scaleX(${cell.fill})` }} />}
          </i>
        ))}
      </div>
    </div>
  )
}

/** The kind of connection, drawn thin above its speed */
function NetIcon({ kind }: { kind: string }): React.JSX.Element {
  const Icon =
    kind === 'wifi' ? Wifi : kind === 'usb' ? Smartphone : kind === 'ethernet' ? Cable : Network
  return <Icon aria-hidden="true" className="hero-stat-icon" strokeWidth={1.4} />
}
