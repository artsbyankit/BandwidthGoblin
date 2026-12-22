import { Switch as SwitchPrimitive } from '@base-ui/react/switch'
import { cn } from 'cn'
import { useEffect, useState } from 'react'

function Switch({
  className,
  onCheckedChange,
  ...props
}: SwitchPrimitive.Root.Props): React.JSX.Element {
  // The knob stretches as it slides, only when it's flipped: never when the switch appears.
  // A controlled switch stretches when `checked` really changes (some flip only after a round
  // trip to the main process, or not at all if it refuses), so the stretch matches the slide.
  const controlled = props.checked !== undefined
  const [moving, setMoving] = useState(false)
  const [shown, setShown] = useState(props.checked)
  if (props.checked !== shown) {
    setShown(props.checked)
    if (controlled && shown !== undefined) setMoving(true)
  }
  const [flips, setFlips] = useState(0)
  useEffect(() => {
    if (!moving) return
    const timer = window.setTimeout(() => setMoving(false), 450)
    return () => window.clearTimeout(timer)
  }, [moving, shown, flips])
  return (
    <SwitchPrimitive.Root
      data-slot="switch"
      data-moving={moving || undefined}
      className={cn(
        'peer inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full border border-transparent bg-input p-0.5 transition-colors outline-none focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 data-checked:bg-foreground dark:bg-input/80 dark:data-checked:bg-foreground',
        className
      )}
      onCheckedChange={(checked, details) => {
        if (!controlled) {
          setFlips((n) => n + 1)
          setMoving(true)
        }
        onCheckedChange?.(checked, details)
      }}
      {...props}
    >
      <SwitchPrimitive.Thumb
        data-slot="switch-thumb"
        className="pointer-events-none block size-4 rounded-full bg-white shadow-sm transition-transform duration-[420ms] ease-[cubic-bezier(0.65,0,0.35,1)] data-checked:translate-x-4 dark:data-checked:bg-black"
      />
    </SwitchPrimitive.Root>
  )
}

export { Switch }
