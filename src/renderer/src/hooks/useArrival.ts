import { useState } from 'react'

// When the list last appeared. Cards there from the start sit still; only one added later (a new
// download) plays its arrival.
let listShownAt = 0

/** Call in a list: marks the moment it appeared. */
export function useListShown(): void {
  useState(() => {
    listShownAt = performance.now()
  })
}

/** Whether this card arrived after its list did, so should animate in. Decided once, at mount. */
export function useArrives(): boolean {
  const [arrives] = useState(() => performance.now() - listShownAt > 600)
  return arrives
}
