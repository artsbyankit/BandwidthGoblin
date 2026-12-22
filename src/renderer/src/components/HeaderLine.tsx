import { useEffect, useState } from 'react'
import { useMotionOff } from '../store/useMotion'
import { cn } from 'cn'
import { shared } from '../utils/sharedMotion'

/** Whether the line was showing last time, so a layout switch knows which way to animate it. */
let lastShown: boolean | undefined

/**
 * The hairline under the list's top bar. Detailed has it, Simple doesn't: on a layout switch it
 * draws in from the right edge, and on the way back it retracts into the right edge. Anywhere
 * else (first launch, selecting a download) it's simply there or not.
 */
export function HeaderLine({ shown }: { shown: boolean }): React.JSX.Element | null {
  const [motion] = useState<'in' | 'out' | null>(() =>
    lastShown !== undefined && lastShown !== shown ? (shown ? 'in' : 'out') : null
  )
  useEffect(() => {
    lastShown = shown
  }, [shown])
  const off = useMotionOff()
  if (!shown && (motion !== 'out' || off)) return null
  return (
    <span
      aria-hidden
      // Its own layer in a layout switch, so it animates live instead of crossfading (main.css)
      style={shared('header-line')}
      className={cn(
        'vt-shared pointer-events-none absolute inset-x-0 bottom-[-0.5px] h-[0.5px] origin-right bg-border',
        motion === 'in' && 'goblin-line-in',
        motion === 'out' && 'goblin-line-out'
      )}
    />
  )
}
