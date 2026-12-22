import { create } from 'zustand'
import { LOW_END } from '../utils/performance'

/**
 * Performance mode (Settings): the app keeps working and animating, but drops what costs the
 * most to draw. Blur goes (html[data-lite]), and the things drawn in a loop slow to what still
 * looks smooth: the speed chart and the network dashes at 30 frames a second, the colour glow
 * about 6 changes a second. Off, everything draws at 60 frames a second at least.
 *
 * On by default for a low-end computer (see utils/performance), off for others, until it's
 * changed in Settings. Kept on this machine only.
 *
 * The system's own Reduce motion setting goes further, for people who need it: nothing moves at
 * all (html[data-reduce-motion]).
 */
const KEY = 'performanceMode'
/** The old "Reduce motion and effects" switch: whoever had it on gets Performance mode. */
const OLD_KEY = 'reduceMotion'

const stored = localStorage.getItem(KEY)
const initial = stored !== null ? stored === '1' : localStorage.getItem(OLD_KEY) === '1' || LOW_END

const applyPerformance = (on: boolean): void => {
  document.documentElement.toggleAttribute('data-lite', on)
}
applyPerformance(initial)

/** Smoothness (Settings, under Performance mode): the most frames a second the moving parts are
 * drawn at, 60 or 120. 120 is for a fast computer with a 120 Hz or faster screen; on a 60 Hz
 * screen it looks the same as 60. Performance mode draws at 30 whatever this is. */
export type Smoothness = 60 | 120
const SMOOTH_KEY = 'smoothness'
const initialSmoothness: Smoothness = localStorage.getItem(SMOOTH_KEY) === '120' ? 120 : 60
const applySmoothness = (hz: Smoothness): void => {
  document.documentElement.toggleAttribute('data-fps120', hz === 120)
}
applySmoothness(initialSmoothness)

const system = window.matchMedia('(prefers-reduced-motion: reduce)')
const applySystem = (on: boolean): void => {
  document.documentElement.toggleAttribute('data-reduce-motion', on)
}
applySystem(system.matches)

export const useMotion = create<{
  performance: boolean
  smoothness: Smoothness
  system: boolean
  setPerformance: (on: boolean) => void
  setSmoothness: (hz: Smoothness) => void
}>((set) => ({
  performance: initial,
  smoothness: initialSmoothness,
  system: system.matches,
  setPerformance: (on) => {
    localStorage.setItem(KEY, on ? '1' : '0')
    applyPerformance(on)
    set({ performance: on })
  },
  setSmoothness: (hz) => {
    localStorage.setItem(SMOOTH_KEY, String(hz))
    applySmoothness(hz)
    set({ smoothness: hz })
  }
}))
system.addEventListener('change', () => {
  applySystem(system.matches)
  useMotion.setState({ system: system.matches })
})

/** Whether to skip motion entirely right now (the system's Reduce motion; outside React). */
export const motionOff = (): boolean => useMotion.getState().system

/** Whether to skip motion entirely, re-rendering when that changes. */
export const useMotionOff = (): boolean => useMotion((store) => store.system)

const fpsOf = (store: { performance: boolean; smoothness: Smoothness }): number =>
  store.performance ? 30 : store.smoothness

/** Frames a second for things drawn in a loop: 30 in Performance mode, otherwise the Smoothness
 * setting (60 or 120). */
export const drawFps = (): number => fpsOf(useMotion.getState())

/** drawFps, re-rendering when Performance mode or Smoothness changes. */
export const useDrawFps = (): number => useMotion(fpsOf)
