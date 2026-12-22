import { useState } from 'react'
import { useMotionOff } from '../store/useMotion'

/**
 * A figure that changes in place, like an odometer: only the characters that changed move. The
 * old one lifts away, softening into a blur, as the new one rises in from below. Digits line up
 * from the right, so "9.8" to "10.2" rolls each column, not the whole number.
 */
export function RollNumber({
  value,
  className
}: {
  value: string
  className?: string
}): React.JSX.Element {
  // What it last showed and what it shows now; a change starts a new roll (id restarts it)
  const [roll, setRoll] = useState({ from: value, to: value, id: 0 })
  if (roll.to !== value) setRoll({ from: roll.to, to: value, id: roll.id + 1 })
  const off = useMotionOff()
  if (off) return <span className={className}>{value}</span>

  const width = Math.max(roll.from.length, value.length)
  const now = value.padStart(width, '\u0000')
  const before = roll.from.padStart(width, '\u0000')

  return (
    <span className={`goblin-num ${className ?? ''}`}>
      {[...now].map((char, i) => {
        const old = before[i]
        const changed = roll.id > 0 && old !== char
        // A plain space can collapse inside the slot; a no-break space always keeps its width
        const shown = char === '\u0000' ? '' : char === ' ' ? '\u00a0' : char
        return (
          <span key={i} className="goblin-num-slot">
            {/* Drawn by CSS, so the element's text is always exactly the current value */}
            {changed && old !== '\u0000' && (
              <span
                key={`o${roll.id}`}
                aria-hidden
                className="goblin-num-out"
                data-c={old === ' ' ? '\u00a0' : old}
              />
            )}
            <span
              key={`n${changed ? roll.id : 0}`}
              className={changed ? 'goblin-num-in' : undefined}
            >
              {shown}
            </span>
          </span>
        )
      })}
    </span>
  )
}
