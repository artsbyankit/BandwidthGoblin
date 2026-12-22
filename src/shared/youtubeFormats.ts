/**
 * What a YouTube download is saved as: a video format and, apart from it, an audio format, so
 * any picture goes with any sound its file can hold. MP4, MKV and WebM with the original audio
 * keep YouTube's own streams, so they're quick; H.265 and any other audio are converted by
 * FFmpeg on this computer, which takes longer.
 */
export const YOUTUBE_VIDEO = [
  { key: 'mp4', label: 'MP4', ext: 'mp4', hint: 'plays almost anywhere' },
  { key: 'mkv', label: 'MKV', ext: 'mkv', hint: 'holds any audio and subtitles' },
  { key: 'webm', label: 'WebM', ext: 'webm', hint: 'open format, Opus audio only' },
  { key: 'h265', label: 'H.265', ext: 'mp4', hint: 'smaller file, converted on this computer' },
  { key: 'none', label: 'No video', ext: '', hint: 'just the sound' }
] as const

export const YOUTUBE_AUDIO = [
  { key: 'original', label: 'Original', ext: '', hint: 'YouTube’s own sound, not converted' },
  { key: 'aac', label: 'AAC', ext: 'm4a', hint: 'plays anywhere' },
  { key: 'mp3', label: 'MP3', ext: 'mp3', hint: 'plays anywhere, even old players' },
  { key: 'opus', label: 'Opus', ext: 'opus', hint: 'small and clear' },
  { key: 'flac', label: 'FLAC', ext: 'flac', hint: 'lossless' },
  { key: 'wav', label: 'WAV', ext: 'wav', hint: 'uncompressed, big' }
] as const

export type YoutubeVideo = (typeof YOUTUBE_VIDEO)[number]['key']
export type YoutubeAudio = (typeof YOUTUBE_AUDIO)[number]['key']
export interface YoutubeOutput {
  video: YoutubeVideo
  audio: YoutubeAudio
}

export const DEFAULT_YOUTUBE_OUTPUT: YoutubeOutput = { video: 'mp4', audio: 'original' }

export const youtubeVideo = (key: YoutubeVideo): (typeof YOUTUBE_VIDEO)[number] =>
  YOUTUBE_VIDEO.find((format) => format.key === key)!
export const youtubeAudio = (key: YoutubeAudio): (typeof YOUTUBE_AUDIO)[number] =>
  YOUTUBE_AUDIO.find((format) => format.key === key)!

/** Whether a video file of `video` can carry `audio`: WebM takes only Opus, MP4 no WAV. */
export function audioFits(video: YoutubeVideo, audio: YoutubeAudio): boolean {
  if (video === 'webm') return audio === 'original' || audio === 'opus'
  if (video === 'mp4' || video === 'h265') return audio !== 'wav'
  return true
}

/** Why `audio` can't go with `video`, for its button's tooltip. */
export function misfit(video: YoutubeVideo, audio: YoutubeAudio): string | undefined {
  if (audioFits(video, audio)) return undefined
  return video === 'webm'
    ? 'A WebM file holds only Opus sound'
    : 'An MP4 file can’t hold WAV sound: pick MKV for it'
}

/** A saved or sent value, made valid: unknown parts get the default, a misfit the original. */
export function youtubeOutputOf(value: unknown): YoutubeOutput {
  const record = (typeof value === 'object' && value) || {}
  const video = YOUTUBE_VIDEO.find((f) => f.key === (record as { video?: unknown }).video)?.key
  const audio = YOUTUBE_AUDIO.find((f) => f.key === (record as { audio?: unknown }).audio)?.key
  const output = {
    video: video ?? DEFAULT_YOUTUBE_OUTPUT.video,
    audio: audio ?? DEFAULT_YOUTUBE_OUTPUT.audio
  }
  if (!audioFits(output.video, output.audio)) output.audio = 'original'
  return output
}

/** From the single format saved before video and audio were apart. */
export function legacyYoutubeOutput(format: unknown): YoutubeOutput | undefined {
  switch (format) {
    case 'mp4':
    case 'mkv':
    case 'webm':
    case 'h265':
      return { video: format, audio: 'original' }
    case 'mp3':
    case 'opus':
    case 'flac':
    case 'wav':
      return { video: 'none', audio: format }
    case 'm4a':
      return { video: 'none', audio: 'aac' }
    default:
      return undefined
  }
}

export const sameOutput = (a: YoutubeOutput, b: YoutubeOutput): boolean =>
  a.video === b.video && a.audio === b.audio

/** "MP4", "H.265 + Opus", "MP3" (sound only): how a choice reads in a tag. */
export function outputLabel({ video, audio }: YoutubeOutput): string {
  if (video === 'none') return audio === 'original' ? 'Audio' : youtubeAudio(audio).label
  return audio === 'original'
    ? youtubeVideo(video).label
    : `${youtubeVideo(video).label} + ${youtubeAudio(audio).label}`
}

/** Whether FFmpeg converts anything, which takes a while, rather than only repackaging. */
export const converts = ({ video, audio }: YoutubeOutput): boolean =>
  video === 'h265' || audio !== 'original'

/** The Settings section the New download window's settings button opens. */
export const YOUTUBE_FORMAT_SECTION = 'settings-youtube-format'

/** One short line on what the choice costs: quick, or converted. */
export const outputHint = (output: YoutubeOutput): string =>
  converts(output)
    ? 'Converted on this computer, takes longer'
    : 'Quick: YouTube’s own streams, not converted'
