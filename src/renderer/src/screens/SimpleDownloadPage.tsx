import { NetworkIcon, TypeIcon } from '../components/KindIcons'
import { shared } from '../utils/sharedMotion'
import { RollNumber } from '../components/RollNumber'
import type { DownloadState, FinishedDownload } from '@shared/types'
import { Check } from 'lucide-react'
import { cn } from 'cn'
import { DetailActions, DetailHeader } from '../components/DetailHeader'
import { useFormatSpeed } from '../hooks/useFormatSpeed'
import { useNetworkVisuals } from '../hooks/useNetworkVisuals'
import { downloadType, TYPE_COLOR, TYPE_LABEL } from '../utils/downloadType'
import {
  describeError,
  formatBytes,
  formatEta,
  formatPercent,
  groupByNetwork,
  networksInPlay,
  wantedBytes
} from '../utils/format'

/**
 * A download's own page in the Simple layout: what it is, how fast, how far, and nothing else.
 * The chart, chunk map and network table are Detailed's.
 */
export function SimpleDownloadPage({
  download
}: {
  download: DownloadState | FinishedDownload
}): React.JSX.Element {
  const formatSpeed = useFormatSpeed()
  const networkVisual = useNetworkVisuals()
  const type = downloadType(download)
  const [light, deep] = TYPE_COLOR[type]
  const finished = 'unitsWritten' in download || download.status === 'completed'
  const wanted = wantedBytes(download)
  const size = wanted || download.bytesDownloaded

  const kind = (
    <span className="inline-flex items-center gap-[6px]">
      <TypeIcon type={type} color={light} className="size-3.5" />
      {TYPE_LABEL[type]}
    </span>
  )

  if (finished) {
    const seconds = Math.max(
      0,
      ((download.completedAt ?? download.startedAt) -
        download.startedAt -
        (download.totalPausedMs ?? 0)) /
        1000
    )
    const missing = 'missing' in download && download.missing === true
    const figures: [string, string][] = [
      ['Size', formatBytes(size)],
      ['Took', seconds > 0 ? formatEta(seconds) : '—'],
      ['Average', seconds > 0 ? formatSpeed(size / seconds) : '—']
    ]
    return (
      <div className="flex h-full flex-col bg-background">
        <DetailHeader download={download} actions={false} />
        <div className="grid min-h-0 flex-1 place-items-center overflow-y-auto px-7 py-8">
          <div className="goblin-rise flex w-full max-w-[520px] flex-col items-center text-center">
            <span className="grid size-14 place-items-center rounded-full bg-card shadow-[0_0_0_0.5px_var(--border),0_6px_20px_-8px_rgba(0,0,0,0.18)]">
              <Check className="size-6" strokeWidth={2.2} />
            </span>
            <h1
              style={shared('page-title')}
              className="vt-shared mt-5 line-clamp-2 max-w-full text-[22px] [overflow-wrap:anywhere] leading-tight font-medium tracking-[-0.02em]"
            >
              {download.fileName}
            </h1>
            <div className="mt-2 text-[12.5px] text-muted-foreground">
              {kind}
              {missing && ' · moved or deleted'}
            </div>
            <div className="goblin-card mt-8 grid w-full grid-cols-3 divide-x divide-border">
              {figures.map(([label, value]) => (
                <div key={label} className="px-4 py-4">
                  <div className="text-[11.5px] text-muted-foreground">{label}</div>
                  <div className="mt-1.5 text-[17px] font-light tracking-[-0.01em] tabular-nums">
                    {value}
                  </div>
                </div>
              ))}
            </div>
            <DetailActions download={download} className="mt-8" />
          </div>
        </div>
      </div>
    )
  }

  const moving = download.status === 'downloading'
  const percent = formatPercent(download.bytesDownloaded, wanted)
  const [speedValue, speedUnit] = formatSpeed(moving ? download.speedBytesPerSec : 0).split(' ')
  const status =
    download.status === 'error'
      ? describeError(download.error ?? 'Something went wrong')
      : download.status === 'queued'
        ? 'Queued'
        : download.status === 'paused'
          ? 'Paused'
          : download.timeLeftSeconds !== undefined
            ? `${formatEta(download.timeLeftSeconds)} left`
            : 'Downloading'
  const networks = networksInPlay(groupByNetwork(download)).filter(
    (network) => network.speedBytesPerSec > 0
  )

  return (
    <div className="flex h-full flex-col bg-background">
      <DetailHeader download={download} actions={false} />
      <div className="grid min-h-0 flex-1 place-items-center overflow-y-auto px-7 py-8">
        <div className="goblin-rise flex w-full max-w-[560px] flex-col items-center text-center">
          <h1
            style={shared('page-title')}
            className="vt-shared line-clamp-2 max-w-full text-[22px] [overflow-wrap:anywhere] leading-tight font-medium tracking-[-0.02em]"
          >
            {download.fileName}
          </h1>
          <div className="mt-2 text-[12.5px] text-muted-foreground">
            {kind} ·{' '}
            <span className={download.status === 'error' ? 'text-[var(--color-danger)]' : ''}>
              {status}
            </span>
          </div>
          <div
            className={cn(
              'mt-9 flex items-baseline gap-2 transition-opacity duration-500',
              !moving && 'opacity-35'
            )}
          >
            <span
              style={shared('page-speed')}
              className="vt-shared text-[76px] leading-none font-extralight tracking-[-0.045em] tabular-nums"
            >
              <RollNumber value={moving ? speedValue : '0'} />
            </span>
            <span className="text-[20px] font-light text-muted-foreground">{speedUnit}</span>
          </div>
          <div className="mt-10 w-full">
            <div className="h-[5px] overflow-hidden rounded-full bg-muted">
              <div
                className="h-full rounded-full transition-transform duration-1000 ease-linear will-change-transform"
                style={{
                  transform: `translateX(${(wanted > 0 ? Math.min(100, (download.bytesDownloaded / wanted) * 100) : 0) - 100}%)`,
                  background: `linear-gradient(90deg, ${deep}, ${light})`
                }}
              />
            </div>
            <div className="mt-3 flex justify-between text-[12px] text-muted-foreground tabular-nums">
              <span>
                {formatBytes(download.bytesDownloaded)}
                {wanted > 0 && ` of ${formatBytes(wanted)}`}
              </span>
              {wanted > 0 && (
                <span className="text-foreground">
                  <RollNumber value={`${percent}%`} />
                </span>
              )}
            </div>
          </div>
          {networks.length > 1 && (
            <div className="mt-8 flex flex-wrap justify-center gap-x-5 gap-y-2 text-[12px] text-muted-foreground">
              {networks.map((network) => {
                const visual = networkVisual(network.id, network.kind, network.label)
                return (
                  <span key={network.id} className="inline-flex items-center gap-[6px]">
                    <NetworkIcon kind={network.kind} label={network.label} color={visual.solid} />
                    {visual.name}
                    <span className="text-foreground tabular-nums">
                      <RollNumber value={formatSpeed(network.speedBytesPerSec)} />
                    </span>
                  </span>
                )
              })}
            </div>
          )}
          <DetailActions download={download} className="mt-10" />
        </div>
      </div>
    </div>
  )
}
