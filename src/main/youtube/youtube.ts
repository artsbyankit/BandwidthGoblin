// YouTube downloads, the BandwidthGoblin way: yt-dlp (https://github.com/yt-dlp/yt-dlp) reads
// which streams a video has; the video stream is then an ordinary HTTP download, split over every
// network like any other; the audio stream follows, and FFmpeg (https://ffmpeg.org) merges the two.
import { createHash } from 'node:crypto'
import { open, readdir, rename, rm, stat, writeFile } from 'node:fs/promises'
import { basename, dirname, extname, join } from 'node:path'
import type {
  HttpProbeResult,
  YoutubeChoice,
  YoutubeDownloadPlan,
  YoutubeProbeInfo,
  YoutubeSubtitle
} from '../../shared/types'
import {
  legacyYoutubeOutput,
  youtubeAudio,
  youtubeVideo,
  type YoutubeOutput
} from '../../shared/youtubeFormats'
import { errorText, ffmpeg, run, ytDlp } from './tools'

interface YtFormat {
  format_id: string
  url?: string
  ext?: string
  protocol?: string
  vcodec?: string
  acodec?: string
  height?: number | null
  fps?: number | null
  tbr?: number | null
  filesize?: number | null
  filesize_approx?: number | null
  format_note?: string
  language_preference?: number | null
  http_headers?: Record<string, string>
}

interface YtSubtitleFormat {
  ext?: string
  url?: string
  name?: string
}

interface YtInfo {
  id: string
  title?: string
  language?: string | null
  formats?: YtFormat[]
  subtitles?: Record<string, YtSubtitleFormat[]>
  automatic_captions?: Record<string, YtSubtitleFormat[]>
}

const HOSTS = /^(?:www\.|m\.|music\.)?(?:youtube\.com|youtube-nocookie\.com|youtu\.be)$/i
/** A stream link YouTube gave out is good for hours; a read of the video is reused for less. */
const INFO_TTL_MS = 10 * 60 * 1000
const HEIGHTS = [2160, 1440, 1080, 720, 480, 360]

/** A link to one YouTube video (not a channel or a bare playlist). */
export function isYoutubeLink(raw: string): boolean {
  let url: URL
  try {
    url = new URL(raw.trim())
  } catch {
    return false
  }
  if (!/^https?:$/.test(url.protocol) || !HOSTS.test(url.hostname)) return false
  if (/youtu\.be$/i.test(url.hostname)) return url.pathname.length > 1
  return (
    (url.pathname === '/watch' && url.searchParams.has('v')) ||
    /^\/(?:shorts|live|embed|v)\/[\w-]+/.test(url.pathname)
  )
}

const infoCache = new Map<string, { at: number; info: YtInfo }>()
/** Each entry is yt-dlp's whole answer, often a megabyte or more: only the last few are kept. */
const INFO_CACHE_MAX = 20

function remember(pageUrl: string, info: YtInfo): void {
  const now = Date.now()
  for (const [key, entry] of infoCache) if (now - entry.at >= INFO_TTL_MS) infoCache.delete(key)
  infoCache.delete(pageUrl)
  infoCache.set(pageUrl, { at: now, info })
  while (infoCache.size > INFO_CACHE_MAX) infoCache.delete(infoCache.keys().next().value!)
}

/** A promise that gives up when `signal` aborts: tool setup doesn't hold up a cancel or quit. */
function abortable<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return promise
  if (signal.aborted) return Promise.reject(signal.reason)
  return new Promise<T>((resolve, reject) => {
    const stop = (): void => reject(signal.reason)
    signal.addEventListener('abort', stop, { once: true })
    promise.then(resolve, reject).finally(() => signal.removeEventListener('abort', stop))
  })
}

async function readInfo(pageUrl: string, fresh = false, signal?: AbortSignal): Promise<YtInfo> {
  const cached = infoCache.get(pageUrl)
  if (!fresh && cached && Date.now() - cached.at < INFO_TTL_MS) return cached.info
  const binary = await abortable(ytDlp(), signal)
  let stdout: string
  try {
    ;({ stdout } = await run(
      binary,
      [
        '--no-playlist',
        '--no-warnings',
        '--dump-single-json',
        '--no-check-formats',
        // YouTube needs a JavaScript runtime to give out its streams: this app's own, as Node.
        '--js-runtimes',
        `node:${process.execPath}`,
        // Never read as an option, whatever the link
        '--',
        pageUrl
      ],
      { env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' }, timeoutMs: 180_000, signal }
    ))
  } catch (error) {
    const message = errorText(error).replace(/^ERROR:\s*/i, '')
    if (/sign in to confirm/i.test(message)) {
      throw new Error(
        'YouTube wants a sign-in for this video (it may be age- or region-restricted).'
      )
    }
    throw new Error(`YouTube: ${message}`)
  }
  const info = JSON.parse(stdout) as YtInfo
  remember(pageUrl, info)
  return info
}

/** A stream a download can fetch in ranges: plain HTTPS, not HLS/DASH manifests. */
function direct(format: YtFormat): boolean {
  return (
    Boolean(format.url) && /^https?$/.test(format.protocol ?? '') && !/-drc$/.test(format.format_id)
  )
}
const videoOnly = (f: YtFormat): boolean =>
  direct(f) && !!f.vcodec && f.vcodec !== 'none' && (!f.acodec || f.acodec === 'none')
const audioOnly = (f: YtFormat): boolean =>
  direct(f) && !!f.acodec && f.acodec !== 'none' && (!f.vcodec || f.vcodec === 'none')
const sizeOf = (f: YtFormat | undefined): number => f?.filesize ?? f?.filesize_approx ?? 0

/** At the same height, the newer codec carries more picture for its size: yt-dlp's own order. */
function codecRank(f: YtFormat): number {
  const codec = f.vcodec ?? ''
  if (codec.startsWith('av01')) return 3
  if (codec.startsWith('vp09') || codec.startsWith('vp9')) return 2
  if (codec.startsWith('avc1')) return 1
  return 0
}

/** The original-language track, as YouTube lists it, over dubs. */
function audioRank(f: YtFormat): number {
  const note = f.format_note ?? ''
  return (/original|default/i.test(note) ? 10 : 0) + (f.language_preference ?? 0)
}

function bestAudio(info: YtInfo, ext: string | null): YtFormat | undefined {
  const audio = (info.formats ?? []).filter(audioOnly)
  const fits = ext ? audio.filter((f) => f.ext === (ext === 'mp4' ? 'm4a' : ext)) : []
  return [...(fits.length ? fits : audio)].sort(
    (a, b) => audioRank(b) - audioRank(a) || (b.tbr ?? 0) - (a.tbr ?? 0)
  )[0]
}

function bestVideo(info: YtInfo, maxHeight: number): YtFormat | undefined {
  return (info.formats ?? [])
    .filter((f) => videoOnly(f) && (f.height ?? 0) <= maxHeight)
    .sort(
      (a, b) =>
        (b.height ?? 0) - (a.height ?? 0) ||
        (b.fps ?? 0) - (a.fps ?? 0) ||
        codecRank(b) - codecRank(a) ||
        (b.tbr ?? 0) - (a.tbr ?? 0)
    )[0]
}

interface Picked {
  stream: YtFormat
  audio?: YtFormat
  container: string
}

/** The best video stream at most `maxHeight` tall, of `ext` when there is one. `strict`: of
 * `ext` whenever there is one, however tall (WebM can't hold the other kinds). */
function videoFor(
  info: YtInfo,
  maxHeight: number,
  ext?: string,
  strict = false
): YtFormat | undefined {
  const any = bestVideo(info, maxHeight)
  if (!ext || !any) return any
  const fits = (info.formats ?? []).filter(
    (f) => videoOnly(f) && f.ext === ext && (f.height ?? 0) <= maxHeight
  )
  const best = fits.sort(
    (a, b) =>
      (b.height ?? 0) - (a.height ?? 0) ||
      (b.fps ?? 0) - (a.fps ?? 0) ||
      (b.tbr ?? 0) - (a.tbr ?? 0)
  )[0]
  // Only when it's as tall as the best of any kind: a sharper picture beats a fitting one.
  return best && (strict || (best.height ?? 0) >= (any.height ?? 0)) ? best : any
}

/** The audio stream to fetch: the one needing least done to it for `output`. */
function audioFor(
  info: YtInfo,
  output: YoutubeOutput,
  videoExt: string | null
): YtFormat | undefined {
  const { video, audio } = output
  const ext =
    audio === 'aac'
      ? 'mp4'
      : audio === 'opus'
        ? 'webm'
        : audio === 'original'
          ? video === 'webm'
            ? 'webm'
            : video === 'mp4' || video === 'h265'
              ? 'mp4'
              : videoExt
          : null
  return bestAudio(info, ext)
}

/** The extension of a sound-only file of `stream`, kept as YouTube sent it. */
const originalAudioExt = (stream: YtFormat): string =>
  stream.ext === 'webm' || stream.acodec === 'opus' ? 'opus' : 'm4a'

function pick(info: YtInfo, key: string, output?: YoutubeOutput): Picked {
  if (key === 'audio' || output?.video === 'none') {
    const audio = output ? audioFor(info, output, null) : bestAudio(info, null)
    if (!audio) throw new Error('This video has no audio stream to save.')
    const ext = output ? youtubeAudio(output.audio).ext || originalAudioExt(audio) : audio.ext
    return { stream: audio, container: ext ?? 'm4a' }
  }
  const height = key === 'best' ? Infinity : Number(key)
  const want = output?.video
  const video = videoFor(
    info,
    height,
    want === 'mp4' ? 'mp4' : want === 'webm' ? 'webm' : undefined,
    want === 'webm'
  )
  if (!video) {
    // Only a stream with both in it (an old or tiny video): that's the file, as tall as asked
    // when it can be.
    const muxed = (info.formats ?? [])
      .filter((f) => direct(f) && f.vcodec !== 'none' && f.acodec !== 'none')
      .sort(
        (a, b) =>
          Number((b.height ?? 0) <= height) - Number((a.height ?? 0) <= height) ||
          (b.height ?? 0) - (a.height ?? 0)
      )[0]
    if (!muxed) throw new Error('YouTube offered no stream this app can download for this video.')
    // It's H.264 and AAC, which WebM can't hold: MKV instead.
    const container = !want
      ? (muxed.ext ?? 'mp4')
      : want === 'webm'
        ? 'mkv'
        : youtubeVideo(want).ext
    return { stream: muxed, container }
  }
  if (want === 'webm' && video.ext !== 'webm') {
    throw new Error('YouTube has no WebM stream of this video at that quality.')
  }
  if (output && want) {
    const audio = audioFor(info, output, video.ext ?? null)
    return { stream: video, audio, container: youtubeVideo(want).ext }
  }
  const audio = bestAudio(info, video.ext ?? null)
  const container =
    !audio || (video.ext === 'mp4' && audio.ext === 'm4a')
      ? 'mp4'
      : video.ext === 'webm' && audio.ext === 'webm'
        ? 'webm'
        : 'mkv'
  return { stream: video, audio, container }
}

const base = (key: string): string =>
  key
    .replace(/-orig$/, '')
    .split('-')[0]
    .toLowerCase()

/** Every subtitle track the uploader made, plus YouTube's automatic captions in the video's own
 * language (and in English, translated, when there's no English track): not all 100+ languages
 * YouTube can machine-translate into. */
function subtitlesOf(info: YtInfo): YoutubeSubtitle[] {
  const manual = info.subtitles ?? {}
  const auto = info.automatic_captions ?? {}
  const tracks: YoutubeSubtitle[] = []
  for (const [key, formats] of Object.entries(manual)) {
    if (key === 'live_chat' || !subtitleFormat(formats)) continue
    tracks.push({ key, name: formats.find((f) => f.name)?.name ?? key, auto: false })
  }
  const covered = (lang: string): boolean => tracks.some((t) => base(t.key) === lang)
  const original =
    Object.keys(auto).find((key) => key.endsWith('-orig')) ??
    (info.language && auto[info.language] ? info.language : undefined)
  if (original && !covered(base(original)) && subtitleFormat(auto[original])) {
    const name = auto[original].find((f) => f.name)?.name ?? base(original)
    tracks.push({
      key: original,
      name: `${name.replace(/\s*\(.*\)$/, '')} (auto-generated)`,
      auto: true
    })
  }
  if (!covered('en') && subtitleFormat(auto['en'])) {
    tracks.push({ key: 'en', name: 'English (auto-translated)', auto: true })
  }
  return tracks
}

function subtitleFormat(formats: YtSubtitleFormat[] | undefined): YtSubtitleFormat | undefined {
  return (
    formats?.find((f) => f.ext === 'srt' && f.url) ?? formats?.find((f) => f.ext === 'vtt' && f.url)
  )
}

function choicesOf(info: YtInfo, output: YoutubeOutput): YoutubeChoice[] {
  const choices: YoutubeChoice[] = []
  const add = (key: string, label: string): void => {
    try {
      const picked = pick(info, key, output)
      const bytes = sizeOf(picked.stream) + sizeOf(picked.audio)
      choices.push({ key, label, approxBytes: bytes || null })
    } catch {
      // Not on offer for this video.
    }
  }
  if (output.video === 'none') {
    add('best', 'Best audio')
    return choices
  }
  const heights = new Set((info.formats ?? []).filter(videoOnly).map((f) => f.height ?? 0))
  const top = Math.max(0, ...heights)
  add('best', top ? `Best (${top}p)` : 'Best')
  for (const height of HEIGHTS) {
    if (height < top && [...heights].some((h) => h === height)) add(String(height), `${height}p`)
  }
  return choices
}

/** A file name with nothing Windows, macOS or Linux would refuse. */
function safeName(title: string): string {
  let name = title
    // eslint-disable-next-line no-control-regex -- control characters are refused in file names
    .replace(/[<>:"/\\|?*\u0000-\u001f]/g, '_')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/[. ]+$/, '')
  if (!name) name = 'video'
  if (/^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(name)) name = `_${name}`
  return name.slice(0, 180)
}

/** What a YouTube link would download, at `choice`: the probe of its main stream, which the
 * download then fetches over every network (see YoutubeDownloadPlan). */
export async function probeYoutube(
  pageUrl: string,
  choice: string,
  output: YoutubeOutput,
  probeStream: (url: string) => Promise<HttpProbeResult>
): Promise<HttpProbeResult> {
  const info = await readInfo(pageUrl)
  // An audio format has one quality: its best. A video one, the height asked for.
  if (output.video === 'none' || choice === 'audio') choice = 'best'
  let picked: Picked
  try {
    picked = pick(info, choice, output)
  } catch (error) {
    // That height isn't on offer in this format: the best that is.
    if (choice === 'best') throw error
    choice = 'best'
    picked = pick(info, choice, output)
  }
  const probed = await probeStream(picked.stream.url!)
  const title = info.title?.trim() || info.id
  const plan: YoutubeDownloadPlan = {
    pageUrl,
    videoId: info.id,
    formatId: picked.stream.format_id,
    output,
    container: picked.container,
    ...(picked.stream.vcodec &&
      picked.stream.vcodec !== 'none' && { videoCodec: picked.stream.vcodec }),
    ...((picked.audio?.acodec ?? picked.stream.acodec) && {
      audioCodec: picked.audio?.acodec ?? picked.stream.acodec
    }),
    ...(picked.audio && { audioFormatId: picked.audio.format_id })
  }
  // Subtitles go in as tracks of the video file: players list them by language.
  const subtitles = output.video !== 'none' ? subtitlesOf(info) : []
  if (subtitles.length > 0) plan.subtitles = subtitles
  // FFmpeg starts downloading while the user looks at the dialog, so the end doesn't wait for it.
  if (needsFinishing(plan))
    void ffmpeg().catch((error: unknown) => console.warn('[youtube]', error))
  const container = picked.container
  const youtube: YoutubeProbeInfo = {
    pageUrl,
    videoId: info.id,
    title,
    choices: choicesOf(info, output),
    choice,
    output,
    plan
  }
  return {
    ...probed,
    // The stream link runs out: a fresh one is asked of yt-dlp, not of this one (see freshStreamUrl).
    requestedUrl: probed.finalUrl,
    totalBytes: probed.totalBytes ?? (sizeOf(picked.stream) || null),
    suggestedFileName: `${safeName(title)} [${info.id}].${container}`,
    etag: null,
    youtube
  }
}

/** A new link for the plan's stream, when the one in use ran out. */
export async function freshStreamUrl(plan: YoutubeDownloadPlan): Promise<string> {
  const info = await readInfo(plan.pageUrl, true)
  const format = info.formats?.find((f) => f.format_id === plan.formatId)
  if (!format?.url) throw new Error('YouTube no longer offers this quality for the video.')
  return format.url
}

const AUDIO_CHUNK = 8 * 1024 * 1024

/** Fetches a stream whole, in ranges: YouTube slows a single unranged request to playback speed. */
async function fetchStream(format: YtFormat, path: string, signal?: AbortSignal): Promise<void> {
  // Awaited writes: a full disk or a lost drive fails the download instead of waiting forever
  const out = await open(path, 'w')
  try {
    let offset = 0
    let total = sizeOf(format) || Infinity
    while (offset < total) {
      const end = offset + AUDIO_CHUNK - 1
      const response = await fetch(format.url!, {
        headers: { ...format.http_headers, Range: `bytes=${offset}-${end}` },
        signal
      })
      if (response.status !== 206 && response.status !== 200) {
        throw new Error(`The audio stream answered ${response.status}`)
      }
      const range = /\/(\d+)$/.exec(response.headers.get('content-range') ?? '')
      if (range) total = Number(range[1])
      const body = Buffer.from(await response.arrayBuffer())
      await out.write(body)
      offset += body.length
      if (response.status === 200 || body.length === 0) break
    }
  } finally {
    await out.close()
  }
}

/** ISO 639-2 codes for the languages YouTube subtitles come in most: Matroska players such as VLC
 * read a track's language from them. Others keep YouTube's own code. */
const ISO639_2: Record<string, string> = {
  ar: 'ara',
  bn: 'ben',
  cs: 'ces',
  da: 'dan',
  de: 'deu',
  el: 'ell',
  en: 'eng',
  es: 'spa',
  fa: 'fas',
  fi: 'fin',
  fil: 'fil',
  fr: 'fra',
  gu: 'guj',
  he: 'heb',
  hi: 'hin',
  hu: 'hun',
  id: 'ind',
  it: 'ita',
  ja: 'jpn',
  kn: 'kan',
  ko: 'kor',
  ml: 'mal',
  mr: 'mar',
  ms: 'msa',
  nl: 'nld',
  no: 'nor',
  pa: 'pan',
  pl: 'pol',
  pt: 'por',
  ro: 'ron',
  ru: 'rus',
  sv: 'swe',
  ta: 'tam',
  te: 'tel',
  th: 'tha',
  tr: 'tur',
  uk: 'ukr',
  ur: 'urd',
  vi: 'vie',
  zh: 'zho'
}

/** Fetches what it can of the plan's subtitle tracks; a track that won't come is left out. */
async function fetchSubtitles(
  plan: YoutubeDownloadPlan,
  info: YtInfo,
  dir: string,
  stem: string,
  signal?: AbortSignal
): Promise<{ path: string; track: YoutubeSubtitle }[]> {
  const fetched: { path: string; track: YoutubeSubtitle }[] = []
  for (const [index, track] of (plan.subtitles ?? []).entries()) {
    const source = track.auto ? info.automatic_captions : info.subtitles
    const format = subtitleFormat(source?.[track.key])
    if (!format?.url) continue
    const path = join(dir, `.${stem}.sub${index}.${format.ext}`)
    try {
      const response = await fetch(format.url, { signal })
      if (!response.ok) throw new Error(`status ${response.status}`)
      const text = await response.text()
      if (!text.trim()) continue
      await writeFile(path, text)
      fetched.push({ path, track })
    } catch (error) {
      if (signal?.aborted) throw error
      console.warn(`[youtube] subtitles ${track.key}`, error)
    }
  }
  return fetched
}

/** What a plan is saved as. From before formats: what its streams merged into. */
function outputOf(plan: YoutubeDownloadPlan): YoutubeOutput {
  if (plan.output) return plan.output
  // A plan saved while the format was one choice.
  const legacy = legacyYoutubeOutput((plan as { format?: unknown }).format)
  if (legacy) return legacy
  if (plan.container === 'mp4' || plan.container === 'webm') {
    return { video: plan.container, audio: 'original' }
  }
  return { video: 'mkv', audio: 'original' }
}

/** Whether FFmpeg has anything to do once the stream is in: audio to add, or a format to make. */
export function needsFinishing(plan: YoutubeDownloadPlan): boolean {
  // With a format, the stream fetched is raw: it gets the container (and codec) asked for.
  const legacy = (plan as { format?: unknown }).format !== undefined
  return Boolean(plan.audioFormatId || plan.subtitles?.length || plan.output || legacy)
}

const isAac = (codec?: string): boolean => !codec || codec.startsWith('mp4a')
const isOpus = (codec?: string): boolean => !codec || codec === 'opus'

/** FFmpeg's codec arguments for `output`: what it copies and what it converts. `hevc` picks the
 * H.265 encoder: Apple's hardware one on a Mac, x265 elsewhere (and as a fallback when the
 * hardware one refuses). */
function encodeArgs(output: YoutubeOutput, plan: YoutubeDownloadPlan, hevc: string): string[] {
  const args: string[] = []
  const { video, audio } = output
  // The picture
  if (video === 'none') args.push('-vn')
  else if (video === 'h265') {
    args.push(
      '-c:v',
      hevc,
      ...(hevc === 'hevc_videotoolbox' ? ['-q:v', '60'] : ['-crf', '24', '-preset', 'medium']),
      '-tag:v',
      'hvc1'
    )
  } else args.push('-c:v', 'copy')
  // The sound
  const source = plan.audioCodec
  const bitrate = video === 'none' ? '256k' : '192k'
  // WebM holds only Opus and Vorbis: any other "original" sound is made Opus.
  if (audio === 'original' && video === 'webm' && !isOpus(source) && source !== 'vorbis')
    args.push('-c:a', 'libopus', '-b:a', '160k')
  else if (audio === 'original') args.push('-c:a', 'copy')
  else if (audio === 'aac')
    args.push(...(isAac(source) ? ['-c:a', 'copy'] : ['-c:a', 'aac', '-b:a', bitrate]))
  else if (audio === 'opus')
    args.push(...(isOpus(source) ? ['-c:a', 'copy'] : ['-c:a', 'libopus', '-b:a', '160k']))
  else if (audio === 'mp3') args.push('-c:a', 'libmp3lame', '-q:a', '0')
  else if (audio === 'flac') args.push('-c:a', 'flac')
  else args.push('-c:a', 'pcm_s16le')
  // Subtitles, in the kind the file holds
  if (video === 'mkv') args.push('-c:s', 'srt')
  else if (video === 'webm') args.push('-c:s', 'webvtt')
  else if (video !== 'none') args.push('-c:s', 'mov_text', '-movflags', '+faststart')
  return args
}

/** The temp files' names while `path` is finished: short and fixed whatever the title, so the
 * longest of them stays well inside a file system's 255-byte name limit, and the same each time,
 * so they can be found and removed after a crash (removeFinishingTemps). */
function finishingStem(path: string): string {
  return `bg-${createHash('sha1').update(basename(path)).digest('hex').slice(0, 12)}`
}

/** Removes what finishing `path` may have left beside it (a crash or a force-quit mid-way). */
export async function removeFinishingTemps(path: string): Promise<void> {
  const prefix = `.${finishingStem(path)}.`
  const names = await readdir(dirname(path)).catch(() => [] as string[])
  for (const name of names) {
    if (name.startsWith(prefix))
      await rm(join(dirname(path), name), { force: true }).catch(() => {})
  }
}

/** Once the main stream is downloaded to `path`: fetches the audio stream and subtitles when
 * there are, and has FFmpeg make the file the format asks for, in place at `path`. */
export async function finishYoutube(
  plan: YoutubeDownloadPlan,
  path: string,
  signal?: AbortSignal
): Promise<void> {
  if (!needsFinishing(plan)) return
  const output = outputOf(plan)
  const kind = output.video === 'none' ? 'audio' : 'video'
  const [tool, info] = await abortable(
    Promise.all([ffmpeg(), readInfo(plan.pageUrl, false, signal)]),
    signal
  )
  const dir = dirname(path)
  const stem = finishingStem(path)
  const audioPath = join(dir, `.${stem}.audio.part`)
  // FFmpeg picks the kind of file it writes by this name: the format asked for, whatever the
  // file was named.
  const ext = plan.container ? `.${plan.container}` : extname(path) || '.mkv'
  const finished = join(dir, `.${stem}.finishing${ext}`)
  let subtitles: { path: string; track: YoutubeSubtitle }[] = []
  try {
    if (plan.audioFormatId) {
      let audio = info.formats?.find((f) => f.format_id === plan.audioFormatId)
      if (!audio?.url) {
        audio = (await readInfo(plan.pageUrl, true, signal)).formats?.find(
          (f) => f.format_id === plan.audioFormatId
        )
      }
      if (!audio?.url) throw new Error('YouTube no longer offers this video’s audio stream.')
      try {
        await fetchStream(audio, audioPath, signal)
      } catch (error) {
        // A cached link can run out while the video downloads: one more try with a fresh one.
        if (signal?.aborted) throw error
        const fresh = (await readInfo(plan.pageUrl, true, signal)).formats?.find(
          (f) => f.format_id === plan.audioFormatId
        )
        if (!fresh?.url) throw error
        await fetchStream(fresh, audioPath, signal)
      }
    }
    if (kind === 'video') subtitles = await fetchSubtitles(plan, info, dir, stem, signal)
    // English plays by default: the uploader's own track over YouTube's automatic one.
    const own = subtitles.findIndex(({ track }) => base(track.key) === 'en' && !track.auto)
    const english = own >= 0 ? own : subtitles.findIndex(({ track }) => base(track.key) === 'en')
    const args = (hevc: string): string[] => {
      const list = ['-hide_banner', '-loglevel', 'error', '-y', '-i', path]
      const audioInput = plan.audioFormatId ? 1 : 0
      if (plan.audioFormatId) list.push('-i', audioPath)
      for (const { path: sub } of subtitles) list.push('-i', sub)
      if (kind === 'audio') {
        list.push('-map', `${audioInput}:a:0`, '-vn')
      } else {
        list.push('-map', '0:v:0', '-map', `${audioInput}:a:0?`)
        const first = plan.audioFormatId ? 2 : 1
        subtitles.forEach((_, index) => list.push('-map', `${index + first}:s:0`))
      }
      list.push(...encodeArgs(output, plan, hevc))
      subtitles.forEach(({ track }, index) => {
        const lang = base(track.key)
        list.push(
          `-metadata:s:s:${index}`,
          `language=${ISO639_2[lang] ?? lang}`,
          `-metadata:s:s:${index}`,
          `title=${track.name}`,
          `-disposition:s:${index}`,
          index === english ? 'default' : '0'
        )
      })
      list.push(finished)
      return list
    }
    const hardware = output.video === 'h265' && process.platform === 'darwin'
    try {
      await run(tool, args(hardware ? 'hevc_videotoolbox' : 'libx265'), { signal })
    } catch (error) {
      if (!hardware || signal?.aborted) throw error
      // An older Mac without the hardware encoder: the software one, slower but everywhere.
      await run(tool, args('libx265'), { signal })
    }
    if (!(await stat(finished)).size) throw new Error('FFmpeg wrote an empty file')
    await rename(finished, path)
  } catch (error) {
    const what =
      output.video === 'h265' || output.audio !== 'original'
        ? 'Converting the file'
        : 'Merging the video and audio'
    throw new Error(`${what} failed: ${errorText(error)}`)
  } finally {
    await rm(audioPath, { force: true }).catch(() => {})
    await rm(finished, { force: true }).catch(() => {})
    for (const { path: sub } of subtitles) await rm(sub, { force: true }).catch(() => {})
  }
}
