/**
 * Simple <-> Detailed: a part both layouts have carries the same name in each, and moves and
 * resizes from one place to the other instead of fading. Put `vt-shared` in its class and this
 * in its style (main.css). Names are used only while the switch runs (TitleBar's switchTo), so
 * nothing pays for them otherwise.
 */
export function shared(name: string): React.CSSProperties {
  return { '--vt': `vt-${name.replace(/[^a-zA-Z0-9_-]/g, '_')}` } as React.CSSProperties
}
