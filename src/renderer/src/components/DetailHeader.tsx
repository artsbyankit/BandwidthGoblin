import { cn } from 'cn'
import { ChevronLeft } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useAppStore } from '../store/useAppStore'
import {
  headerActions,
  isFinished,
  manageActions,
  type ActionId,
  type DownloadItem
} from '../utils/downloadActions'
import { useDownloadActions, useDownloadActionsState } from './downloadActionsContext'
import { ACTION_META } from './downloadActionMeta'
import { Button } from './ui/button'

/** The top of a download's own screen, laid out as the list's header is: the way back to the
 * list on the left; on the right the ways out (Cancel while it's unfinished; Remove, and Move to
 * Trash, after) and what the download can do next. They're what its row and its menu offer, from the same list. */
export function DetailHeader({
  download,
  actions = true
}: {
  download: DownloadItem
  /** False when the page shows its actions itself (DetailActions), as Simple does */
  actions?: boolean
}): React.JSX.Element {
  const setView = useAppStore((store) => store.setView)
  const buttons = useActionButtons(download)
  return (
    <div className="flex h-12 shrink-0 items-center gap-2 border-b-[0.5px] border-border px-5 [-webkit-app-region:drag] [&_a]:[-webkit-app-region:no-drag] [&_button]:[-webkit-app-region:no-drag] [&_label]:[-webkit-app-region:no-drag] [&_[role=button]]:[-webkit-app-region:no-drag]">
      <button
        type="button"
        onClick={() => setView({ name: 'list' })}
        className="-ml-2 flex items-center gap-1 rounded-full px-2 py-1 font-sans text-[15px] leading-none font-medium text-[var(--text-secondary)] hover:text-foreground"
      >
        <ChevronLeft className="size-4.5" />
        Downloads
      </button>
      <div className="flex-1" />
      {actions && buttons}
    </div>
  )
}

/** The download's actions, as part of its page: just under what they act on. */
export function DetailActions({
  download,
  className
}: {
  download: DownloadItem
  className?: string
}): React.JSX.Element {
  const buttons = useActionButtons(download)
  return (
    <div className={cn('flex flex-wrap items-center justify-center gap-2', className)}>
      {buttons}
    </div>
  )
}

function useActionButtons(download: DownloadItem): React.ReactNode[] {
  const { perform } = useDownloadActions()
  const { busy } = useDownloadActionsState()
  const manage = manageActions(download)
  const next = headerActions(download)

  // Resuming round-trips through the main process to re-verify the download before its status
  // flips (an ETag re-check over the network for a real download). With no feedback in between,
  // a slow check reads as the button not having registered the click: it says so until the
  // download's state moves on.
  const state = isFinished(download) ? 'finished' : `${download.status}|${download.error ?? ''}`
  const [working, setWorking] = useState<{ id: ActionId; state: string } | null>(null)

  const run = (id: ActionId): void => {
    if (id === 'pause' || id === 'resume' || id === 'retry') setWorking({ id, state })
    void perform(id, [download]).then((done) => done || setWorking(null))
  }

  const button = (
    id: ActionId,
    variant: 'default' | 'secondary' | 'destructive'
  ): React.ReactNode => {
    const meta = ACTION_META[id]
    const isWorking = working?.id === id && working.state === state
    // What can't be taken back: hold it down until it fills to do it; a tap asks first
    if (id === 'trash' || id === 'cancel')
      return (
        <HoldToConfirm
          key={id}
          label={meta.label}
          disabled={busy && manage.includes(id)}
          onTap={() => run(id)}
          onDone={() => void perform(id, [download], true)}
        />
      )
    return (
      <Button
        key={id}
        type="button"
        variant={variant}
        disabled={isWorking || (busy && manage.includes(id))}
        className={PILL}
        onClick={() => run(id)}
      >
        {isWorking && meta.working ? meta.working : meta.label}
      </Button>
    )
  }

  // The main one is what the download is waiting for: Resume, Retry, Open. Never Pause (it's the
  // way to stop) nor Show in Finder (every download has it).
  const main = next.find((id) => PRIMARY_ACTIONS.includes(id))
  return [
    ...manage.map((id) => button(id, ACTION_META[id].destructive ? 'destructive' : 'secondary')),
    ...next.map((id) => button(id, id === main ? 'default' : 'secondary'))
  ]
}

const PRIMARY_ACTIONS: readonly ActionId[] = ['resume', 'retry', 'fix', 'again', 'open']
/** The page's pills, sized as the New download pill is */
const PILL = 'px-4 text-[13px]'

const HOLD_MS = 1100
/** A press shows it's being held only after this, so a tap doesn't flash the fill */
const SHOW_MS = 220
/** Let go early and the fill drains back over this */
const DRAIN_MS = 200
/** A finished hold stays full this long, so 100% is seen, before it empties */
const FULL_MS = 250

/**
 * Press and hold: the button fills from the left, and when it's full the action happens, with no
 * question asked. Let go early and it drains back, and asks in the usual dialog, as a tap or
 * Enter does. Drag off the button before letting go to back out. The button never changes size:
 * while held its label gives way to how far the hold has got.
 */
function HoldToConfirm({
  label,
  disabled,
  onTap,
  onDone
}: {
  label: string
  disabled?: boolean
  onTap: () => void
  onDone: () => void
}): React.JSX.Element {
  const ref = useRef<HTMLButtonElement>(null)
  const frame = useRef(0)
  const timer = useRef(0)
  const startedAt = useRef<number | null>(null)
  const done = useRef(false)
  const progress = useRef(0)

  const percent = useRef<HTMLSpanElement>(null)
  const paint = (value: number): void => {
    progress.current = value
    ref.current?.style.setProperty('--hold', String(value))
    if (percent.current) percent.current.textContent = `${Math.round(value * 100)}%`
  }
  /** Ends the hold and lets the fill run back to empty */
  const drain = (): void => {
    cancelAnimationFrame(frame.current)
    window.clearTimeout(timer.current)
    startedAt.current = null
    ref.current?.removeAttribute('data-holding')
    const from = progress.current
    const begun = performance.now()
    const step = (now: number): void => {
      const t = Math.min(1, Math.max(0, (now - begun) / DRAIN_MS))
      paint(from * (1 - t) ** 2)
      if (t < 1) frame.current = requestAnimationFrame(step)
    }
    if (from > 0) frame.current = requestAnimationFrame(step)
  }
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current)
      window.clearTimeout(timer.current)
    },
    []
  )

  return (
    <Button
      ref={ref}
      type="button"
      variant="destructive"
      disabled={disabled}
      title={`Hold to ${label.toLowerCase()}`}
      className={cn(PILL, 'group/hold relative overflow-hidden select-none [--hold:0]')}
      onPointerDown={(event) => {
        if (event.button !== 0) return
        event.currentTarget.setPointerCapture(event.pointerId)
        cancelAnimationFrame(frame.current)
        window.clearTimeout(timer.current)
        done.current = false
        paint(0)
        const at = performance.now()
        startedAt.current = at
        const tick = (now: number): void => {
          if (startedAt.current !== at) return
          const elapsed = now - at
          if (elapsed < SHOW_MS) {
            frame.current = requestAnimationFrame(tick)
            return
          }
          ref.current?.setAttribute('data-holding', '')
          const value = Math.min(1, (elapsed - SHOW_MS) / (HOLD_MS - SHOW_MS))
          paint(value)
          if (value < 1) {
            frame.current = requestAnimationFrame(tick)
            return
          }
          done.current = true
          startedAt.current = null
          onDone()
          timer.current = window.setTimeout(drain, FULL_MS)
        }
        frame.current = requestAnimationFrame(tick)
      }}
      onPointerUp={(event) => {
        // A finished hold has done its work; the next press starts afresh
        if (startedAt.current === null) {
          done.current = false
          return
        }
        const box = event.currentTarget.getBoundingClientRect()
        const inside =
          event.clientX >= box.left &&
          event.clientX <= box.right &&
          event.clientY >= box.top &&
          event.clientY <= box.bottom
        drain()
        if (inside) onTap()
      }}
      onPointerCancel={drain}
      onClick={(event) => {
        // A pointer press is handled above; this is Enter or Space
        if (event.detail === 0 && !done.current) onTap()
      }}
    >
      <span
        aria-hidden
        className="pointer-events-none absolute inset-0 origin-left scale-x-[var(--hold)] bg-[var(--color-danger)] opacity-25"
      />
      <span className="relative transition-opacity duration-150 group-data-[holding]/hold:opacity-0">
        {label}
      </span>
      {/* How far the hold has got, 0 to 100%: shown in the label's place, so the button keeps
          its size and nothing beside it moves */}
      <span
        ref={percent}
        aria-hidden
        className="pointer-events-none absolute inset-0 flex items-center justify-center tabular-nums opacity-0 transition-opacity duration-150 group-data-[holding]/hold:opacity-100"
      >
        0%
      </span>
    </Button>
  )
}
