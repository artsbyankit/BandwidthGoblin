/**
 * Whether this computer is low-end (4 cores or fewer, or 4 GB of memory or less): it starts in
 * Performance mode (see store/useMotion).
 */
const memory = (navigator as Navigator & { deviceMemory?: number }).deviceMemory
export const LOW_END = navigator.hardwareConcurrency <= 4 || (memory !== undefined && memory <= 4)

/** For a requestAnimationFrame loop: whether enough time has passed to draw again at `fps()`
 * frames a second, never faster than that even on a 120–240 Hz screen. Each frame's due time
 * follows on from the last one's, not from when it happened to be drawn, so on a 75 or 144 Hz
 * screen, whose frames don't line up with 60 a second, it still averages the full rate. */
export function frameLimiter(fps: () => number): (now: number) => boolean {
  let due = -Infinity
  return (now) => {
    const every = 1000 / fps()
    if (now < due - 1) return false
    // Far behind (the loop slept, the tab was hidden): start again from now
    due = now - due > every ? now + every : due + every
    return true
  }
}
