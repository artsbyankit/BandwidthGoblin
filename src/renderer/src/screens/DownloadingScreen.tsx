import { shared } from '../utils/sharedMotion'
import type { DownloadState } from '@shared/types'
import { AlertTriangle, Folder } from 'lucide-react'
import { memo, useEffect, useState } from 'react'
import { BlockGrid } from '../components/BlockGrid'
import { downloadType, TYPE_COLOR, TYPE_LABEL } from '../utils/downloadType'
import { ColorBadge } from '../components/ColorBadge'
import { CombineDiagram } from '../components/CombineDiagram'
import { CyclableChip } from '../components/CyclableChip'
import { NetworkRow } from '../components/NetworkRow'
import { DetailActions, DetailHeader } from '../components/DetailHeader'
import { SpeedChart } from '../components/hero/HeroPanel'
import { TorrentFiles } from '../components/TorrentFiles'
import { TorrentBadge } from '../components/TorrentBadge'
import { TruncatedText } from '../components/TruncatedText'
import { UsenetBadge } from '../components/UsenetBadge'
import { UsenetServerButton } from '../components/UsenetServerDialog'
import { Button } from '../components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '../components/ui/tooltip'
import { useNetworkVisuals } from '../hooks/useNetworkVisuals'
import { useCombineFlow, type ShownFlowChange } from '../hooks/useCombineFlow'
import { flowStep } from '../utils/combineFlow'
import type { NetworkVisual } from '../theme'
import { useDownloadSchedule } from '../hooks/useDownloadSchedule'
import { useAppStore } from '../store/useAppStore'
import { useDownloadActions } from '../components/downloadActionsContext'
import { KIND_PALETTE, NETWORK_ROW_GRID_COLUMNS } from '../theme'
import {
  describeError,
  describeFileCount,
  dirnameOf,
  formatBytes,
  formatEta,
  formatPercent,
  groupByNetwork,
  isFolder,
  networkActive,
  networksInPlay,
  sourceOf,
  toDisplayPath,
  wantedBytes,
  averageSpeed
} from '../utils/format'
import { useFormatSpeed, useFormatSpeedLimit } from '../hooks/useFormatSpeed'

/** Inline "·" separator between adjacent stats. `shrink` pins it at its natural width inside a
 * flex row that might otherwise squeeze it (footer rows), matching each call site's prior style. */
function Dot(): React.JSX.Element {
  return (
    <span data-dot className="opacity-35">
      ·
    </span>
  )
}

/** "+12 MB/s" beside the total speed for a moment after a network joins the download, or
 * "−8 MB/s" after one drops out: the moment the total changed, and why. Always rendered, so it
 * is a live region a screen reader is already watching when the text arrives; its text comes
 * and goes with useCombineFlow, and only its arrival is animated (see plexo-rise-in). */
function SpeedChange({
  change,
  visual,
  formatSpeed
}: {
  change: ShownFlowChange | null
  visual: NetworkVisual | undefined
  formatSpeed: (bytesPerSec: number) => string
}): React.JSX.Element {
  const joined = change?.change === 'joined'
  return (
    <span role="status" className="self-baseline">
      {change && visual && (
        <span
          key={change.key}
          data-testid="speed-change"
          className="inline-block font-mono text-[11px] leading-none font-semibold whitespace-nowrap tabular-nums"
          style={{
            color: joined ? visual.solid : 'var(--text-tertiary)',
            animation: 'plexo-rise-in 240ms cubic-bezier(0.16, 1, 0.3, 1) both'
          }}
        >
          <span className="sr-only">{`${visual.name} ${joined ? 'joined' : 'dropped out'}: `}</span>
          {`${joined ? '+' : '−'}${formatSpeed(change.bytesPerSec)}`}
        </span>
      )}
    </span>
  )
}

/** An NZB download's files, once its articles are in (see NzbPostProcess). */
const STAGE_LABELS = {
  verifying: 'Verifying with par2…',
  repairing: 'Repairing with par2…',
  unpacking: 'Unpacking…'
} as const

/** What the download is waiting on, when no network is carrying it. */
function waitingFor(download: DownloadState): string | null {
  if (download.status !== 'downloading') return null
  const enabled = download.networks.filter((network) => network.enabled)
  if (enabled.some((network) => network.status === 'on')) return null
  if (enabled.some((network) => network.status === 'unreachable')) {
    return download.kind === 'torrent'
      ? 'Can’t reach peers. Retrying…'
      : download.kind === 'nzb'
        ? 'Can’t reach the news server. Retrying…'
        : 'Can’t reach the server. Retrying…'
  }
  return enabled.length > 0 && enabled.every((network) => network.status === 'limit')
    ? 'Every network in use has reached its data limit. Raise one in Speed & data limits.'
    : 'Waiting for a network. Reconnect one or switch one on.'
}

// Memoized: its grid and tables are the heaviest thing on screen, so nothing but its own
// download's update (which brings a new object) should re-render it.
export const DownloadingScreen = memo(function DownloadingScreen({
  download
}: {
  download: DownloadState
}): React.JSX.Element {
  const formatSpeed = useFormatSpeed()
  const formatSpeedLimit = useFormatSpeedLimit()
  const homeDir = useAppStore((store) => store.homeDir)
  const speedLimit = useAppStore((store) => store.speedLimit)
  const slowMode = useAppStore((store) => store.slowMode)
  const slowModeSpeed = useAppStore((store) => store.slowModeSpeed)
  const peakSpeedBytesPerSec = download.peakSpeedBytesPerSec
  const networkVisual = useNetworkVisuals()
  const { window: scheduleWindow, message: scheduleMessage } = useDownloadSchedule()
  const { perform } = useDownloadActions()
  const isQueued = download.status === 'queued'
  // Waiting in the queue looks like a pause: nothing moves.
  const isPaused = download.status === 'paused' || isQueued
  const isTorrent = download.kind === 'torrent'
  const percent = formatPercent(download.bytesDownloaded, wantedBytes(download))
  const knownSize = download.totalBytes > 0
  const missingArticles =
    download.kind === 'nzb' ? download.nzbFiles.reduce((sum, file) => sum + file.missing, 0) : 0
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    if (isPaused) return
    const interval = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(interval)
  }, [isPaused])

  const [filesOpen, setFilesOpen] = useState(false)
  useEffect(() => {
    if (isPaused) {
      const label = isQueued ? 'Queued' : 'Paused'
      document.title = knownSize
        ? `BandwidthGoblin — ${label} (${percent}%)`
        : `BandwidthGoblin — ${label}`
    } else {
      document.title = knownSize ? `BandwidthGoblin — ${percent}%` : 'BandwidthGoblin — downloading'
    }
    return () => {
      document.title = 'BandwidthGoblin'
    }
  }, [percent, knownSize, isPaused, isQueued])

  const effectiveSpeed = isPaused ? 0 : download.speedBytesPerSec
  const [speedValue, speedUnit] = formatSpeed(effectiveSpeed).split(' ')
  // The cap over every download, beside the speed it holds down — slow mode named, so a low
  // number explains itself.
  const speedCap = slowMode
    ? ` · Slow mode ${formatSpeedLimit(slowModeSpeed)}`
    : speedLimit !== undefined
      ? ` · Limit ${formatSpeedLimit(speedLimit)}`
      : ''
  // Every network is a row, for switching it on or off; the charts draw only those in play.
  const rows = groupByNetwork(download)
  const rowVisuals = rows.map((row) => networkVisual(row.id, row.kind, row.label))
  const groups = networksInPlay(rows)
  const visuals = groups.map((group) => networkVisual(group.id, group.kind, group.label))
  const totalDownloadedByNetworks = rows.reduce((sum, row) => sum + row.bytesDownloaded, 0)
  const [chipModeIndex, setChipModeIndex] = useState(0)
  const waiting = waitingFor(download)
  // Each network's path in the diagram is drawn by its share of the total right now, and the
  // moment one joins or drops out is marked (see useCombineFlow). Its steps lag the speeds by an
  // update at most; until it has one, a network's step comes straight from its share.
  const flow = useCombineFlow(download.id)
  const groupsSpeed = groups.reduce((sum, group) => sum + group.speedBytesPerSec, 0)
  const changedVisual = flow.change
    ? visuals[groups.findIndex((group) => group.id === flow.change?.networkId)]
    : undefined

  const totalRetries = rows.reduce((sum, row) => sum + row.retries, 0)
  const remainingBytes = knownSize
    ? Math.max(0, wantedBytes(download) - download.bytesDownloaded)
    : 0

  // The same average as the left panel's chart (HeroPanel)
  const avgSpeedBytesPerSec = averageSpeed(download, now)

  // "N× WIFI ALONE": the combined download measured against one network on its own, by whichever
  // metric is live — current speed while bytes are moving, total downloaded otherwise. A network
  // that carried the download barely faster than it would alone (< 1.05×) makes no point worth a
  // chip. Cycling order is fastest network (smallest multiple) first, as it was.
  const bySpeed = download.speedBytesPerSec > 0
  const totalMetric = bySpeed ? download.speedBytesPerSec : download.bytesDownloaded
  const chipOptions =
    groups.length > 1 && !isPaused && totalMetric > 0
      ? groups
          .map((group, index) => ({
            ratio: totalMetric / (bySpeed ? group.speedBytesPerSec : group.bytesDownloaded),
            visual: visuals[index]
          }))
          .filter(({ ratio }) => Number.isFinite(ratio) && ratio >= 1.05)
          .sort((a, b) => a.ratio - b.ratio)
          .map(({ ratio, visual }) => ({
            visual,
            label: `${ratio.toFixed(1)}× ${visual.name.toUpperCase()} ALONE`,
            tooltip: bySpeed
              ? `Total speed is ${ratio.toFixed(1)}× faster than ${visual.name} alone`
              : `Total downloaded is ${ratio.toFixed(1)}× compared to ${visual.name} alone`
          }))
      : []

  const activeChipOption =
    chipOptions.length > 0 ? chipOptions[chipModeIndex % chipOptions.length] : null

  const statusBadge = isPaused
    ? { label: isQueued ? 'QUEUED' : 'PAUSED', palette: KIND_PALETTE.usb }
    : null

  return (
    <div className="flex h-full flex-col bg-background">
      <DetailHeader download={download} actions={false} />
      {isQueued && !scheduleWindow.allowed && (
        <div className="border-b-[0.5px] border-border px-5 py-3 text-[12.5px] text-muted-foreground">
          {scheduleMessage}
        </div>
      )}
      {/* The top, as in the design preview's download view: the name and what it is, the speed
          large and light, how far along it is, and beside it a smooth line of the speed */}
      <div className="goblin-rise shrink-0 px-6 pt-6 pb-1 [@media(max-height:760px)]:pt-3">
        <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1.1fr)] items-end gap-10 [@media(max-width:900px)]:grid-cols-[minmax(0,1.2fr)_minmax(0,0.8fr)] [@media(max-width:900px)]:gap-6">
          <div className="min-w-0">
            <div className="vt-shared flex min-w-0 items-center gap-2" style={shared('page-title')}>
              <TruncatedText
                text={download.fileName}
                className="font-sans text-[20px] leading-[1.25] font-medium tracking-[-0.02em] text-foreground"
              />
              {isTorrent && <TorrentBadge />}
              {download.kind === 'nzb' && <UsenetBadge />}
            </div>
            <div className="mt-1.5 flex items-center gap-[7px] text-[12px] text-muted-foreground">
              <span className="inline-flex items-center gap-[6px]">
                <i
                  aria-hidden="true"
                  className="inline-block size-[7px] rounded-full"
                  style={{ background: TYPE_COLOR[downloadType(download)][0] }}
                />
                {isFolder(download) ? 'Folder' : TYPE_LABEL[downloadType(download)]}
              </span>
              {download.kind === 'http' && (
                <>
                  <Dot />
                  <span className="truncate">{sourceOf(download.url)}</span>
                </>
              )}
            </div>
            <div className="mt-6 flex items-center gap-[14px] [@media(max-height:760px)]:mt-3">
              {/* How the networks add up: only worth drawing when there's more than one to use */}
              {groups.length > 1 && (
                <CombineDiagram
                  networks={groups.map((group, index) => {
                    const active = networkActive(group)
                    const share =
                      !isPaused && groupsSpeed > 0 ? group.speedBytesPerSec / groupsSpeed : 0
                    return {
                      id: group.id,
                      solid: visuals[index].solid,
                      label: visuals[index].name,
                      speedBytesPerSec: isPaused ? 0 : group.speedBytesPerSec,
                      active,
                      share,
                      step: flow.steps[group.id] ?? flowStep(share, active)
                    }
                  })}
                  paused={isPaused}
                  change={flow.change}
                />
              )}
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 text-[11.5px] leading-none text-muted-foreground">
                  Speed{speedCap}
                  {!isPaused && download.kind === 'http' && download.diskLimited && (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <span
                            role="img"
                            aria-label="Slow drive"
                            className="inline-flex text-[var(--swatch-amber)]"
                          >
                            <AlertTriangle aria-hidden className="size-3" />
                          </span>
                        }
                      />
                      <TooltipContent>
                        Your drive can’t save any faster, so this download is going slower.
                      </TooltipContent>
                    </Tooltip>
                  )}
                </div>
                <div className="mt-2 flex items-baseline gap-2">
                  <span
                    style={shared('page-speed')}
                    className={`vt-shared text-[64px] leading-[0.88] font-extralight [@media(max-height:760px)]:text-[46px] tracking-[-0.045em] tabular-nums transition-colors duration-500 ${
                      isPaused ? 'text-muted-foreground/50' : 'text-foreground'
                    }`}
                  >
                    {isPaused ? '0' : speedValue}
                  </span>
                  <span className="text-[17px] font-light text-muted-foreground">{speedUnit}</span>
                  <SpeedChange
                    change={isPaused ? null : flow.change}
                    visual={changedVisual}
                    formatSpeed={formatSpeed}
                  />
                </div>
              </div>
            </div>
            <div className="mt-3 flex items-center gap-[7px] text-[12px] tabular-nums text-muted-foreground">
              {knownSize && <span className="font-medium text-foreground">{percent}%</span>}
              {knownSize && <Dot />}
              <span>
                {formatBytes(download.bytesDownloaded)}
                {knownSize ? ` of ${formatBytes(wantedBytes(download))}` : ''}
              </span>
              {!isPaused && download.timeLeftSeconds !== undefined && (
                <>
                  <Dot />
                  <span>{formatEta(download.timeLeftSeconds)} left</span>
                </>
              )}
            </div>
            {isPaused || waiting
              ? (download.error || waiting) && (
                  <div
                    role="alert"
                    className="mt-2 font-sans text-[11.5px] leading-[1.2] font-medium text-destructive"
                  >
                    {download.error ? describeError(download.error) : waiting}
                  </div>
                )
              : activeChipOption && (
                  <div className="mt-2.5">
                    <CyclableChip
                      label={activeChipOption.label}
                      tooltip={`${activeChipOption.tooltip}${chipOptions.length > 1 ? ' (click to toggle)' : ''}`}
                      bg={activeChipOption.visual.bg}
                      border={activeChipOption.visual.border}
                      color={activeChipOption.visual.text}
                      cyclable={chipOptions.length > 1}
                      onClick={() => setChipModeIndex((i) => (i + 1) % chipOptions.length)}
                    />
                  </div>
                )}
            <DetailActions
              download={download}
              className="mt-5 justify-start [@media(max-height:760px)]:mt-3"
            />
          </div>
          {/* The preview's speed line, in the download's colour, with its average and peak */}
          <div
            className={`min-w-0 transition-opacity duration-300 ${isPaused ? 'opacity-45' : ''}`}
            style={
              {
                '--g1': TYPE_COLOR[downloadType(download)][0],
                '--hero-ink': 'var(--foreground)'
              } as React.CSSProperties
            }
          >
            <SpeedChart
              download={download}
              average={avgSpeedBytesPerSec}
              peak={peakSpeedBytesPerSec}
            />
          </div>
        </div>
      </div>

      {/* What else there is to know: peers, files, servers, where it's saved */}
      <div className="shrink-0 px-6 pt-4 [@media(max-height:760px)]:pt-2">
        <div className="flex items-center gap-[14px]">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <div className="flex min-w-0 items-center gap-[7px] text-[12px] leading-[1.2] tabular-nums text-muted-foreground [&>[data-dot]:first-child]:hidden">
              {isTorrent && (
                <>
                  <Dot />
                  <span>
                    {download.peers.length} {download.peers.length === 1 ? 'peer' : 'peers'}
                  </span>
                </>
              )}
              {download.kind === 'nzb' && (
                <>
                  <Dot />
                  <span>
                    {describeFileCount(download.nzbFiles.length, download.nzbFiles.length)}
                  </span>
                  <Dot />
                  <UsenetServerButton host={download.server} />
                </>
              )}
              {missingArticles > 0 && (
                <>
                  <Dot />
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <span tabIndex={0} className="text-destructive outline-none">
                          {missingArticles} missing
                        </span>
                      }
                    />
                    <TooltipContent>
                      The news server doesn’t have{' '}
                      {missingArticles === 1 ? 'this article' : 'these articles'}. Once the download
                      is done, BandwidthGoblin repairs its files with their .par2 files, if par2 is
                      installed.
                    </TooltipContent>
                  </Tooltip>
                </>
              )}
              {download.kind === 'nzb' && !!download.fromBackup && (
                <>
                  <Dot />
                  <span>{download.fromBackup} from backup</span>
                </>
              )}
              {download.kind === 'nzb' && download.backupError && (
                <>
                  <Dot />
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <span tabIndex={0} className="text-destructive outline-none">
                          backup server error
                        </span>
                      }
                    />
                    <TooltipContent>{download.backupError}</TooltipContent>
                  </Tooltip>
                </>
              )}
              {download.kind === 'nzb' && download.postProcess?.stage && !isPaused && (
                <>
                  <Dot />
                  <span role="status" className="text-foreground">
                    {STAGE_LABELS[download.postProcess.stage]}
                    {download.postProcess.percent !== undefined &&
                      ` ${download.postProcess.percent}%`}
                  </span>
                </>
              )}
              {/* Several files: they open below. One is the name above. */}
              {download.kind === 'torrent' && download.files.total > 1 && (
                <>
                  <Dot />
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => setFilesOpen((open) => !open)}
                    aria-expanded={filesOpen}
                    className="h-auto cursor-default rounded-full border-[0.5px] bg-card px-2 py-[3px] font-sans text-[11px] leading-none font-medium text-[var(--text-secondary)] aria-expanded:bg-secondary dark:bg-card"
                  >
                    {describeFileCount(download.files.chosen, download.files.total)}{' '}
                    <span aria-hidden className="text-[7.5px] opacity-75">
                      {filesOpen ? '▲' : '▼'}
                    </span>
                  </Button>
                </>
              )}
              {download.kind === 'torrent' && (
                <>
                  <Dot />
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => void perform('trackers', [download])}
                    className="h-auto cursor-default rounded-full border-[0.5px] bg-card px-2 py-[3px] font-sans text-[11px] leading-none font-medium text-[var(--text-secondary)] hover:bg-secondary dark:bg-card"
                  >
                    Trackers
                  </Button>
                </>
              )}
              {statusBadge && (
                <ColorBadge
                  bg={statusBadge.palette.bg}
                  border={statusBadge.palette.border}
                  text={statusBadge.palette.text}
                  // Pinned for the same reason as the stream row's ACTIVE badge: sizing itself,
                  // it pushed this text block past the 44px file-type icon beside it and nudged
                  // everything below down. At h-4 the block stays under the icon, so the row
                  // height is the icon's either way.
                  className="h-4 rounded-[3.5px] px-[7px] py-0.5 text-[9.5px] font-semibold tracking-[0.08em]"
                >
                  {statusBadge.label}
                </ColorBadge>
              )}
              {totalRetries > 0 && (
                <>
                  <Dot />
                  <span className="text-[var(--color-usb)]">
                    {totalRetries} {totalRetries === 1 ? 'retry' : 'retries'}
                  </span>
                </>
              )}
              {/* Last and to the right: the one part that gives way when the line runs short. */}
              <Tooltip>
                <TooltipTrigger
                  render={
                    <span className="ml-auto flex min-w-0 items-center gap-1.5 pl-3 text-[11px] text-muted-foreground">
                      <Folder aria-hidden className="size-3 shrink-0" />
                      <span className="sr-only">Saving to</span>
                      <span className="truncate">
                        {toDisplayPath(dirnameOf(download.destinationPath), homeDir)}
                      </span>
                    </span>
                  }
                />
                <TooltipContent>Saving to: {download.destinationPath}</TooltipContent>
              </Tooltip>
            </div>
          </div>
        </div>
        {download.kind === 'torrent' && filesOpen && (
          <TorrentFiles
            downloadId={download.id}
            pieces={download.pieces}
            selected={download.files.selected}
          />
        )}
      </div>

      {/* Block grid: pinned with the file info. It's capped in height and scrolls itself. */}
      <div className="shrink-0 px-5 pt-3.5">
        <BlockGrid
          blocks={download.kind === 'torrent' ? download.pieces : download.blocks}
          groups={groups}
          visuals={visuals}
          knownSize={knownSize}
          remainingBytes={remainingBytes}
          isPaused={isPaused}
          pieces={isTorrent}
          articles={download.kind === 'nzb'}
        />
      </div>

      {/* Network table: only its rows scroll, under their column headers. Edge to edge: its rows
          pad themselves. */}
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto px-5 pb-5">
        <div className="goblin-card mt-3 shrink-0 overflow-clip">
          <div
            role="table"
            aria-label="Networks"
            className="grid gap-x-3"
            style={{ gridTemplateColumns: NETWORK_ROW_GRID_COLUMNS }}
          >
            <div
              role="row"
              className="sticky top-0 z-10 col-span-full grid grid-cols-subgrid gap-x-3 border-b-[0.5px] border-border bg-card pt-3 pb-2.5 text-[11.5px] leading-none text-muted-foreground"
            >
              <div role="columnheader" aria-label="Status" />
              <div role="columnheader">Network</div>
              <div role="columnheader">
                {isTorrent ? (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <button
                          type="button"
                          className="rounded-sm text-inherit uppercase focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                        >
                          Progress
                        </button>
                      }
                    />
                    <TooltipContent>
                      Percentage of the download completed with verified data from this network.
                    </TooltipContent>
                  </Tooltip>
                ) : (
                  'Progress'
                )}
              </div>
              <div role="columnheader" className="text-right">
                Share
              </div>
              <div role="columnheader" className="text-right">
                Speed
              </div>
              <div role="columnheader" className="pr-5 text-right">
                {isTorrent ? 'Transferred' : 'Downloaded'}
              </div>
            </div>
            {rows.map((row, index) => (
              <NetworkRow
                key={row.id}
                group={row}
                visual={rowVisuals[index]}
                sharePercent={
                  totalDownloadedByNetworks > 0
                    ? (row.bytesDownloaded / totalDownloadedByNetworks) * 100
                    : 0
                }
                totalBytes={wantedBytes(download)}
                blocks={download.kind === 'torrent' ? undefined : download.blocks}
                usenet={download.kind === 'nzb'}
                onSwitch={(enabled) =>
                  void window.plexo.setDownloadNetwork(download.id, row.id, enabled)
                }
              />
            ))}
          </div>
        </div>
      </div>
    </div>
  )
})
