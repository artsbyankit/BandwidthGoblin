import { shared } from '../utils/sharedMotion'
import { Settings } from 'lucide-react'
import { useAppStore } from '../store/useAppStore'
import { Tooltip, TooltipContent, TooltipTrigger } from './ui/tooltip'

const SHORTCUT = window.plexo.platform === 'darwin' ? '⌘,' : 'Ctrl+,'

/** Settings: one quiet round button, always the last thing at the top right of the window, on
 * every screen. */
export function SettingsButton(): React.JSX.Element {
  const openSettings = useAppStore((store) => store.openSettings)
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            type="button"
            aria-label="Settings"
            style={shared('settings')}
            onClick={() => openSettings()}
            className="vt-shared grid size-8 shrink-0 cursor-default place-items-center rounded-full text-muted-foreground transition-colors hover:bg-secondary hover:text-foreground [-webkit-app-region:no-drag]"
          >
            <Settings className="size-4" />
          </button>
        }
      />
      <TooltipContent>Settings ({SHORTCUT})</TooltipContent>
    </Tooltip>
  )
}
