/** Where the OS's minimize/maximize/close buttons are drawn over the title bar: macOS's traffic
 * lights at the left, Windows' and Linux's at the right, or none at all on a tiling window
 * manager (Hyprland, Sway, i3, niri…), which tiles and closes windows itself. */
export type WindowControls = 'left' | 'right' | 'none'

const TILING = /hyprland|sway|i3|niri|river|bspwm|dwm|qtile|awesome|xmonad|herbstluft|leftwm/i

export function windowControls(
  platform: string,
  env: Record<string, string | undefined>
): WindowControls {
  if (platform === 'darwin') return 'left'
  if (platform !== 'linux') return 'right'
  if (env.HYPRLAND_INSTANCE_SIGNATURE || env.SWAYSOCK || env.I3SOCK || env.NIRI_SOCKET)
    return 'none'
  const desktop = `${env.XDG_CURRENT_DESKTOP ?? ''}:${env.XDG_SESSION_DESKTOP ?? ''}:${env.DESKTOP_SESSION ?? ''}`
  return TILING.test(desktop) ? 'none' : 'right'
}
