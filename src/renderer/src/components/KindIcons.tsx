import {
  Cable,
  Link2,
  Magnet,
  Network,
  Newspaper,
  PlaySquare,
  Smartphone,
  Wifi
} from 'lucide-react'
import type { DownloadType } from '../utils/downloadType'
import { cn } from 'cn'

const TYPE_ICON = { youtube: PlaySquare, torrent: Magnet, direct: Link2, other: Newspaper } as const

/** What a download is (YouTube, torrent, link, Usenet), as a small icon in its type's colour. */
export function TypeIcon({
  type,
  color,
  className
}: {
  type: DownloadType
  color: string
  className?: string
}): React.JSX.Element {
  const Icon = TYPE_ICON[type]
  return (
    <Icon
      aria-hidden="true"
      className={cn('inline-block size-3.5 shrink-0', className)}
      style={{ color }}
      strokeWidth={2}
    />
  )
}

/** A phone shared over USB, whatever its driver calls the adapter (TetherKit's is "other"). */
const PHONE = /iphone|pixel|android|galaxy|phone|oneplus|xiaomi|redmi|motorola|nokia|rndis/i

/** What a network is: Wi-Fi, a cable, or a phone. */
export function NetworkIcon({
  kind,
  label,
  color,
  className,
  strokeWidth = 2
}: {
  kind: string
  label?: string
  color?: string
  className?: string
  strokeWidth?: number
}): React.JSX.Element {
  const Icon =
    kind === 'wifi'
      ? Wifi
      : kind === 'usb' || PHONE.test(label ?? '')
        ? Smartphone
        : kind === 'ethernet'
          ? Cable
          : Network
  return (
    <Icon
      aria-hidden="true"
      className={cn('inline-block size-3.5 shrink-0', className)}
      style={color ? { color } : undefined}
      strokeWidth={strokeWidth}
    />
  )
}
