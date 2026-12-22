import { SlidingUnderline } from './SlidingUnderline'
import { motionOff, useMotion } from '../store/useMotion'
import { circleToPill, pillClosing, pillStartAsCircle, pillToCircle } from './netsMorph'
import { TopSwitches } from './StatusBar'
import { SettingsButton } from './SettingsButton'
import { cn } from 'cn'
import { flushSync } from 'react-dom'
import { useLayoutEffect, useRef, useState } from 'react'
import { RollText } from './RollText'
import { useLayout, type Layout } from '../store/useLayout'
import { TITLE_BAR_HEIGHT } from '../theme'

const CONTROLS = window.plexo.windowControls

const CAT =
  'M345 217C331 174 315 120 272 117C229 117 193 204 194 300C194 451 259 512 373 516C487 512 551 453 553 300C553 194 515 118 475 118C437 112 403 181 402 217ZM293 342L293 419C293 431 303 441 315 441C327 441 337 431 337 419L337 342C337 330 327 320 315 320C303 320 293 330 293 342ZM409 342L409 419C409 431 419 441 431 441C443 441 453 431 453 419L453 342C453 330 443 320 431 320C419 320 409 330 409 342Z'

const LAYOUTS: [Layout, string][] = [
  ['simple', 'Simple'],
  ['detailed', 'Detailed']
]

/** The cat and the name, stepping down as room runs out: "BandwidthGoblin", then "BG", then the
 * cat alone. Decided from the room its row leaves it, and checked again whenever that changes. */
export function Brand(): React.JSX.Element {
  const ref = useRef<HTMLDivElement>(null)
  const full = useRef<HTMLSpanElement>(null)
  const short = useRef<HTMLSpanElement>(null)
  const [fit, setFit] = useState<'full' | 'short' | 'icon'>('full')
  useLayoutEffect(() => {
    const brand = ref.current
    const row = brand?.parentElement
    if (!brand || !row) return
    // The row's real boxes: a display:contents wrapper (the top switches) lays its children out
    // in the row itself and has no box of its own.
    const items = (parent: Element): Element[] =>
      [...parent.children].flatMap((child) =>
        getComputedStyle(child).display === 'contents' ? items(child) : [child]
      )
    const measure = (): void => {
      const style = getComputedStyle(row)
      const gap = parseFloat(style.columnGap) || 0
      let room =
        row.clientWidth -
        (parseFloat(style.paddingLeft) || 0) -
        (parseFloat(style.paddingRight) || 0)
      for (const other of items(row)) {
        // Hidden by display:none takes no room; invisible (visibility) still does
        if (other === brand || other.getClientRects().length === 0) continue
        room -= (other as HTMLElement).offsetWidth + gap
      }
      // The cat and the space after it
      const cat = 14 + 6
      const next =
        room >= cat + (full.current?.offsetWidth ?? 0)
          ? 'full'
          : room >= cat + (short.current?.offsetWidth ?? 0)
            ? 'short'
            : 'icon'
      setFit((was) => (was === next ? was : next))
    }
    const watch = new ResizeObserver(measure)
    watch.observe(row)
    for (const child of items(row)) watch.observe(child)
    measure()
    return () => watch.disconnect()
  }, [])
  const shown = fit === 'full' ? 'BandwidthGoblin' : fit === 'short' ? 'BG' : ''
  return (
    <div
      ref={ref}
      data-still="brand"
      aria-label="BandwidthGoblin"
      className="relative flex min-w-0 items-center gap-1.5 text-[13px] leading-none font-medium whitespace-nowrap text-foreground"
    >
      <svg viewBox="190 110 367 410" className="size-3.5 shrink-0" aria-hidden="true">
        <path d={CAT} fill="currentColor" fillRule="evenodd" />
      </svg>
      {shown && (
        <span aria-hidden>
          <RollText key={shown} id="brand" text={shown} />
        </span>
      )}
      {/* Unseen: how wide each would be */}
      <span ref={full} aria-hidden className="invisible absolute left-0 top-0">
        BandwidthGoblin
      </span>
      <span ref={short} aria-hidden className="invisible absolute left-0 top-0">
        BG
      </span>
    </div>
  )
}

/** The layout switch running now: a click while it plays is ignored, so a second switch never
 * starts before the first has cleaned up its marks (which the second one would have set too) */
let running: ViewTransition | null = null
const isRunning = (): boolean => running !== null
const track = (transition: ViewTransition): void => {
  running = transition
  void transition.finished.finally(() => {
    if (running === transition) running = null
  })
}

/** Performance mode's layout fade: the one running, so a quick second switch restarts it. */
let fadeTimer = 0

/** Simple / Detailed: the current one on a pill that slides between them; the other sits back. */
export function LayoutSwitch(): React.JSX.Element {
  const layout = useLayout((store) => store.layout)
  const setLayout = useLayout((store) => store.setLayout)
  // One smooth change: the speed resizes and slides, the title cross-fades into the file's name,
  // the stats card unfolds into the network list, the pet stays put while its buttons fade in
  // beside it (hero.css, ::view-transition)
  const switchTo = async (next: Layout): Promise<void> => {
    if (next === layout || isRunning() || pillClosing()) return
    const reduced = motionOff()
    if (reduced || !document.startViewTransition) {
      setLayout(next)
      return
    }
    // Performance mode: the morph between layouts captures and blends the whole window, too much
    // for a slow computer. The new layout fades in instead, which the graphics chip does alone.
    if (useMotion.getState().performance) {
      const root = document.documentElement
      window.clearTimeout(fadeTimer)
      root.removeAttribute('data-layout-fade')
      setLayout(next)
      requestAnimationFrame(() => {
        // Read layout once so a fade still running starts over instead of carrying on
        void root.offsetWidth
        root.setAttribute('data-layout-fade', '')
        fadeTimer = window.setTimeout(() => root.removeAttribute('data-layout-fade'), 260)
      })
      return
    }
    // Leaving Detailed: the network pill first closes into a circle, so the switch only has to
    // shrink a circle into a dot
    if (next === 'simple') {
      await pillToCircle()
    }
    // With nothing in progress the panel looks the same in both: it holds still, and only the
    // list beside it changes
    const panel = document.querySelector('.hero')
    if (panel && !panel.hasAttribute('data-focus'))
      document.documentElement.setAttribute('data-vt-panel', 'still')
    document.documentElement.setAttribute('data-vt-layout', '')
    // The logo and this switch stay exactly where they are: only the one on screen of each is
    // marked, before and after, so its layer has one owner and doesn't animate (main.css)
    const holdStill = (): void => {
      for (const kind of ['brand', 'switch']) {
        const all = [...document.querySelectorAll(`[data-still="${kind}"]`)]
        all.forEach((el) => el.removeAttribute('data-vt-still'))
        all.find((el) => el.getClientRects().length > 0)?.setAttribute('data-vt-still', '')
      }
    }
    holdStill()
    // New download only animates when it really changes, big pill <-> small +: the same box
    // (place and size) in both layouts and it stays perfectly still (main.css, data-vt-nd-same)
    const newDownloadBox = (): DOMRect | undefined =>
      document.querySelector('[style*="vt-new-download"]')?.getBoundingClientRect()
    const before = newDownloadBox()
    const transition = document.startViewTransition(() => {
      flushSync(() => setLayout(next))
      if (next === 'detailed') pillStartAsCircle()
      holdStill()
      const after = newDownloadBox()
      // Only a real pair resizes as one black pill; one that exists on one side just fades
      if (before && after) document.documentElement.setAttribute('data-vt-nd-pair', '')
      if (
        before &&
        after &&
        Math.abs(before.left - after.left) < 1 &&
        Math.abs(before.top - after.top) < 1 &&
        Math.abs(before.width - after.width) < 1
      )
        document.documentElement.setAttribute('data-vt-nd-same', '')
    })
    track(transition)
    void transition.finished.finally(() => {
      circleToPill()
      document.documentElement.removeAttribute('data-vt-panel')
      document.documentElement.removeAttribute('data-vt-layout')
      document.documentElement.removeAttribute('data-vt-nd-same')
      document.documentElement.removeAttribute('data-vt-nd-pair')
      document
        .querySelectorAll('[data-vt-still]')
        .forEach((el) => el.removeAttribute('data-vt-still'))
    })
    return transition.updateCallbackDone
  }
  // One stop in the tab order; the arrows move between the two and pick (the ARIA radio group)
  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>): void => {
    const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[event.key]
    if (!step) return
    event.preventDefault()
    const index = LAYOUTS.findIndex(([value]) => value === layout)
    const [next] = LAYOUTS[(index + step + LAYOUTS.length) % LAYOUTS.length]
    // The switch on screen may be another one after the change (panel <-> title bar)
    void switchTo(next).then(() =>
      requestAnimationFrame(() =>
        [...document.querySelectorAll<HTMLElement>(`[data-layout="${next}"]`)]
          .find((el) => el.getClientRects().length > 0)
          ?.focus({ preventScroll: true })
      )
    )
  }
  return (
    <div
      role="radiogroup"
      data-still="switch"
      aria-label="Layout"
      onKeyDown={onKeyDown}
      className="relative isolate ml-auto flex items-center text-[11.5px] [-webkit-app-region:no-drag]"
    >
      {LAYOUTS.map(([value, label]) => (
        <button
          key={value}
          type="button"
          role="radio"
          data-layout={value}
          aria-checked={layout === value}
          tabIndex={layout === value ? 0 : -1}
          onClick={() => void switchTo(value)}
          className={cn(
            'h-6 rounded-full px-2.5 transition-[color,filter,opacity] duration-300',
            layout === value
              ? 'text-foreground'
              : 'text-muted-foreground opacity-80 blur-[1px] hover:opacity-100 hover:blur-none focus-visible:opacity-100 focus-visible:blur-none'
          )}
        >
          {label}
        </button>
      ))}
      {/* No layer of its own: inside the switch's, so it stays under the words in a layout switch */}
      <SlidingUnderline pill />
    </div>
  )
}

/** The window's title bar on the download screens, and on the list when the window is too narrow
 * for the left panel (which carries the brand and the switch otherwise). The OS's own controls
 * sit over it (see main/index.ts): macOS's traffic lights at the left, Windows' and Linux's at the
 * right, and none on a tiling window manager such as Hyprland. */
export function TitleBar({
  className,
  settings
}: {
  className?: string
  /** Settings at the far right, where every screen keeps it */
  settings?: boolean
}): React.JSX.Element {
  const layout = useLayout((store) => store.layout)
  return (
    <div
      style={{ height: TITLE_BAR_HEIGHT }}
      className={cn(
        '@container flex shrink-0 items-center gap-3 border-b-[0.5px] border-border bg-background [-webkit-app-region:drag]',
        // The same place as the list's top bar (hero.css .hero-bar), so the logo never shifts
        CONTROLS === 'left'
          ? 'pr-5 pl-[82px]'
          : CONTROLS === 'right'
            ? 'pr-[150px] pl-[18px]'
            : 'pr-5 pl-[18px]',
        className
      )}
    >
      <Brand />
      <LayoutSwitch />
      {settings && <TopSwitches slowMode={layout === 'detailed'} />}
      {settings && <SettingsButton />}
    </div>
  )
}
