import { NetworkIcon } from '../KindIcons'
import type { DownloadState, DownloadUnitState } from '@shared/types'
import { drawFps, useMotionOff } from '../../store/useMotion'
import { frameLimiter } from '../../utils/performance'
import { Folder, ListMinus, Pause, Play, Plus, X } from 'lucide-react'
import { cn } from 'cn'
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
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
import { RollNumber } from '../RollNumber'
import { RollText } from '../RollText'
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

  // Simple talks like the goblin; Detailed speaks plainly
  const goblin = layout === 'simple'
  const status =
    situation === 'empty'
      ? goblin
        ? 'Nothing to chew on'
        : 'Nothing downloading'
      : situation === 'paused'
        ? `Paused · ${paused.length} ${paused.length === 1 ? 'file' : 'files'}`
        : situation === 'error'
          ? goblin
            ? `${failed.length} ${failed.length === 1 ? 'download' : 'downloads'} choked`
            : `${failed.length} ${failed.length === 1 ? 'download needs' : 'downloads need'} attention`
          : downloading.length > 0
            ? `${goblin ? 'Devouring' : 'Downloading'} ${downloading.length} ${downloading.length === 1 ? 'file' : 'files'}`
            : goblin
              ? 'Lining up the next bite'
              : 'Waiting for a turn'

  const petLabel =
    situation === 'empty'
      ? goblin
        ? 'Feed me a link'
        : 'Add a download'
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
  // With motion and effects off, the pet is a plain button: no face, moods or glow
  const motionOff = useMotionOff()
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
            {/* Rolls like the brand and the format hint when Simple and Detailed swap words */}
            <div className="hero-status">
              <RollText key={status} id="hero-status" text={status} />
            </div>
            <div className="hero-ready">
              <RollText
                key={goblin ? 'Hungry' : 'Ready'}
                id="hero-ready"
                text={goblin ? 'Hungry' : 'Ready'}
              />
            </div>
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
                    ? goblin
                      ? 'Choked'
                      : 'Stuck'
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
            {motionOff ? (
              <PlainAction
                label={actionLabel}
                situation={detailed ? detailedSituation : situation}
                onPress={onAction}
              />
            ) : (
              <Pet
                label={actionLabel}
                situation={detailed ? detailedSituation : situation}
                finishedCount={historyCount + completed.length}
                historyLoaded={historyLoaded}
                size="lg"
                ears
                onPress={onAction}
              />
            )}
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
      {/* No vt-title: a different line from Detailed's file name, so it fades, not morphs. It
          rolls when it changes ("Downloading 2 files" -> "Downloading 3 files") */}
      <div className="hero-status">
        <RollText key={status} id="hero-status" text={status} />
      </div>
      {still ? (
        <div className="hero-ready">
          <RollText key={still} id="hero-still" text={still} />
        </div>
      ) : (
        <div className="hero-speed vt-speed">
          <span className="sr-only">Speed </span>
          <RollNumber value={number} />
          <small>{unit}</small>
        </div>
      )}
      {timeLeft && (
        <div className="hero-sub goblin-blur-in">
          {/* One piece, so the line's gap doesn't split it */}
          <span>
            About <RollNumber value={timeLeft} /> left
          </span>
        </div>
      )}
      <div className="hero-stats vt-card">
        {top.map((net) => (
          <div key={net.name}>
            <NetIcon kind={net.kind} label={net.name} />
            <b>
              <RollNumber value={formatSpeed(net.speed)} />
            </b>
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
        : `${download.streams.length} ${download.streams.length === 1 ? 'stream' : 'streams'}`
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
        <div className="hero-ready">
          <RollText key={still} id="hero-still" text={still} />
        </div>
      ) : (
        <div className="hero-speed hero-speed-md vt-speed">
          <span className="sr-only">Speed </span>
          <RollNumber value={number} />
          <small>{unit}</small>
        </div>
      )}
      <div className="hero-sub">
        {wanted > 0 && (
          <b>
            <RollNumber value={`${formatPercent(download.bytesDownloaded, wanted)}%`} />
          </b>
        )}
        <span>
          {wanted > 0
            ? `${formatBytes(download.bytesDownloaded)} of ${formatBytes(wanted)}`
            : formatBytes(download.bytesDownloaded)}
        </span>
        {download.timeLeftSeconds !== undefined && download.status === 'downloading' && (
          <span>
            <RollNumber value={formatEta(download.timeLeftSeconds)} /> left
          </span>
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
  const shownAverage = knownAverage ?? average
  return (
    <GlidingChart
      key={download.id}
      values={values}
      average={shownAverage}
      // The peak is never below the average it sits beside
      peak={Math.max(knownPeak ?? peak, shownAverage)}
    />
  )
}

const CHART_W = 328
const CHART_H = 84
// Inset by the dot's radius on both sides, so the line ends flush with the labels
const CHART_INSET = 4

/** A smooth path through the points (Catmull-Rom as cubic Béziers). */
function smoothPath(points: number[][]): string {
  let d = `M${points[0][0]} ${points[0][1]}`
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[Math.max(0, i - 1)]
    const p1 = points[i]
    const p2 = points[i + 1]
    const p3 = points[Math.min(points.length - 1, i + 2)]
    d += ` C${p1[0] + (p2[0] - p0[0]) / 6} ${p1[1] + (p2[1] - p0[1]) / 6} ${p2[0] - (p3[0] - p1[0]) / 6} ${p2[1] - (p3[1] - p1[1]) / 6} ${p2[0]} ${p2[1]}`
  }
  return d
}

/** How much speed the line shows, and how far behind real time it runs, so it always has the
 * next reading in hand and can glide toward it instead of guessing. */
const WINDOW_MS = 15000
const DELAY_MS = 1200

/**
 * The speed line, drawn every display frame. Each reading is stamped with when it arrived, and
 * the line is drawn by time, a little behind real time: points slide left at a steady pace
 * whatever the readings' timing, the tip eases between the last reading and the next, and the
 * height eases to a new peak. Old speed scrolls off to the left, fading away. The dot is drawn
 * at the tip itself, so it always sits on the line.
 */
function GlidingChart({
  values,
  average,
  peak
}: {
  values: number[]
  average: number
  peak: number
}): React.JSX.Element {
  const formatSpeed = useFormatSpeed()
  const fade = useId()
  const lineRef = useRef<SVGPathElement>(null)
  const areaRef = useRef<SVGPathElement>(null)
  const dotRef = useRef<HTMLElement>(null)
  // Readings with when they came: the history already there is spread over the seconds before now
  const samples = useRef<{ t: number; v: number }[] | null>(null)
  const lastKey = useRef('')
  const key = values.join(',')
  const off = useMotionOff()
  const drawNow = useRef<(() => void) | null>(null)
  useLayoutEffect(() => {
    const now = performance.now()
    if (samples.current === null) {
      const n = values.length
      samples.current = values.map((v, i) => ({ t: now - DELAY_MS - (n - 1 - i) * 1000, v }))
    } else if (key !== lastKey.current) {
      // The tip may already have passed the last reading (none came for a while, as before a
      // download starts): the line has been flat at it since, so it starts rising from where
      // the tip is now. Joined to the old reading instead, the tip leapt part way up at once.
      const last = samples.current[samples.current.length - 1]
      const at = now - DELAY_MS
      if (last && last.t < at) samples.current.push({ t: at, v: last.v })
      samples.current.push({ t: now, v: values[values.length - 1] })
      const old = now - DELAY_MS - WINDOW_MS - 4000
      while (samples.current.length > 3 && samples.current[1].t < old) samples.current.shift()
    }
    lastKey.current = key
    drawNow.current?.()
  })

  useEffect(() => {
    let frame = 0
    let last = performance.now()
    let scale = 0
    // The height moves as a spring that starts gently and never overshoots: a big new reading
    // doesn't yank the whole line in one frame. It settles in under a second, and each reading
    // is known DELAY_MS before the tip reaches it, so the height is there first.
    let scaleVel = 0
    const reduced = off
    const span = CHART_W - 2 * CHART_INSET
    const right = CHART_W - CHART_INSET
    const y = (v: number): number => 10 + (1 - v / scale) * (CHART_H - 22)
    // 60 frames a second (30 in Performance mode), never a fast screen's 120–240: it moves ~20 px
    // a second, so more is wasted work
    const due = frameLimiter(drawFps)
    let timer = 0
    const next = (): void => {
      frame = requestAnimationFrame(draw)
    }
    const draw = (now: number): void => {
      if (!reduced) {
        if (!due(now)) {
          next()
          return
        }
        // Asleep until just before the next frame is due: asking every refresh of a 200 Hz
        // screen wakes the page 200 times a second even to draw 60
        timer = window.setTimeout(next, Math.max(0, 1000 / drawFps() - 7))
      }
      const list = samples.current
      const line = lineRef.current
      const area = areaRef.current
      const dot = dotRef.current
      if (!list || list.length === 0 || !line || !area || !dot) return
      const dt = Math.max(0, now - last)
      last = now
      const at = reduced ? list[list.length - 1].t : now - DELAY_MS
      const from = at - WINDOW_MS
      // The tip: between the readings either side of this moment, eased so it never kinks
      let tipV = list[list.length - 1].v
      for (let i = list.length - 1; i > 0; i--) {
        if (list[i - 1].t <= at && list[i].t > at) {
          const k = (at - list[i - 1].t) / (list[i].t - list[i - 1].t)
          const e = k * k * (3 - 2 * k)
          tipV = list[i - 1].v + (list[i].v - list[i - 1].v) * e
          break
        }
      }
      if (list[0].t > at) tipV = list[0].v
      // Height follows what's on screen and the reading the tip is heading for: drawn
      // DELAY_MS behind, a new reading is known that long before the tip gets there, so the
      // height has eased to it by then. Scaling only to what had been reached let the tip climb
      // past the top while the height caught up: at the start of a download the dot leapt.
      let top = tipV
      for (const s of list) if (s.t >= from - 1000 && s.v > top) top = s.v
      const target = Math.max(top, 1) * 1.15
      if (scale === 0 || reduced) {
        scale = target
        scaleVel = 0
      } else {
        const w = 6
        // dt is in milliseconds here, the spring in seconds
        const step = Math.min(0.05, dt / 1000)
        scaleVel += (w * w * (target - scale) - 2 * w * scaleVel) * step
        scale += scaleVel * step
      }
      // Never below the tip: the dot can't leave the top of the chart
      if (scale < tipV * 1.02) {
        scale = tipV * 1.02
        scaleVel = Math.max(0, scaleVel)
      }

      const points: number[][] = []
      for (const s of list) {
        if (s.t > at) break
        // One reading past the left edge, so the line runs off it rather than ending
        if (s.t < from && list[list.indexOf(s) + 1]?.t < from) continue
        points.push([right - ((at - s.t) / WINDOW_MS) * span, y(s.v)])
      }
      const tip = [right, y(tipV)]
      if (points.length && right - points[points.length - 1][0] < 0.5) points.pop()
      points.push(tip)
      if (points.length < 2) points.unshift([CHART_INSET - 20, tip[1]])
      const d = smoothPath(points)
      line.setAttribute('d', d)
      area.setAttribute('d', `${d} L${right} ${CHART_H} L${points[0][0]} ${CHART_H} Z`)
      dot.style.left = `${(tip[0] / CHART_W) * 100}%`
      dot.style.top = `${(tip[1] / CHART_H) * 100}%`
    }
    if (reduced) {
      drawNow.current = () => draw(performance.now())
      frame = requestAnimationFrame(draw)
    } else {
      drawNow.current = null
      frame = requestAnimationFrame(draw)
    }
    return () => {
      cancelAnimationFrame(frame)
      window.clearTimeout(timer)
    }
  }, [off])

  return (
    <div className="hero-chart">
      {/* The dot is placed against the drawing only, not the labels below it */}
      <div className="hero-chart-plot">
        <svg viewBox={`0 0 ${CHART_W} ${CHART_H}`} preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id={fade} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="var(--g1)" stopOpacity="0.38" />
              <stop offset="0.6" stopColor="var(--g1)" stopOpacity="0.08" />
              <stop offset="1" stopColor="var(--g1)" stopOpacity="0" />
            </linearGradient>
          </defs>
          <path ref={areaRef} fill={`url(#${fade})`} />
          <path
            ref={lineRef}
            fill="none"
            stroke="var(--g1)"
            strokeWidth="2"
            vectorEffect="non-scaling-stroke"
          />
        </svg>
        <i ref={dotRef} className="hero-dot" />
      </div>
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

/** The kind of connection, drawn thin above its speed */
function NetIcon({ kind, label }: { kind: string; label?: string }): React.JSX.Element {
  return <NetworkIcon kind={kind} label={label} className="hero-stat-icon" strokeWidth={1.4} />
}

/** The pet's button without the pet: pause, play, or add, and nothing that moves. */
function PlainAction({
  label,
  situation,
  onPress
}: {
  label: string
  situation: PetSituation
  onPress: () => void
}): React.JSX.Element {
  const Icon =
    situation === 'empty' ? Plus : situation === 'paused' || situation === 'error' ? Play : Pause
  return (
    <span className="pet-wrap" data-situation={situation}>
      <button
        type="button"
        aria-label={label}
        title={label}
        className="pet pet-lg pet-plain"
        onClick={onPress}
      >
        <Icon aria-hidden strokeWidth={1.6} className="!size-7" />
      </button>
    </span>
  )
}
