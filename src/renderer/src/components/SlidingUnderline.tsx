import { useLayoutEffect, useRef } from 'react'
import { shared } from '../utils/sharedMotion'

/**
 * A 1px line (or, with `pill`, a soft pill behind the text) under whichever option of a group is chosen ([aria-checked] or [aria-selected]),
 * that slides and stretches to the next one when the choice changes. Its parent is the group,
 * and must be `relative`. Measured from the page, so it follows fonts, counts and resizes.
 */
export function SlidingUnderline({
  name,
  pill
}: {
  name?: string
  pill?: boolean
}): React.JSX.Element {
  const ref = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    const line = ref.current
    const group = line?.parentElement
    if (!line || !group) return
    let first = true
    const place = (): void => {
      const chosen = group.querySelector<HTMLElement>(
        '[aria-checked="true"], [aria-selected="true"]'
      )
      if (!chosen) return
      // The first time it's just there; after that it moves
      line.style.transition = first ? 'none' : ''
      line.style.transform = `translateX(${chosen.offsetLeft}px)`
      line.style.width = `${chosen.offsetWidth}px`
      first = false
    }
    place()
    const resized = new ResizeObserver(place)
    resized.observe(group)
    const chose = new MutationObserver(place)
    chose.observe(group, {
      subtree: true,
      attributes: true,
      attributeFilter: ['aria-checked', 'aria-selected']
    })
    return () => {
      resized.disconnect()
      chose.disconnect()
    }
  }, [])
  return (
    <span
      ref={ref}
      aria-hidden
      className={`pointer-events-none absolute left-0 transition-[transform,width] duration-[420ms] ease-[cubic-bezier(0.65,0,0.35,1)] ${pill ? 'inset-y-0 -z-10 rounded-full bg-secondary dark:bg-[#1f1f1f]' : 'bottom-0 h-px bg-foreground'} ${name ? 'vt-shared' : ''}`}
      style={name ? shared(name) : undefined}
    />
  )
}
