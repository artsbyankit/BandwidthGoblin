// "Report a problem": opens the user's own mail app with an email to the maintainer, the app's
// version, the system and its recent errors filled in. Nothing is sent in the background, and
// the app writes no log files: the errors are only kept in memory while it runs, and the user
// reads the email, adds what happened and presses Send themself.
import { app, shell } from 'electron'
import { arch, homedir, release, userInfo } from 'node:os'

export const REPORT_EMAIL = 'artsbyankit@gmail.com'

/** How many errors are kept: the newest, older ones dropped. */
const KEEP = 40
/** mailto links much longer than this, once encoded, get cut off by some mail apps (Windows'
 * the soonest). */
const MAX_BODY = process.platform === 'win32' ? 1800 : 6000

const recent: string[] = []

/** What an error line says, with nothing personal in it: the home folder becomes ~, a link loses
 * its query (download links carry tokens), and email addresses are blanked. */
function redact(text: string): string {
  const home = homedir()
  // As written, with Windows' backslashes doubled (an error that printed JSON) or turned round
  const homes = home ? [home, home.replaceAll('\\', '\\\\'), home.replaceAll('\\', '/')] : []
  let user = ''
  try {
    user = userInfo().username
  } catch {
    // No user name to hide
  }
  // Links and email addresses first: the user name is often in an address
  let out = text
    .replace(/(\b[a-z][\w+.-]*:\/\/[^\s?#"'<>]+)[?#][^\s"'<>]*/gi, '$1?…')
    .replace(/\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+\b/g, '<email>')
  for (const form of homes) out = out.split(form).join('~')
  // The user name anywhere else, such as another drive's own Users folder
  if (user.length >= 3) {
    const name = user.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    out = out.replace(new RegExp(`\\b${name}\\b`, 'gi'), '<user>')
  }
  return out
}

function describe(part: unknown): string {
  if (part instanceof Error) {
    // The message and where it came from: a few frames, not the whole stack.
    const frames = (part.stack ?? '')
      .split('\n')
      .slice(1, 4)
      .map((line) => line.trim())
    return [part.message, ...frames].join(' | ')
  }
  if (typeof part === 'string') return part
  try {
    return JSON.stringify(part)
  } catch {
    return String(part)
  }
}

/** Keeps an error for the next report. */
export function noteProblem(where: string, parts: unknown[]): void {
  const time = new Date().toISOString().slice(11, 19)
  const line = redact(`${time} [${where}] ${parts.map(describe).join(' ')}`).slice(0, 600)
  recent.push(line)
  if (recent.length > KEEP) recent.splice(0, recent.length - KEEP)
}

/** From here on, what the app logs as an error or warning, in the main process and in its
 * windows, is kept for a report too (it still goes to the console as before). */
export function watchForProblems(): void {
  for (const level of ['error', 'warn'] as const) {
    const original = console[level].bind(console)
    console[level] = (...parts: unknown[]) => {
      original(...parts)
      try {
        noteProblem(level === 'error' ? 'main' : 'main, warning', parts)
      } catch {
        // Keeping it must never break logging.
      }
    }
  }
  app.on('web-contents-created', (_event, contents) => {
    contents.on('console-message', (event) => {
      const { level, message } = event as unknown as { level?: string; message?: string }
      if (level === 'error' && message) noteProblem('window', [message])
    })
  })
}

function systemName(): string {
  if (process.platform === 'darwin') return 'macOS'
  if (process.platform === 'win32') return 'Windows'
  return process.platform === 'linux' ? 'Linux' : process.platform
}

/** The email as it opens: the user writes what happened at the top. */
export function reportBody(): string {
  const head = [
    'What happened? Write it here. Everything below helps find the cause; take out anything you',
    'would rather not share.',
    '',
    '',
    '',
    '---',
    `BandwidthGoblin ${app.getVersion()}`,
    `${systemName()} ${release()} (${arch()})`,
    `Electron ${process.versions.electron}`,
    `Language ${app.getLocale()}`,
    ''
  ]
  const errors = [...recent]
  const build = (): string =>
    [
      ...head,
      errors.length > 0
        ? `Recent errors, newest last (${errors.length}):`
        : 'No errors noted since the app started.',
      ...errors
    ].join('\n')
  // The oldest go first when it's too long for a mail link.
  while (encodeURIComponent(build()).length > MAX_BODY && errors.length > 0) errors.shift()
  return build()
}

export async function reportProblem(): Promise<void> {
  const subject = `BandwidthGoblin ${app.getVersion()}: problem report`
  const url = `mailto:${REPORT_EMAIL}?subject=${encodeURIComponent(subject)}&body=${encodeURIComponent(reportBody())}`
  await shell.openExternal(url)
}
