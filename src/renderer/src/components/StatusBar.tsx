import { useFreeSpace } from '../hooks/useFreeSpace'
import { useAppStore } from '../store/useAppStore'
import { formatBytes } from '../utils/format'
import { useFormatSpeedLimit } from '../hooks/useFormatSpeed'
import { useDownloadSchedule } from '../hooks/useDownloadSchedule'
import { ThemeToggle } from './ThemeToggle'
import { Switch } from './ui/switch'
import { Tooltip, TooltipContent, TooltipTrigger } from './ui/tooltip'
import { UpdateIndicator } from './UpdateIndicator'
import { useUpdateShown } from '../hooks/useUpdateState'
import { RollNumber } from './RollNumber'
import { useLayoutEffect, useRef, useState } from 'react'
import { RollText } from './RollText'
import { shared } from '../utils/sharedMotion'
import { useLayout } from '../store/useLayout'

/** Slow mode, for the top of Detailed screens: a small switch, its name when there's room. */
export function SlowModeSwitch(): React.JSX.Element {
  const formatSpeedLimit = useFormatSpeedLimit()
  const slowMode = useAppStore((store) => store.slowMode)
  const slowModeSpeed = useAppStore((store) => store.slowModeSpeed)
  const setSlowMode = useAppStore((store) => store.setSlowMode)
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          // Always there; its name joins it once there's room
          <label className="flex shrink-0 items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground [-webkit-app-region:no-drag]">
            <span className="hidden @[960px]:inline">Slow mode</span>
            <Switch aria-label="Slow mode" checked={slowMode} onCheckedChange={setSlowMode} />
          </label>
        }
      />
      <TooltipContent>
        Slow mode: limit downloads to {formatSpeedLimit(slowModeSpeed)}
      </TooltipContent>
    </Tooltip>
  )
}

/** The view's own switches at the top right, before Settings. Without Slow mode (Simple) its slot
 * is kept, empty, so the controls before it (the layout switch) stay where they are. */
export function TopSwitches({ slowMode = true }: { slowMode?: boolean }): React.JSX.Element {
  return (
    <>
      <div
        className={slowMode ? 'contents' : 'invisible contents'}
        inert={!slowMode}
        aria-hidden={!slowMode || undefined}
      >
        <SlowModeSwitch />
      </div>
      <ThemeToggle />
    </>
  )
}

/** Free space on the download drive, in Detailed's top row between Slow mode and search. It
 * takes only the room the row has left: with none to spare it fades away, and comes back once
 * there is. */
export function FreeSpaceNote(): React.JSX.Element {
  const destinationDir = useAppStore((store) => store.destinationDir)
  const free = useFreeSpace(destinationDir)
  const slot = useRef<HTMLDivElement>(null)
  const note = useRef<HTMLSpanElement>(null)
  const [fits, setFits] = useState(true)
  useLayoutEffect(() => {
    const room = slot.current
    const text = note.current
    if (!room || !text) return
    // A little air on each side, so it never sits flush against Slow mode or search
    const check = (): void => setFits(room.clientWidth >= text.offsetWidth + 16)
    const watch = new ResizeObserver(check)
    watch.observe(room)
    watch.observe(text)
    check()
    return () => watch.disconnect()
  }, [])
  return (
    <div ref={slot} className="flex min-w-0 flex-1 justify-end overflow-hidden">
      <span
        ref={note}
        data-hidden={!fits || free === null || undefined}
        aria-hidden={!fits || undefined}
        title="Free space where downloads are saved"
        className="goblin-free shrink-0 pr-1 font-mono text-[11.5px] leading-none whitespace-nowrap text-muted-foreground tabular-nums"
      >
        {free !== null && (
          <>
            <RollNumber value={formatBytes(free)} /> free
          </>
        )}
      </span>
    </div>
  )
}

/** What's waiting, the schedule and updates: a faint note in the bottom right corner, out of the
 * way, and not there at all while it has nothing to say (free space is in the top row). */
export function StatusBar(): React.JSX.Element {
  const { message } = useDownloadSchedule()
  // A count, not the downloads: progress ticks don't re-render the footer.
  const waiting = useAppStore(
    (store) =>
      Object.values(store.downloads).filter((download) => download.status === 'queued').length
  )
  const status = [waiting > 0 && `${waiting} waiting`, message].filter(Boolean)

  const layout = useLayout((store) => store.layout)
  const detailed = layout === 'detailed'
  const updateShown = useUpdateShown()
  const empty = status.length === 0 && !updateShown

  // Detailed's note. In Simple it stays, empty and out of the way, so a layout switch rolls it
  // in letter by letter, and rolls it back out (RollText rolls from what it showed last; the key
  // starts it afresh on each switch).
  return (
    <div
      // Its own layer in a layout switch: no snapshot of the old note fades over the roll
      style={shared('status-note')}
      className={
        'vt-shared ' +
        (detailed
          ? (empty ? 'hidden' : 'flex') +
            ' h-7 shrink-0 items-center justify-end gap-3 px-5 text-[11px] text-muted-foreground/70 tabular-nums'
          : 'pointer-events-none fixed right-0 bottom-0 flex h-7 items-center px-5 text-[11px] text-muted-foreground/70 tabular-nums')
      }
    >
      {detailed && <UpdateIndicator />}
      <RollText
        key={layout}
        id="status-note"
        text={detailed ? status.join(' · ') : ''}
        className="truncate"
      />
    </div>
  )
}
