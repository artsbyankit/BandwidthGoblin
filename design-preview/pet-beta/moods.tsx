// Beta: every expression the cat pet can make, one button each. Builds into cat-moods.html.
import { createRoot } from 'react-dom/client'
import { useEffect, useRef, useState } from 'react'
import { Pet, type PetSituation } from '../../src/renderer/src/components/hero/Pet'

const MOODS: [string, string][] = [
  ['', 'Neutral'],
  ['happy', 'Happy'],
  ['wink', 'Wink'],
  ['curious', 'Curious'],
  ['surprised', 'Surprised'],
  ['sleepy', 'Sleepy'],
  ['drowsy', 'Drowsy'],
  ['yawn', 'Yawn'],
  ['worried', 'Sad'],
  ['angry', 'Angry'],
  ['grumpy', 'Grumpy'],
  ['love', 'Hearts'],
  ['shy', 'Shy'],
  ['content', 'Content'],
  ['owo', 'owo'],
  ['skeptical', 'Skeptical'],
  ['bliss', 'uwu'],
  ['@pause', 'Pause button'],
  ['@resume', 'Resume button'],
  ['@free', 'Let it be (live)']
]

// The logo (logo/cat-path.txt), drawn as a ghost over the cat in the very box the cat is drawn in
const LOGO =
  'M345 217C331 174 315 120 272 117C229 117 193 204 194 300C194 451 259 512 373 516C487 512 551 453 553 300C553 194 515 118 475 118C437 112 403 181 402 217ZM293 342L293 419C293 431 303 441 315 441C327 441 337 431 337 419L337 342C337 330 327 320 315 320C303 320 293 330 293 342ZM409 342L409 419C409 431 419 441 431 441C443 441 453 431 453 419L453 342C453 330 443 320 431 320C419 320 409 330 409 342Z'

function Board(): React.JSX.Element {
  const [pick, setPick] = useState('')
  const [count, setCount] = useState(0)
  const live = pick === '@free'
  const situation: PetSituation = pick === '@resume' ? 'paused' : ''
  const box = useRef<HTMLDivElement>(null)
  const [ghost, setGhost] = useState(true)

  // The logo at 10% over the cat, fixed (it doesn't turn with the face), to judge proportions
  useEffect(() => {
    const wrap = box.current!.querySelector<HTMLElement>('.pet-wrap')!
    const holder = document.createElement('span')
    holder.innerHTML = `<svg class="logo-ghost" viewBox="190 110 367 410" aria-hidden="true"><path fill-rule="evenodd" d="${LOGO}"/></svg>`
    const svg = holder.firstElementChild as SVGSVGElement
    wrap.append(svg)
    return () => svg.remove()
  }, [])
  useEffect(() => {
    box.current!.classList.toggle('ghost-off', !ghost)
  }, [ghost])

  // Hold the chosen face: the pet's own timers would otherwise move on from it
  useEffect(() => {
    const b = box.current!.querySelector<HTMLButtonElement>('.pet')!
    if (live) return
    const awake = pick.startsWith('@')
    const apply = (): void => {
      b.classList.toggle('awake', awake)
      if (awake) delete b.dataset.mood
      else if (b.dataset.mood !== pick) b.dataset.mood = pick
    }
    // Hold it: the cat's own timers leave the face alone
    b.dataset.hold = ''
    b.dataset.mood = '~'
    apply()
    const o = new MutationObserver(apply)
    o.observe(b, { attributes: true, attributeFilter: ['data-mood', 'class'] })
    // Keep it still and facing you while a face is chosen
    const stop = (e: MouseEvent): void => e.stopImmediatePropagation()
    window.addEventListener('mousemove', stop, true)
    b.style.setProperty('--lx', '0')
    b.style.setProperty('--ly', '0')
    return () => {
      o.disconnect()
      window.removeEventListener('mousemove', stop, true)
      delete b.dataset.hold
    }
  }, [pick, live, count])

  return (
    <div className="board">
      <div className="stagecat" ref={box}>
        <Pet ears label="Pause all" situation={situation} finishedCount={0} onPress={() => {}} />
        <span className="caption">{MOODS.find(([m]) => m === pick)?.[1]}</span>
      </div>
      <div className="chips">
        {MOODS.map(([m, name]) => (
          <button
            key={m || 'neutral'}
            className={m === pick ? 'on' : ''}
            onClick={() => {
              setPick(m)
              setCount((c) => c + 1)
            }}
          >
            {name}
          </button>
        ))}
      </div>
      <label className="ghost">
        <input type="checkbox" checked={ghost} onChange={(e) => setGhost(e.target.checked)} />
        Logo overlay (10%)
      </label>
      <p className="hint">Click the same one again to replay its animation. “Let it be” runs it as in the app: it watches the mouse and changes on its own.</p>
    </div>
  )
}

createRoot(document.getElementById('root')!).render(<Board />)
