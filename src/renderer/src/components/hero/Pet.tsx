import { useEffect, useRef } from 'react'
import { drawFps, motionOff } from '../../store/useMotion'
import { frameLimiter } from '../../utils/performance'
import './pet.css'

/** What the downloads are doing, as the pet reads it. */
export type PetSituation = '' | 'paused' | 'error' | 'empty'

// The face: the two pause bars are its eyes, plus a small mouth. Brows, U-eyes, the ω and the open
// grin only fade in for a moment; the hearts replace the eyes; the triangle is Resume up close.
// Each `.f` group is a spot on a sphere (data-c: its centre), rolled by rollFace().
const NS = 'vector-effect="non-scaling-stroke"'
const FACE = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
<g class="f" data-c="6.8 10.6"><rect class="eye l" x="7" y="5" width="3.2" height="14" rx="1.6" ry="1.6" ${NS}/><path class="brow l" ${NS} d="M5.3 6.6 Q6.8 6.6 8.3 6.6"/><path class="ueye" ${NS} d="M4.9 8.8 Q4.9 12.9 6.8 12.9 Q8.7 12.9 8.7 8.8"/></g>
<g class="f" data-c="17.2 10.6"><rect class="eye r" x="13.8" y="5" width="3.2" height="14" rx="1.6" ry="1.6" ${NS}/><path class="brow r" ${NS} d="M15.7 6.6 Q17.2 6.6 18.7 6.6"/><path class="ueye" ${NS} d="M15.3 8.8 Q15.3 12.9 17.2 12.9 Q19.1 12.9 19.1 8.8"/></g>
<g class="f" data-c="12 16.1"><path class="mouth" ${NS} d="M11.1 15.5 Q12 18.1 12.9 15.5"/><path class="mw" ${NS} d="M10.4 15.6 Q10.6 17.1 11.3 16.9 Q12 16.7 12 16 Q12 16.7 12.7 16.9 Q13.4 17.1 13.6 15.6"/><path class="mo" ${NS} stroke-linejoin="round" d="M10.5 15.3 L13.5 15.3 Q13.3 17.7 12 17.7 Q10.7 17.7 10.5 15.3 Z"/></g>
<path class="play" ${NS} stroke-linejoin="round" d="M8.5 5.8 L18 12 L8.5 18.2 Z"/>
<g class="f" data-c="6.8 10.4"><path class="heart l" style="transform-origin:8.6px 10.4px" d="M8.6 12.2 C6.4 10.8 6.6 8.6 7.7 8.6 C8.2 8.6 8.5 8.9 8.6 9.3 C8.7 8.9 9 8.6 9.5 8.6 C10.6 8.6 10.8 10.8 8.6 12.2 Z"/></g>
<g class="f" data-c="17.2 10.4"><path class="heart r" style="transform-origin:15.4px 10.4px" d="M15.4 12.2 C13.2 10.8 13.4 8.6 14.5 8.6 C15 8.6 15.3 8.9 15.4 9.3 C15.5 8.9 15.8 8.6 16.3 8.6 C17.4 8.6 17.6 10.8 15.4 12.2 Z"/></g>
</svg>`

const ICON = {
  drop: '<svg width="9" height="12" viewBox="0 0 9 12"><path d="M4.5 0.8 C3 3.6 1.2 5.6 1.2 7.6 a3.3 3.3 0 0 0 6.6 0 C7.8 5.6 6 3.6 4.5 0.8 Z" fill="currentColor"/></svg>',
  anger:
    '<svg width="13" height="13" viewBox="0 0 13 13" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M2 5 Q5 5 5 2"/><path d="M8 2 Q8 5 11 5"/><path d="M11 8 Q8 8 8 11"/><path d="M5 11 Q5 8 2 8"/></svg>',
  heart:
    '<svg width="11" height="10" viewBox="0 0 11 10"><path d="M5.5 9 C1.5 6.4 0.8 3.6 2.2 2 C3.4 0.8 5 1.4 5.5 2.8 C6 1.4 7.6 0.8 8.8 2 C10.2 3.6 9.5 6.4 5.5 9 Z" fill="currentColor"/></svg>'
}

const GESTURES: [string, number][] = [
  ['curious', 1800],
  ['wink', 900],
  ['happy', 1300],
  ['look', 1600],
  ['look', 1600],
  ['grumpy', 1100],
  ['content', 1500],
  ['owo', 1600],
  ['skeptical', 1700],
  ['bliss', 1800]
]

// The logo's outline (design-preview/logo/cat-path.txt): a start point, then cubic segments
// [c1x, c1y, c2x, c2y, x, y]. The last one closes the notch between the ears.
const CAT_START = [345, 217]
const CAT_SEGMENTS = [
  [331, 174, 315, 120, 272, 117],
  [229, 117, 193, 204, 194, 300],
  [194, 451, 259, 512, 373, 516],
  [487, 512, 551, 453, 553, 300],
  [553, 194, 515, 118, 475, 118],
  [437, 112, 403, 181, 402, 217],
  // the straight line between the ears, as in the logo
  [383, 217, 364, 217, 345, 217]
]
const CX = 373.5
const CY = 336
const CR = 180

/** The same segments drawn as a circle: each anchor moved onto the circle at its own angle,
 * each segment an arc between them. What the cat folds into up close. */
const CIRCLE = (() => {
  const angle = (x: number, y: number): number => Math.atan2(y - CY, x - CX)
  const at = (t: number): number[] => [CX + Math.cos(t) * CR, CY + Math.sin(t) * CR]
  let a0 = angle(CAT_START[0], CAT_START[1])
  const start = at(a0)
  const segments = CAT_SEGMENTS.map((seg) => {
    let a1 = angle(seg[4], seg[5])
    // Go round the same way as the outline does (counterclockwise on screen)
    while (a1 > a0) a1 -= Math.PI * 2
    if (a0 - a1 > Math.PI * 1.5) a1 += Math.PI * 2
    const k = (4 / 3) * Math.tan((a1 - a0) / 4) * CR
    const p0 = at(a0)
    const p1 = at(a1)
    const c1 = [p0[0] - Math.sin(a0) * k, p0[1] + Math.cos(a0) * k]
    const c2 = [p1[0] + Math.sin(a1) * k, p1[1] - Math.cos(a1) * k]
    a0 = a1
    return [...c1, ...c2, ...p1]
  })
  return { start, segments }
})()

/** The cat's outline turned by the face's yaw and pitch: points high on the head (the ears)
 * slide with the turn and the far ear narrows; `fold` (0 to 1) morphs it into a circle. */
function catShape(
  yaw: number,
  pitch: number,
  fold: number,
  map: (x: number, y: number) => [number, number] = (x, y) => [x, y]
): string {
  const move = (x: number, y: number, cx: number, cy: number): string => {
    // How much of an ear this point is: 1 at the tips, 0 from the cheeks down
    const w = Math.max(0, Math.min(1, (250 - y) / 130))
    const side = x < CX ? -1 : 1
    const earCenter = side < 0 ? 270 : 476
    x = earCenter + (x - earCenter) * (1 + side * yaw * 0.3 * w)
    x += yaw * 38 * w
    y += -pitch * 30 * w
    const [mx, my] = map(x + (cx - x) * fold, y + (cy - y) * fold)
    return `${mx.toFixed(1)} ${my.toFixed(1)}`
  }
  let d = `M${move(CAT_START[0], CAT_START[1], CIRCLE.start[0], CIRCLE.start[1])}`
  CAT_SEGMENTS.forEach((seg, i) => {
    const c = CIRCLE.segments[i]
    d += `C${move(seg[0], seg[1], c[0], c[1])} ${move(seg[2], seg[3], c[2], c[3])} ${move(seg[4], seg[5], c[4], c[5])}`
  })
  return d + 'Z'
}

const reducedMotion = (): boolean => motionOff()

/**
 * The pause button as a small pet. Left alone it's a face with moods of its own (and of the
 * downloads: sleepy while paused, sad on a link problem, angry when that keeps happening, hearts
 * when one finishes); it watches the cursor some of the time, and shies away when you come for it.
 * Up close it turns back into the pause (or, while paused, the play) button.
 */
export function Pet({
  label,
  situation,
  finishedCount,
  historyLoaded = true,
  size = 'lg',
  ears = false,
  onPress
}: {
  label: string
  situation: PetSituation
  /** Goes up when a download finishes: it's pleased. */
  finishedCount: number
  /** False until finished downloads have been listed: the count rising before then isn't news. */
  historyLoaded?: boolean
  size?: 'lg' | 'md'
  /** Beta (design-preview only): the two cat ears from the logo, on the same sphere as the face. */
  ears?: boolean
  onPress: () => void
}): React.JSX.Element {
  const ref = useRef<HTMLButtonElement>(null)
  const situationRef = useRef(situation)
  const earsRef = useRef(ears)
  const api = useRef<{
    feel: (mood: string, ms: number) => void
    situation: (now: PetSituation, was: PetSituation) => void
  } | null>(null)

  useEffect(() => {
    const b = ref.current!
    b.innerHTML = FACE
    // Beta: the whole button becomes the logo's cat, one silhouette with one outline, so there
    // is no seam between ears and head. The ears follow the face's 3D turn (the near one widens,
    // both slide with the gaze), and fold down into a round head up close, when the face becomes
    // the pause button.
    let catSvg: SVGSVGElement | null = null
    let catPath: SVGPathElement | null = null
    let fold = 0
    let vfold = 0
    if (earsRef.current) {
      const holder = document.createElement('span')
      holder.innerHTML = `<svg class="pet-cat" viewBox="190 110 367 410" aria-hidden="true"><path/></svg>`
      catSvg = holder.firstElementChild as SVGSVGElement
      catPath = catSvg.querySelector('path')
      b.parentElement!.prepend(catSvg)
      b.classList.add('pet-has-cat')
    }
    const timers = new Set<ReturnType<typeof setTimeout>>()
    const later = (fn: () => void, ms: number): void => {
      const t = setTimeout(() => {
        timers.delete(t)
        fn()
      }, ms)
      timers.add(t)
    }
    const intervals: ReturnType<typeof setInterval>[] = []
    let raf = 0
    let alive = true

    let mood = ''
    let moodUntil = 0
    let lastMove = performance.now()
    let errorsInARow = 0
    let faceUntil = 0
    let watching = true
    let pull: { ux: number; uy: number; reach: number; k: number } | null = null
    let ox = 0
    let oy = 0

    const isAwake = (): boolean => b.classList.contains('awake')
    const setMood = (m: string): void => {
      // Unchanged: no write, so the mood observer and the [data-mood] styles aren't stirred
      if (!isAwake() && !held() && b.dataset.mood !== m) b.dataset.mood = m
    }
    let running = false
    // The sphere only animates while it's moving: once settled, the loop sleeps until woken
    const kick = (): void => {
      if (running || !alive) return
      running = true
      last = performance.now()
      raf = requestAnimationFrame(frame)
    }
    // data-hold: someone else (the mood board) chose the face; its own timers leave it be, and
    // it looks straight ahead
    const held = (): boolean => b.dataset.hold !== undefined
    const gaze = (axis: 'x' | 'y', value: number): void => {
      // With reduced motion the face stays front-on: no turning after the cursor or on its own
      b.style.setProperty(`--l${axis}`, String(held() || reducedMotion() ? 0 : value))
      kick()
    }
    const blink = (): void => {
      b.classList.remove('blink')
      void b.offsetWidth
      b.classList.add('blink')
      later(() => b.classList.remove('blink'), 240)
    }
    const base = (): string => {
      const sit = situationRef.current
      if (sit === 'paused') return 'sleepy'
      if (sit === 'error') return errorsInARow > 1 ? 'angry' : 'worried'
      return performance.now() - lastMove > 15000 ? 'sleepy' : ''
    }
    const feel = (m: string, ms: number): void => {
      mood = m
      moodUntil = performance.now() + ms
      setMood(m)
    }

    // Callouts float just outside the disc. None is the same twice: each starts a little
    // apart, after its own pause, and drifts, tilts and fades at its own pace (pet.css's --j*)
    const rand = (a: number, z: number): number => a + Math.random() * (z - a)
    const say = (cls: string, html: string, dx = 0): void => {
      if (!b.offsetParent || reducedMotion()) return
      const c = document.createElement('span')
      c.className = 'pet-callout ' + cls
      c.innerHTML = html
      c.style.marginLeft = (dx + rand(-3, 3)).toFixed(1) + 'px'
      c.style.marginTop = rand(-2, 2).toFixed(1) + 'px'
      c.style.setProperty('--jx', rand(-1, 1).toFixed(2))
      c.style.setProperty('--jy', rand(0.8, 1.3).toFixed(2))
      c.style.setProperty('--jr', rand(-14, 14).toFixed(1) + 'deg')
      c.style.setProperty('--js', rand(0.85, 1.15).toFixed(2))
      // Its shape and strength vary too: a plumper or leaner heart, a bolder anger mark
      c.style.setProperty('--jo', rand(0.7, 1).toFixed(2))
      c.style.setProperty('--shx', rand(0.88, 1.12).toFixed(2))
      c.style.setProperty('--shy', rand(0.88, 1.12).toFixed(2))
      c.style.setProperty('--sk', rand(-8, 8).toFixed(1) + 'deg')
      c.style.setProperty('--sw', rand(1.2, 1.9).toFixed(2))
      const pace = rand(0.85, 1.3)
      const delay = rand(0, 260)
      c.style.animationDelay = delay.toFixed(0) + 'ms'
      b.parentElement!.append(c)
      // Its stylesheet duration, stretched or squeezed
      const base = parseFloat(getComputedStyle(c).animationDuration) * 1000 || 1600
      c.style.animationDuration = (base * pace).toFixed(0) + 'ms'
      c.addEventListener('animationend', () => c.remove())
      later(() => c.remove(), base * pace + delay + 400)
    }
    // Two of a kind come one, then maybe another after a breath
    const pair = (cls: string, a: string, z: string, dx: number): void => {
      say(cls, a)
      if (Math.random() < 0.8) later(() => say(cls, z, dx), rand(380, 900))
    }
    let shown = ''
    // One callout per mood while it lasts: a mood that flickers off and back (a timer handing
    // it back, the mood board holding it) doesn't stack a fresh one every time
    let said = ''
    let saidAt = 0
    const observer = new MutationObserver(() => {
      // A held face turns back to front at once (its gaze was zeroed without moving it)
      if (held()) {
        b.style.setProperty('--lx', '0')
        b.style.setProperty('--ly', '0')
        kick()
      }
      const m = isAwake() ? '' : b.dataset.mood || ''
      if (m === shown) return
      shown = m
      if (!m) return
      b.style.setProperty('--pace', rand(0.85, 1.25).toFixed(2))
      b.style.setProperty('--amp', rand(0.75, 1.3).toFixed(2))
      if (m === said && performance.now() - saidAt < 2600) return
      said = m
      saidAt = performance.now()
      // The face first, the callout a moment later, never on the beat
      later(
        () => {
          if ((isAwake() ? '' : b.dataset.mood) === m) speak(m)
        },
        rand(60, 320)
      )
    })
    const speak = (m: string): void => {
      if (m === 'curious') say('pop', '?')
      else if (m === 'surprised') say('pop', '!')
      else if (m === 'worried') say('drip', ICON.drop)
      else if (m === 'angry') say('pop', ICON.anger)
      else if (m === 'content') pair('pop sparkle', '✦', '✦', -14)
      else if (m === 'owo') say('pop', '✧')
      else if (m === 'skeptical') say('pop', '…')
      else if (m === 'bliss') pair('z', '♪', '♫', -8)
      else if (m === 'love') pair('z', ICON.heart, ICON.heart, -10)
    }
    observer.observe(b, { attributes: true, attributeFilter: ['data-mood', 'class'] })

    // The face is painted on a sphere: turning it (from the gaze) moves each feature over the
    // surface and foreshortens it toward the edge, like trees on a planet.
    const R = 14.5
    const C = 12
    const feats = [...b.querySelectorAll<SVGGElement>('.f')].map((g) => {
      const [cx, cy] = g.dataset.c!.split(' ').map(Number)
      const x = cx - C
      const y = cy - C
      return { g, cx, cy, x, y, z: Math.sqrt(R * R - x * x - y * y) }
    })
    // The button's width, for the clip below: measured when it changes (the cat shrinks on short
    // windows), not read back every frame, which would force a layout after the frame's writes
    let W = b.offsetWidth
    let drawn = ''
    const resized = new ResizeObserver(() => {
      W = b.offsetWidth
      drawn = ''
      kick()
    })
    resized.observe(b)
    let yaw = 0
    let pitch = 0
    let vy = 0
    let vp = 0
    let last = performance.now()
    // 60 frames a second (30 in Performance mode), never a fast screen's 120–240: each frame
    // re-clips the button to the cat's outline, which is a repaint
    const due = frameLimiter(drawFps)
    const frame = (now: number): void => {
      if (!alive) return
      if (!due(now)) {
        raf = requestAnimationFrame(frame)
        return
      }
      // A frame's timestamp can be a little older than the moment the loop was woken: never let
      // that make a negative step, which runs every spring backwards until the cat flies off
      const dt = Math.max(0, Math.min(0.05, (now - last) / 1000))
      last = now
      const awake = isAwake()
      const still = reducedMotion()
      // The cat's head is narrower than the disc: half the turn keeps the face well inside it
      const turn = catSvg ? 0.5 : 1
      const ty = awake ? 0 : (parseFloat(b.style.getPropertyValue('--lx')) || 0) * 0.34 * turn
      const tp = awake ? 0 : (parseFloat(b.style.getPropertyValue('--ly')) || 0) * -0.3 * turn
      vy += ((ty - yaw) * 90 - vy * 14) * dt
      yaw += vy * dt
      vp += ((tp - pitch) * 90 - vp * 14) * dt
      pitch += vp * dt
      if (still) {
        yaw = ty
        pitch = tp
        vy = vp = 0
      }
      const cy = Math.cos(yaw)
      const sy = Math.sin(yaw)
      const cp = Math.cos(pitch)
      const sp = Math.sin(pitch)
      for (const f of feats) {
        const x1 = f.x * cy + f.z * sy
        const z1 = -f.x * sy + f.z * cy
        const y2 = f.y * cp - z1 * sp
        const z2 = f.y * sp + z1 * cp
        const nz = Math.max(0.001, z2 / R)
        const th = (Math.atan2(y2 / R, x1 / R) * 180) / Math.PI
        f.g.setAttribute(
          'transform',
          `translate(${C + x1} ${C + y2}) rotate(${th}) scale(${nz} 1) rotate(${-th}) translate(${-f.cx} ${-f.cy})`
        )
        f.g.style.opacity = String(Math.min(1, Math.max(0, z2 / R) * 3))
      }
      const settled =
        Math.abs(ty - yaw) < 0.001 &&
        Math.abs(tp - pitch) < 0.001 &&
        Math.abs(vy) < 0.001 &&
        Math.abs(vp) < 0.001
      let catMoving = false
      if (catSvg && catPath) {
        vfold += (((awake ? 1 : 0) - fold) * 120 - vfold * 16) * dt
        fold += vfold * dt
        if (still) {
          fold = awake ? 1 : 0
          vfold = 0
        }
        catMoving = Math.abs((awake ? 1 : 0) - fold) > 0.002 || Math.abs(vfold) > 0.002
        const f = Math.max(0, Math.min(1.1, fold))
        // Redrawn only when the shape changed enough to see: a still cat costs no repaint
        const key = `${yaw.toFixed(4)} ${pitch.toFixed(4)} ${f.toFixed(4)} ${W}`
        if (key !== drawn) {
          drawn = key
          catPath.setAttribute('d', catShape(yaw, pitch, f))
          // The face is clipped to the same outline, so no expression ever leaves the cat
          // (the box the outline is drawn in, from .pet-cat in pet.css, in button pixels)
          const map = (x: number, y: number): [number, number] => [
            W * 0.083 + ((x - 190) * W * 0.837) / 367,
            -W * 0.025 + ((y - 110) * W * 0.935) / 410
          ]
          b.style.clipPath = `path('${catShape(yaw, pitch, f, map)}')`
        }
      }
      // Up close it doesn't want to be paused: it leans a little away, eased (no jitter), and
      // drifts back when you leave
      const tx = pull && !still ? pull.ux * pull.reach : 0
      const tyy = pull && !still ? pull.uy * pull.reach : 0
      const ease = still ? 1 : 1 - Math.exp(-dt * 7)
      ox += (tx - ox) * ease
      oy += (tyy - oy) * ease
      // If the numbers ever go bad anyway, come straight home rather than off the screen
      if (!Number.isFinite(ox) || !Number.isFinite(oy) || Math.abs(ox) > 40 || Math.abs(oy) > 40) {
        ox = tx
        oy = tyy
      }
      const drifting = Math.abs(tx - ox) > 0.02 || Math.abs(tyy - oy) > 0.02
      b.style.transform =
        Math.abs(ox) < 0.02 && Math.abs(oy) < 0.02 && !pull
          ? ''
          : `translate(${ox.toFixed(2)}px, ${oy.toFixed(2)}px)`
      // The outline moves with the button in the same frame, so the two never come apart
      if (catSvg) catSvg.style.transform = b.style.transform
      // Leaning and arrived counts as settled: a cursor resting near it doesn't keep the loop
      // running (a new move wakes it again)
      if (settled && !catMoving && !drifting) {
        running = false
        return
      }
      raf = requestAnimationFrame(frame)
    }
    kick()

    const letGo = (): void => {
      kick()
      pull = null
      b.classList.remove('pull')
    }
    let pending: MouseEvent | null = null
    let moveFrame = 0
    const onMove = (e: MouseEvent): void => {
      pending = e
      if (!moveFrame)
        moveFrame = requestAnimationFrame(() => {
          moveFrame = 0
          if (pending) handleMove(pending)
          pending = null
        })
    }
    const handleMove = (e: MouseEvent): void => {
      const wasSleepy = performance.now() - lastMove > 15000
      lastMove = performance.now()
      const r = b.getBoundingClientRect()
      if (!r.width) return
      const dx = e.clientX - (r.left + r.width / 2)
      const dy = e.clientY - (r.top + r.height / 2)
      const dist = Math.hypot(dx, dy) || 1
      // Pointing at another control (the folder and cancel buttons beside it) leaves it be
      const other = (e.target as Element | null)?.closest?.('button, a, [role="button"]')
      if (dist < 110 && (!other || other === b) && performance.now() >= faceUntil) {
        if (!isAwake()) {
          b.classList.add('awake')
          delete b.dataset.mood
        }
        const k = 1 - dist / 110
        b.classList.add('pull')
        pull = { ux: -dx / dist, uy: -dy / dist, reach: 6 * (1 - Math.exp(-k * 2)), k }
        kick()
        gaze('x', 0)
        gaze('y', 0)
      } else {
        if (isAwake()) {
          b.classList.remove('awake')
          if (!held()) b.dataset.mood = mood
          later(blink, 200)
        }
        letGo()
        const reach = Math.min(1, dist / 400)
        if (watching) {
          gaze('x', (dx / dist) * 1.4 * reach)
          gaze('y', (dy / dist) * 1.0 * reach)
        }
        if (wasSleepy && !situationRef.current) {
          feel('surprised', 700)
          blink()
        }
      }
    }
    const onLeave = (): void => {
      kick()
      b.classList.remove('awake')
      letGo()
      if (!held()) b.dataset.mood = mood
      gaze('x', 0)
      gaze('y', 0)
    }
    document.addEventListener('mousemove', onMove)
    document.documentElement.addEventListener('mouseleave', onLeave)

    intervals.push(
      setInterval(() => {
        if (performance.now() > moodUntil && !held()) {
          mood = base()
          setMood(mood)
        }
      }, 400)
    )
    // z z Z while it sleeps, unhurried: a breath between each, a longer one after the Z
    let zi = 0
    const snore = (): void =>
      later(
        () => {
          if (!document.hidden && b.dataset.mood === 'sleepy' && !isAwake()) {
            const big = zi % 3 === 2
            say(big ? 'z big' : 'z', big ? 'Z' : 'z', (zi++ % 3) * 4)
          }
          snore()
        },
        zi % 3 === 0 ? rand(1600, 3200) : rand(700, 1300)
      )
    snore()
    const blinkLoop = (): void =>
      later(
        () => {
          if (mood !== 'sleepy') {
            blink()
            if (Math.random() < 0.25) later(blink, 300)
          }
          blinkLoop()
        },
        2600 + Math.random() * 3400
      )
    blinkLoop()
    // Its attention comes and goes: for a while it follows the mouse, then it amuses itself
    const attention = (): void =>
      later(
        () => {
          watching = !watching
          if (!watching && !isAwake()) {
            gaze('x', (Math.random() - 0.5) * 2.4)
            gaze('y', (Math.random() - 0.5) * 1.6)
          } else blink()
          attention()
        },
        watching ? 8000 + Math.random() * 8000 : 5000 + Math.random() * 6000
      )
    attention()
    intervals.push(
      setInterval(() => {
        if (document.hidden || watching || isAwake() || Math.random() < 0.6) return
        gaze('x', (Math.random() - 0.5) * 2.6)
        gaze('y', (Math.random() - 0.5) * 1.8)
      }, 2600)
    )
    const gestureLoop = (): void =>
      later(
        () => {
          if (
            !document.hidden &&
            !isAwake() &&
            !base() &&
            performance.now() > moodUntil &&
            !reducedMotion()
          ) {
            const [g, ms] = GESTURES[Math.floor(Math.random() * GESTURES.length)]
            if (g === 'look') {
              const side = Math.random() < 0.5 ? -1 : 1
              gaze('x', side * 1.6)
              gaze('y', (Math.random() - 0.6) * 1.2)
              later(() => {
                gaze('x', 0)
                gaze('y', 0)
              }, ms)
            } else feel(g, ms)
          }
          gestureLoop()
        },
        // Mostly it just rests: an expression only now and then, every 20–40 seconds
        20000 + Math.random() * 20000
      )
    gestureLoop()

    const onDown = (): void => {
      b.classList.remove('boop')
      void b.offsetWidth
      b.classList.add('boop')
      later(() => b.classList.remove('boop'), 400)
    }
    b.addEventListener('pointerdown', onDown)

    api.current = {
      feel,
      // Pausing sends it to sleep, resuming wakes it; link problems make it sad, then angry
      situation: (now, was) => {
        errorsInARow = now === 'error' ? errorsInARow + 1 : 0
        if (now === 'paused') {
          faceUntil = performance.now() + 1800
          b.classList.remove('awake')
          letGo()
          feel('drowsy', 900)
          later(blink, 500)
          later(() => feel('sleepy', 0), 950)
        } else if (was === 'paused' && now === '') {
          faceUntil = performance.now() + 2600
          b.classList.remove('awake')
          letGo()
          feel('yawn', 1100)
          later(blink, 1200)
          later(blink, 1500)
          later(() => feel('surprised', 400), 1150)
          later(() => feel('happy', 1100), 1650)
        } else if (now === 'error') feel(errorsInARow > 1 ? 'angry' : 'worried', 0)
        else feel('', 0)
      }
    }

    return () => {
      alive = false
      cancelAnimationFrame(raf)
      cancelAnimationFrame(moveFrame)
      timers.forEach(clearTimeout)
      intervals.forEach(clearInterval)
      observer.disconnect()
      resized.disconnect()
      document.removeEventListener('mousemove', onMove)
      document.documentElement.removeEventListener('mouseleave', onLeave)
      b.removeEventListener('pointerdown', onDown)
      b.parentElement?.querySelectorAll('.pet-callout').forEach((c) => c.remove())
      catSvg?.remove()
    }
  }, [])

  useEffect(() => {
    const was = situationRef.current
    situationRef.current = situation
    if (was !== situation) api.current?.situation(situation, was)
  }, [situation])

  // History arrives after the first paint: until it has, a rising count is the list loading,
  // not a download finishing, so it only sets where counting starts
  const seen = useRef(finishedCount)
  const loaded = useRef(false)
  useEffect(() => {
    const wasLoaded = loaded.current
    loaded.current = historyLoaded
    if (!wasLoaded) {
      seen.current = finishedCount
      return undefined
    }
    if (finishedCount > seen.current && api.current) {
      const { feel } = api.current
      feel('love', 2000)
      const t = setTimeout(() => feel(Math.random() < 0.5 ? 'shy' : 'bliss', 1600), 2000)
      seen.current = finishedCount
      return () => clearTimeout(t)
    }
    seen.current = finishedCount
    return undefined
  }, [finishedCount, historyLoaded])

  return (
    <span className="pet-wrap" data-situation={situation}>
      <button
        ref={ref}
        type="button"
        aria-label={label}
        title={label}
        className={`pet pet-${size}`}
        onClick={onPress}
      />
    </span>
  )
}
