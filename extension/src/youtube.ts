import { api } from './api'
import { CAT_PATH, CAT_VIEWBOX } from './cat'

/**
 * On YouTube: the cat in the player's controls, beside the settings cog. A click sends the video
 * to BandwidthGoblin (through the extension's background, the only thing the app takes links
 * from), opening the app if it isn't running. Nothing is sent until it's clicked.
 */

const ID = 'bandwidthgoblin-button'
const LABEL = 'Download with BandwidthGoblin'

/** The video on screen as a plain watch link, whatever page or player shows it. */
function videoUrl(): string | null {
  const url = new URL(location.href)
  const id =
    (url.pathname === '/watch' && url.searchParams.get('v')) ||
    url.pathname.match(/^\/(?:shorts|embed|live)\/([\w-]{6,})/)?.[1]
  return id ? `https://www.youtube.com/watch?v=${id}` : null
}

const STYLE = `
#${ID} { display: inline-flex; align-items: center; justify-content: center; vertical-align: top;
  opacity: 0.9; transition: opacity 0.15s, transform 0.15s; }
#${ID}:hover { opacity: 1; }
#${ID}:active { transform: scale(0.92); }
#${ID} svg { width: 22px; height: 22px; fill: #fff; filter: drop-shadow(0 0 2px rgba(0,0,0,0.35)); }
#${ID}[data-state='busy'] svg { opacity: 0.55; }
#${ID}[data-state='ok'] svg { fill: #6ee7a8; }
#${ID}[data-state='fail'] svg { fill: #ff8a80; }
`

function button(): HTMLButtonElement {
  const b = document.createElement('button')
  b.id = ID
  b.type = 'button'
  b.className = 'ytp-button'
  b.title = LABEL
  b.setAttribute('aria-label', LABEL)
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  svg.setAttribute('viewBox', CAT_VIEWBOX)
  svg.setAttribute('aria-hidden', 'true')
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path')
  path.setAttribute('d', CAT_PATH)
  path.setAttribute('fill-rule', 'evenodd')
  svg.append(path)
  b.append(svg)
  b.addEventListener('click', (event) => {
    event.stopPropagation()
    const url = videoUrl()
    if (!url || b.dataset.state === 'busy') return
    b.dataset.state = 'busy'
    b.title = 'Sending to BandwidthGoblin…'
    void api.runtime
      .sendMessage({ youtube: url })
      .then((result: unknown) => result === 'ok')
      .catch(() => false)
      .then((ok) => {
        b.dataset.state = ok ? 'ok' : 'fail'
        b.title = ok ? 'Sent to BandwidthGoblin' : 'BandwidthGoblin couldn’t take this video'
        setTimeout(() => {
          delete b.dataset.state
          b.title = LABEL
        }, 2500)
      })
  })
  return b
}

/** YouTube redraws its player as you move between videos, so the cat is put back when missing. */
function place(): void {
  const controls = document.querySelector('.ytp-right-controls')
  if (!controls || controls.querySelector(`#${ID}`) || !videoUrl()) return
  if (!document.getElementById(`${ID}-style`)) {
    const style = document.createElement('style')
    style.id = `${ID}-style`
    style.textContent = STYLE
    document.head.append(style)
  }
  controls.prepend(button())
}

place()
document.addEventListener('yt-navigate-finish', place)
// One cheap lookup a second, rather than watching every change on a page as busy as YouTube's
setInterval(place, 1000)
