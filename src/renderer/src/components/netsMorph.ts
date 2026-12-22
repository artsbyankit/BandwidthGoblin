/**
 * Detailed's network pill on the way to and from Simple, in stages: its words roll away and it
 * narrows into a circle around its dot, and only then does the layout switch shrink that circle
 * into nothing (main.css). Coming back, the circle grows out of a dot, then widens into the pill
 * as its words roll back in. Every stage is short.
 */

const EASE = 'cubic-bezier(0.32, 0.72, 0, 1)'

function visiblePill(): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>('[data-nets-pill]')].find(
    (el) => el.getClientRects().length > 0
  )
}

function words(pill: HTMLElement): HTMLElement[] {
  return [...pill.children].filter(
    (el): el is HTMLElement =>
      el instanceof HTMLElement &&
      !el.hasAttribute('data-nets-dots') &&
      el.getClientRects().length > 0
  )
}

/** The circle the pill becomes: as wide as it is tall, the dots in the middle. */
function circle(pill: HTMLElement): { width: string; paddingLeft: string; paddingRight: string } {
  const size = pill.offsetHeight
  const dots = pill.querySelector<HTMLElement>('[data-nets-dots]')
  const side = Math.max(0, (size - (dots?.offsetWidth ?? 0)) / 2)
  return { width: `${size}px`, paddingLeft: `${side}px`, paddingRight: '0px' }
}

/** The dots lead and the words trail off to the right, clipped, so a circle shows just the dots. */
function hold(pill: HTMLElement): void {
  Object.assign(pill.style, {
    overflow: 'hidden',
    flexWrap: 'nowrap',
    justifyContent: 'flex-start'
  })
  const dots = pill.querySelector<HTMLElement>('[data-nets-dots]')
  if (dots) dots.style.flexShrink = '0'
  words(pill).forEach((word) => (word.style.flexShrink = '0'))
}

const sleep = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms))

let closing = false
/** The pill is closing before a switch to Simple: no second switch meanwhile. */
export const pillClosing = (): boolean => closing

/** Detailed -> Simple, before the switch: words roll up and away, the pill closes to a circle. */
export async function pillToCircle(): Promise<void> {
  const pill = visiblePill()
  if (!pill) return
  closing = true
  const style = getComputedStyle(pill)
  hold(pill)
  words(pill).forEach((word, i) =>
    word.animate(
      [
        { opacity: 1, transform: 'none', filter: 'blur(0)' },
        { opacity: 0, transform: 'translateY(-0.7em)', filter: 'blur(3px)' }
      ],
      { duration: 130, delay: i * 25, easing: 'cubic-bezier(0.55, 0, 0.75, 0.3)', fill: 'forwards' }
    )
  )
  const to = circle(pill)
  pill.animate(
    [
      {
        width: `${pill.offsetWidth}px`,
        paddingLeft: style.paddingLeft,
        paddingRight: style.paddingRight
      },
      to
    ],
    { duration: 170, delay: 70, easing: EASE, fill: 'forwards' }
  )
  await sleep(240)
  closing = false
}

/** Simple -> Detailed, as the new layout is put on screen: the pill starts as a circle. */
export function pillStartAsCircle(): void {
  const pill = visiblePill()
  if (!pill) return
  const to = circle(pill)
  pill.dataset.netsCircle = ''
  hold(pill)
  Object.assign(pill.style, to)
  words(pill).forEach((word) => (word.style.opacity = '0'))
}

/** ...and once the circle has grown out of its dot, it widens into the pill as the words roll in. */
export function circleToPill(): void {
  const pill = [...document.querySelectorAll<HTMLElement>('[data-nets-pill][data-nets-circle]')][0]
  if (!pill) return
  const from = {
    width: pill.style.width,
    paddingLeft: pill.style.paddingLeft,
    paddingRight: pill.style.paddingRight
  }
  // Its own size, measured with the circle let go
  pill.style.width = ''
  pill.style.paddingLeft = ''
  pill.style.paddingRight = ''
  const style = getComputedStyle(pill)
  const to = {
    width: `${pill.offsetWidth}px`,
    paddingLeft: style.paddingLeft,
    paddingRight: style.paddingRight
  }
  delete pill.dataset.netsCircle
  const grow = pill.animate([from, to], { duration: 220, easing: EASE })
  words(pill).forEach((word, i) => {
    word.style.opacity = ''
    word.animate(
      [
        { opacity: 0, transform: 'translateY(0.7em)', filter: 'blur(3px)' },
        { opacity: 1, transform: 'none', filter: 'blur(0)' }
      ],
      {
        duration: 280,
        delay: 110 + i * 30,
        easing: 'cubic-bezier(0.16, 1, 0.3, 1)',
        fill: 'backwards'
      }
    )
  })
  void grow.finished.then(() => {
    pill.style.overflow = ''
    pill.style.flexWrap = ''
    pill.style.justifyContent = ''
    pill.style.columnGap = ''
  })
}
