import { create } from 'zustand'

/** Simple (the default: the speed, and the pet to pause it) or Detailed (the focused download's
 * chart, networks and chunk map). Kept on this machine only. */
export type Layout = 'simple' | 'detailed'

const KEY = 'layout'

export const useLayout = create<{ layout: Layout; setLayout: (layout: Layout) => void }>((set) => ({
  // Simple for people; the e2e suite drives Detailed, the full list with every control
  layout:
    (localStorage.getItem(KEY) as Layout | null) ??
    (window.plexo.underTest ? 'detailed' : 'simple'),
  setLayout: (layout) => {
    localStorage.setItem(KEY, layout)
    set({ layout })
  }
}))
