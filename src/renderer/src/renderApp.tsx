import { StrictMode } from 'react'
import { motionOff } from './store/useMotion'
import { createRoot } from 'react-dom/client'
import App from './App'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>
)

// The intro steps aside once the app has drawn its first frame and the name has rolled in:
// Tests skip it.
const intro = document.getElementById('intro')
if (intro) {
  if (window.plexo.underTest) intro.remove()
  else
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        // Never cut the name off mid-roll: its last letter lands at about 1.25s from the
        // window's start, then a beat to read it
        const reduced = motionOff()
        const left = Math.max(0, (reduced ? 500 : 1550) - performance.now())
        setTimeout(() => {
          intro.classList.add('out')
          setTimeout(() => intro.remove(), 450)
        }, left)
      })
    )
}
