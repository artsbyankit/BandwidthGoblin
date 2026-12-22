import { HEADING_ENTER_MS, RollText } from './RollText'
import { shared } from '../utils/sharedMotion'
import { Menu } from '@base-ui/react/menu'
import { Check, ChevronDown } from 'lucide-react'
import { useLayoutEffect, useRef, useState } from 'react'
import { RollNumber } from './RollNumber'
import type { DownloadFilter } from '../store/useAppStore'

const DOWNLOAD_FILTERS: { value: DownloadFilter; label: string }[] = [
  { value: 'all', label: 'All downloads' },
  { value: 'progress', label: 'In progress' },
  { value: 'finished', label: 'Finished' },
  { value: 'failed', label: 'Needs attention' }
]

export function DownloadFilterMenu({
  value,
  counts,
  onChange
}: {
  value: DownloadFilter
  counts: Record<DownloadFilter, number>
  onChange: (value: DownloadFilter) => void
}): React.JSX.Element {
  const label = DOWNLOAD_FILTERS.find((filter) => filter.value === value)!.label
  // Once a filter has been picked here, the heading rolls from the old name to the new one;
  // until then it rolls in from nothing, after the other layout's heading has gone
  const [shown, setShown] = useState(label)
  const [picked, setPicked] = useState(false)
  if (shown !== label) {
    setShown(label)
    setPicked(true)
  }
  // The heading's width slides to the new name's, so what sits after it (the slow mode switch)
  // glides to its new place instead of jumping. A shorter name waits for the old one to roll
  // out first, so the leaving letters never run over the chevron.
  const measure = useRef<HTMLSpanElement>(null)
  const [width, setWidth] = useState<{ px: number; shrink: boolean } | null>(null)
  useLayoutEffect(() => {
    const px = measure.current?.offsetWidth
    if (px === undefined) return
    setWidth((before) => (before?.px === px ? before : { px, shrink: !!before && px < before.px }))
  }, [label])
  return (
    <Menu.Root>
      <h1>
        <Menu.Trigger className="group/filter flex h-8 items-center gap-2 rounded-full px-2.5 font-sans text-[14px] leading-none font-semibold whitespace-nowrap outline-none hover:bg-secondary focus-visible:ring-2 focus-visible:ring-ring">
          {/* Rolls in from nothing once Simple's heading has faded away at its own size; its own
              layer, so it isn't crossfaded or resized (main.css) */}
          <span
            className="relative inline-block"
            style={
              width === null
                ? undefined
                : {
                    width: width.px,
                    transition: `width 0.5s cubic-bezier(0.65, 0, 0.35, 1) ${width.shrink ? '0.22s' : '0s'}`
                  }
            }
          >
            {/* The new name, unseen, to know how wide it is */}
            <span ref={measure} aria-hidden className="invisible absolute top-0 left-0">
              {label}
            </span>
            <span className="vt-shared" style={shared('list-heading-detailed')}>
              <RollText
                key={label}
                id="list-heading"
                text={label}
                enter={picked ? undefined : HEADING_ENTER_MS}
              />
            </span>
          </span>
          {/* Turns over while the menu is open */}
          <ChevronDown
            aria-hidden
            className="size-3.5 text-muted-foreground transition-transform duration-300 ease-[cubic-bezier(0.16,1,0.3,1)] group-data-[popup-open]/filter:rotate-180"
          />
        </Menu.Trigger>
      </h1>
      <Menu.Portal>
        <Menu.Positioner align="start" sideOffset={8} className="isolate z-50">
          {/* Grows out of the heading, softening in from a blur, and shrinks back into it */}
          <Menu.Popup className="w-52 origin-[var(--transform-origin)] rounded-xl border border-border bg-popover p-1.5 text-popover-foreground shadow-lg outline-none transition-[opacity,scale,filter] duration-250 ease-[cubic-bezier(0.16,1,0.3,1)] data-[ending-style]:scale-95 data-[ending-style]:opacity-0 data-[ending-style]:blur-[2px] data-[ending-style]:duration-150 data-[starting-style]:scale-95 data-[starting-style]:opacity-0 data-[starting-style]:blur-[3px] motion-reduce:transition-none">
            <Menu.RadioGroup
              value={value}
              onValueChange={onChange}
              aria-label="Filter downloads"
              className="flex flex-col gap-0.5"
            >
              {DOWNLOAD_FILTERS.map((filter, i) => (
                <Menu.RadioItem
                  key={filter.value}
                  value={filter.value}
                  label={filter.label}
                  closeOnClick
                  // The options arrive one after another
                  style={{ animationDelay: `${40 + i * 30}ms` }}
                  className="goblin-menu-item flex cursor-default items-center gap-2.5 rounded-full px-2.5 py-1.5 text-[13px] outline-none transition-colors duration-150 data-checked:bg-muted data-highlighted:bg-muted"
                >
                  <span className="size-4 shrink-0">
                    <Menu.RadioItemIndicator className="goblin-check block">
                      <Check aria-hidden className="size-4 text-primary" />
                    </Menu.RadioItemIndicator>
                  </span>
                  <span className="flex-1">{filter.label}</span>
                  <span className="font-mono text-[11.5px] text-muted-foreground tabular-nums">
                    <RollNumber value={String(counts[filter.value])} />
                  </span>
                </Menu.RadioItem>
              ))}
            </Menu.RadioGroup>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  )
}
