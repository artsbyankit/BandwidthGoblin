// The two open-source programs YouTube downloads lean on, fetched once into the app's data folder
// the first time a YouTube link is checked, never bundled:
//   - yt-dlp (https://github.com/yt-dlp/yt-dlp, The Unlicense): reads a video's streams.
//   - FFmpeg (https://ffmpeg.org, LGPL/GPL): merges the video and audio streams into one file.
// yt-dlp also needs a JavaScript runtime for YouTube: the app's own Electron, run as Node, is it.
import { execFile } from 'node:child_process'
import { createWriteStream } from 'node:fs'
import { chmod, mkdir, readdir, rename, rm, stat, utimes } from 'node:fs/promises'
import { join } from 'node:path'
import { Readable } from 'node:stream'
import { pipeline } from 'node:stream/promises'
import { app } from 'electron'

const exe = process.platform === 'win32' ? '.exe' : ''
/** A standalone yt-dlp past this age updates itself before it's used: YouTube changes often. */
const YT_DLP_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000

function toolsDir(): string {
  return join(app.getPath('userData'), 'tools')
}

function ytDlpUrl(): string {
  const base = 'https://github.com/yt-dlp/yt-dlp/releases/latest/download/'
  const arm = process.arch === 'arm64'
  if (process.platform === 'win32') return base + (arm ? 'yt-dlp_arm64.exe' : 'yt-dlp.exe')
  if (process.platform === 'darwin') return base + 'yt-dlp_macos'
  return base + (arm ? 'yt-dlp_linux_aarch64' : 'yt-dlp_linux')
}

function ffmpegArchiveUrl(): string {
  const arm = process.arch === 'arm64'
  if (process.platform === 'darwin') {
    return `https://ffmpeg.martin-riedl.de/redirect/latest/macos/${arm ? 'arm64' : 'amd64'}/release/ffmpeg.zip`
  }
  const base = 'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/'
  if (process.platform === 'win32') {
    return base + `ffmpeg-master-latest-${arm ? 'winarm64' : 'win64'}-gpl.zip`
  }
  return base + `ffmpeg-master-latest-${arm ? 'linuxarm64' : 'linux64'}-gpl.tar.xz`
}

async function exists(path: string): Promise<boolean> {
  return stat(path).then(
    (info) => info.isFile() && info.size > 0,
    () => false
  )
}

/** Downloads `url` to `path`, whole or not at all. */
async function fetchTo(url: string, path: string): Promise<void> {
  const response = await fetch(url, { redirect: 'follow' })
  if (!response.ok || !response.body) {
    throw new Error(`Couldn’t download ${url} (status ${response.status})`)
  }
  const partial = `${path}.part`
  await pipeline(
    Readable.fromWeb(response.body as import('node:stream/web').ReadableStream),
    createWriteStream(partial)
  )
  await rename(partial, path)
}

export function run(
  file: string,
  args: string[],
  options: { env?: NodeJS.ProcessEnv; signal?: AbortSignal; timeoutMs?: number } = {}
): Promise<{ stdout: string; stderr: string }> {
  return new Promise((resolve, reject) => {
    execFile(
      file,
      args,
      {
        env: options.env ?? process.env,
        signal: options.signal,
        timeout: options.timeoutMs ?? 0,
        maxBuffer: 64 * 1024 * 1024,
        windowsHide: true
      },
      (error, stdout, stderr) => {
        if (error) {
          const detail = String(stderr || stdout || error.message)
            .trim()
            .split('\n')
            .slice(-3)
          reject(new Error(detail.join(' ') || error.message))
        } else {
          resolve({ stdout: String(stdout), stderr: String(stderr) })
        }
      }
    )
  })
}

let ytDlpReady: Promise<string> | null = null

/** The path of yt-dlp, downloaded first if it's not there yet, updated if it's old. */
export function ytDlp(): Promise<string> {
  ytDlpReady ??= (async () => {
    const path = join(toolsDir(), `yt-dlp${exe}`)
    if (!(await exists(path))) {
      await mkdir(toolsDir(), { recursive: true })
      await fetchTo(ytDlpUrl(), path)
      if (process.platform !== 'win32') await chmod(path, 0o755)
    } else if (Date.now() - (await stat(path)).mtimeMs > YT_DLP_MAX_AGE_MS) {
      // Best effort: an old yt-dlp is still better than none.
      await run(path, ['--update'], { timeoutMs: 120_000 }).catch((error: unknown) =>
        console.warn('[youtube] yt-dlp update', error)
      )
      const now = new Date()
      await utimes(path, now, now).catch(() => {})
    }
    return path
  })().catch((error: unknown) => {
    ytDlpReady = null
    throw new Error(`The YouTube downloader (yt-dlp) couldn’t be set up: ${errorText(error)}`)
  })
  return ytDlpReady
}

let ffmpegReady: Promise<string> | null = null

/** The path of FFmpeg: the one on PATH if there is one, otherwise downloaded once. */
export function ffmpeg(): Promise<string> {
  ffmpegReady ??= (async () => {
    const onPath = await run(process.platform === 'win32' ? 'where' : 'which', ['ffmpeg']).then(
      ({ stdout }) => stdout.split(/\r?\n/)[0].trim(),
      () => ''
    )
    if (onPath) return onPath
    const path = join(toolsDir(), `ffmpeg${exe}`)
    if (await exists(path)) return path
    await mkdir(toolsDir(), { recursive: true })
    const url = ffmpegArchiveUrl()
    const archive = join(toolsDir(), url.endsWith('.tar.xz') ? 'ffmpeg.tar.xz' : 'ffmpeg.zip')
    const unpacked = join(toolsDir(), 'ffmpeg-unpacked')
    await rm(unpacked, { recursive: true, force: true })
    await mkdir(unpacked, { recursive: true })
    try {
      await fetchTo(url, archive)
      if (process.platform === 'darwin') {
        await run('ditto', ['-x', '-k', archive, unpacked])
      } else {
        // bsdtar on Windows 10+ reads zips; GNU tar on Linux reads .tar.xz.
        await run('tar', [archive.endsWith('.xz') ? '-xJf' : '-xf', archive, '-C', unpacked])
      }
      const found = await findFile(unpacked, `ffmpeg${exe}`)
      if (!found) throw new Error('ffmpeg wasn’t in the archive')
      await rename(found, path)
      if (process.platform !== 'win32') await chmod(path, 0o755)
    } finally {
      await rm(unpacked, { recursive: true, force: true }).catch(() => {})
      await rm(archive, { force: true }).catch(() => {})
    }
    return path
  })().catch((error: unknown) => {
    ffmpegReady = null
    throw new Error(`FFmpeg couldn’t be set up to merge the video: ${errorText(error)}`)
  })
  return ffmpegReady
}

async function findFile(dir: string, name: string): Promise<string | null> {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name)
    if (entry.isFile() && entry.name === name) return path
    if (entry.isDirectory()) {
      const found = await findFile(path, name)
      if (found) return found
    }
  }
  return null
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}
