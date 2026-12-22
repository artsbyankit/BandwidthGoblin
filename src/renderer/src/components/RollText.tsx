import { useEffect, useLayoutEffect, useState } from 'react'
import { useMotionOff } from '../store/useMotion'

/** What each roll last showed, so a word that comes back in another layout rolls from it. */
const lastShown = new Map<string, string>()

const STAGGER_MS = 18
const ROLL_MS = 550
/** The old word's letters leave quicker, one after another. */
const OUT_STAGGER_MS = 12
const OUT_MS = 380
/** The list heading waits this long for the other layout's to fade away before rolling in. */
export const HEADING_ENTER_MS = 240

/**
 * Text that rolls when it changes: the old word's letters slide up out of a clipped line, one
 * after another, and once it has gone the new word's letters roll up from below. The line is
 * never showing both, so a word always arrives and leaves rather than being swapped. When the text is the same
 * as last time (or it's the first time), it's plain text and costs nothing.
 *
 * `id` ties together the places that show the same thing, such as Simple's "Downloads" heading
 * and Detailed's "All downloads": the one that appears rolls from what the other last showed.
 *
 * With `enter`, it never shows the other's word: it rolls in from nothing (after `enter` ms)
 * whenever one of its kind has been on screen before, and the old word leaves on its own.
 */
export function RollText({
  id,
  text,
  className,
  enter
}: {
  id: string
  text: string
  className?: string
  enter?: number
}): React.JSX.Element {
  const [from] = useState(() => {
    const before = lastShown.get(id)
    if (enter !== undefined) return before !== undefined ? '' : null
    return before !== undefined && before !== text ? before : null
  })
  const wait = enter ?? 0
  const [rolled, setRolled] = useState(false)
  const [done, setDone] = useState(from === null)
  const off = useMotionOff()

  useEffect(() => {
    lastShown.set(id, text)
  }, [id, text])

  useLayoutEffect(() => {
    if (from === null) return
    // Two frames: the first paints both words where they start, the second sets them going
    let second = 0
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => setRolled(true))
    })
    const end = window.setTimeout(
      () => setDone(true),
      wait + inAfter(from) + ROLL_MS + text.length * STAGGER_MS + 120
    )
    return () => {
      cancelAnimationFrame(first)
      cancelAnimationFrame(second)
      window.clearTimeout(end)
    }
  }, [from, text, wait])

  if (done || from === null || off) return <span className={className}>{text}</span>

  const letters = (word: string, place: 'out' | 'in'): React.JSX.Element => (
    <span
      aria-hidden
      className={place === 'out' ? 'goblin-roll-line' : 'goblin-roll-line goblin-roll-b'}
    >
      {[...word].map((letter, i) => (
        <span
          key={i}
          data-rolled={rolled || undefined}
          style={{
            transitionDelay: `${place === 'out' ? i * OUT_STAGGER_MS : wait + inAfter(from) + i * STAGGER_MS}ms`
          }}
        >
          {letter === ' ' ? ' ' : letter}
        </span>
      ))}
    </span>
  )

  return (
    // The longer word holds the place, so rolling out to nothing still has room to show
    <span
      className={`goblin-roll ${className ?? ''}`}
      data-hold-out={from.length > text.length || undefined}
    >
      <span className="sr-only">{text}</span>
      {letters(text, 'in')}
      {letters(from, 'out')}
    </span>
  )
}

/** When the new word starts in: once the old one has all but gone, or at once if there was none. */
function inAfter(from: string): number {
  return from.length === 0 ? 0 : OUT_MS * 0.8 + from.length * OUT_STAGGER_MS
}
