import type { DownloadState, FinishedDownload } from '@shared/types'

/** What a download is, for its colour: a YouTube video, a torrent, a direct link, or anything else
 * (Usenet, Telegram). */
export type DownloadType = 'youtube' | 'torrent' | 'direct' | 'other'

// googlevideo.com: a YouTube download fetches its stream from there, and that's the link it keeps
const YOUTUBE_HOSTS = /(^|\.)(youtube\.com|youtu\.be|youtube-nocookie\.com|googlevideo\.com)$/i

function isYoutube(url: string): boolean {
  try {
    return YOUTUBE_HOSTS.test(new URL(url).hostname)
  } catch {
    return false
  }
}

export function downloadType(item: DownloadState | FinishedDownload): DownloadType {
  if (item.kind === 'torrent') return 'torrent'
  if (item.kind === 'http')
    return isYoutube(('requestedUrl' in item && item.requestedUrl) || item.url)
      ? 'youtube'
      : 'direct'
  return 'other'
}

export const TYPE_LABEL: Record<DownloadType, string> = {
  youtube: 'YouTube',
  torrent: 'Torrent',
  direct: 'Direct link',
  other: 'Other'
}

/** Its colour, and a deeper second one for gradients (main.css). */
export const TYPE_COLOR: Record<DownloadType, [string, string]> = {
  youtube: ['var(--type-youtube)', 'var(--type-youtube-2)'],
  torrent: ['var(--type-torrent)', 'var(--type-torrent-2)'],
  direct: ['var(--type-direct)', 'var(--type-direct-2)'],
  other: ['var(--type-other)', 'var(--type-other-2)']
}
