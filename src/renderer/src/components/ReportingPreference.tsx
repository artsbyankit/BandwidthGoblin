import {
  Check,
  FolderTree,
  CodeXml,
  HardDrive,
  Heart,
  Minimize2,
  Network,
  Server,
  Star,
  X,
  Clapperboard
} from 'lucide-react'
import { useState } from 'react'
import { useAppStore } from '../store/useAppStore'
import { Button } from './ui/button'
import { Dialog, DialogContent, DialogTitle, DialogDescription, DialogFooter } from './ui/dialog'
import { Switch } from './ui/switch'

const REPORT_CONTENTS = [
  { sent: true, text: 'App version and system' },
  { sent: true, text: 'What went wrong' },
  { sent: false, text: 'Your links, files or downloads' },
  { sent: false, text: 'Your networks or passwords' }
]

function ReportingPreference({
  checked,
  disabled,
  change
}: {
  checked: boolean
  disabled: boolean
  change: (checked: boolean) => void
}): React.JSX.Element {
  const availability = window.plexo.initialState.reportingAvailability
  const forcedOff = availability === 'do-not-track'
  return (
    <section className="grid gap-2">
      <label className="flex items-center justify-between gap-3 font-medium">
        Send crash reports
        <Switch
          checked={!forcedOff && checked}
          disabled={forcedOff || disabled}
          onCheckedChange={change}
        />
      </label>
      <p className="text-sm text-muted-foreground">
        {forcedOff
          ? 'Your DO_NOT_TRACK setting has turned crash reports off.'
          : availability === 'unconfigured'
            ? 'Sentry isn’t set up in this build. Set SENTRY_DSN when packaging BandwidthGoblin to send reports.'
            : 'If something goes wrong, BandwidthGoblin can send a short report so it can be fixed. Your links, files and networks always stay private.'}
      </p>
      <details className="text-sm">
        <summary className="cursor-pointer font-medium">What’s sent</summary>
        <ul className="mt-2 grid gap-1">
          {REPORT_CONTENTS.map(({ sent, text }) => (
            <li key={text} className="flex items-center gap-2">
              {sent ? (
                <Check aria-label="Sent" className="size-4 text-muted-foreground" />
              ) : (
                <X aria-label="Never sent" className="size-4 text-muted-foreground" />
              )}
              {text}
            </li>
          ))}
        </ul>
        <p className="mt-2 text-muted-foreground">
          Reports go to Sentry. BandwidthGoblin asks it not to keep your IP address.
        </p>
      </details>
    </section>
  )
}

async function saveChoice(choice: boolean): Promise<void> {
  await window.plexo.updateSettings({ v1ErrorReporting: choice })
  useAppStore.setState({ v1ErrorReporting: choice })
}

export function PrivacyPage(): React.JSX.Element {
  const checked = useAppStore((s) => s.v1ErrorReporting === true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(false)
  async function change(choice: boolean): Promise<void> {
    setSaving(true)
    setError(false)
    try {
      await saveChoice(choice)
    } catch {
      setError(true)
    } finally {
      setSaving(false)
    }
  }
  return (
    <div className="grid gap-3">
      <h2 className="font-semibold">Privacy</h2>
      <ReportingPreference
        checked={checked}
        disabled={saving}
        change={(choice) => void change(choice)}
      />
      {error && <p role="alert">Couldn’t save this preference. Try again.</p>}
      <ReportProblem />
    </div>
  )
}

/** Opens the mail app with a report to the maintainer, version, system and recent errors filled
 * in. Nothing goes anywhere until the user presses Send there. */
function ReportProblem(): React.JSX.Element {
  const [failed, setFailed] = useState(false)
  return (
    <section className="mt-3 grid gap-2 border-t border-border/60 pt-4">
      <h3 className="text-[13px] font-medium">Report a problem</h3>
      <p className="text-[12.5px] leading-relaxed text-muted-foreground">
        Opens an email to the maintainer in your mail app, with the app’s version, your system and
        its recent errors filled in. Links lose their private parts and your home folder shows as ~.
        You read it and press Send yourself; nothing is sent until you do.
      </p>
      <div>
        <Button
          type="button"
          variant="secondary"
          size="sm"
          onClick={() => {
            setFailed(false)
            window.plexo.reportProblem().catch(() => setFailed(true))
          }}
        >
          Report a problem
        </Button>
      </div>
      {failed && (
        <p role="alert" className="text-[12.5px] text-[var(--color-danger)]">
          No mail app opened. Write to artsbyankit@gmail.com instead.
        </p>
      )}
    </section>
  )
}

const FEATURES = [
  {
    icon: Clapperboard,
    title: 'YouTube downloads',
    text: 'Paste a video link, pick a quality up to 4K. Subtitles in every language come along.'
  },
  {
    icon: Network,
    title: 'Every connection at once',
    text: 'Wi-Fi, Ethernet and your phone, combined into one download.'
  },
  {
    icon: FolderTree,
    title: 'Torrents, your way',
    text: 'Pick one episode from a torrent, not the whole season.'
  },
  {
    icon: Server,
    title: 'Usenet and Telegram',
    text: 'NZB files and Telegram Saved Messages, fixed and unpacked for you.'
  },
  {
    icon: Minimize2,
    title: 'Runs in the background',
    text: 'Close the window and your downloads keep going.'
  },
  {
    icon: HardDrive,
    title: 'Never run out of space',
    text: 'It checks you have room before it starts.'
  }
]

/** BandwidthGoblin is two open-source projects put together: the credit is theirs. */
const CREDITS = [
  {
    name: 'Plexo',
    by: 'Anmol Kapil',
    license: 'MIT',
    what: 'the download manager this app is: multi-network downloads, torrents, Usenet, Telegram and the whole interface.',
    links: [
      { label: 'github.com/anmolkapil/plexo', href: 'https://github.com/anmolkapil/plexo' },
      { label: 'getplexo.app', href: 'https://getplexo.app/' }
    ]
  },
  {
    name: 'yt-dlp',
    by: 'the yt-dlp contributors',
    license: 'Unlicense',
    what: 'reads which video and audio streams a YouTube video has.',
    links: [{ label: 'github.com/yt-dlp/yt-dlp', href: 'https://github.com/yt-dlp/yt-dlp' }]
  },
  {
    name: 'FFmpeg',
    by: 'the FFmpeg developers',
    license: 'LGPL/GPL',
    what: 'merges video, audio and subtitles into one file.',
    links: [{ label: 'ffmpeg.org', href: 'https://ffmpeg.org/' }]
  }
]

const SUPPORT_LINKS = [
  { icon: Star, label: 'Star Plexo', href: 'https://github.com/anmolkapil/plexo' },
  { icon: Heart, label: 'Sponsor Plexo’s author', href: 'https://github.com/sponsors/anmolkapil' },
  { icon: Star, label: 'Star yt-dlp', href: 'https://github.com/yt-dlp/yt-dlp' },
  {
    icon: CodeXml,
    label: 'BandwidthGoblin',
    href: 'https://github.com/artsbyankit/BandwidthGoblin'
  }
]

const PAGE_TITLES = ['Welcome to BandwidthGoblin', 'Help make BandwidthGoblin better', 'Credits']
const LAST_PAGE = PAGE_TITLES.length - 1

export function WelcomeDialog(): React.JSX.Element {
  const availability = window.plexo.initialState.reportingAvailability
  const [page, setPage] = useState(0)
  const [choice, setChoice] = useState(availability !== 'do-not-track')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState(false)
  async function finish(): Promise<void> {
    setSaving(true)
    try {
      await saveChoice(choice)
    } catch {
      setError(true)
      setSaving(false)
    }
  }
  return (
    <Dialog open disablePointerDismissal>
      <DialogContent
        showCloseButton={false}
        className="sm:max-w-xl max-h-[calc(100%-2rem)] overflow-y-auto"
      >
        <DialogTitle>{PAGE_TITLES[page]}</DialogTitle>
        {page === 0 && (
          <>
            <DialogDescription>
              Feed the goblin. Get your files faster. Free and open source, forever.
            </DialogDescription>
            <ul className="grid gap-x-4 gap-y-3 sm:grid-cols-2">
              {FEATURES.map(({ icon: Icon, title, text }) => (
                <li key={title} className="flex items-start gap-3">
                  <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-[var(--color-accent)]">
                    <Icon aria-hidden className="size-4" />
                  </span>
                  <span className="grid gap-0.5 text-sm">
                    <span className="font-medium">{title}</span>
                    <span className="text-muted-foreground">{text}</span>
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
        {page === 1 && (
          <>
            <ReportingPreference checked={choice} disabled={saving} change={setChoice} />
            <p className="text-sm text-muted-foreground">Change this anytime in Settings.</p>
          </>
        )}
        {page === LAST_PAGE && (
          <>
            <DialogDescription>
              BandwidthGoblin isn’t original work, and we aren’t the creators of the software in it.
              It puts a few open-source projects together in one app, and all the credit goes to the
              people who built them. The YouTube downloads and changes on top were vibe coded with
              AI, so report problems to BandwidthGoblin, not to Plexo.
            </DialogDescription>
            <ul className="grid gap-3 text-sm">
              {CREDITS.map(({ name, by, license, what, links }) => (
                <li key={name} className="grid gap-0.5">
                  <span>
                    <span className="font-medium">{name}</span>
                    <span className="text-muted-foreground">
                      {' '}
                      by {by} · {license}
                    </span>
                  </span>
                  <span className="text-muted-foreground">{what}</span>
                  <span className="flex flex-wrap gap-x-3">
                    {links.map((link) => (
                      <a
                        key={link.href}
                        href={link.href}
                        target="_blank"
                        rel="noreferrer"
                        className="font-mono text-[12px] text-[var(--color-accent)] underline-offset-2 hover:underline"
                      >
                        {link.label}
                      </a>
                    ))}
                  </span>
                </li>
              ))}
            </ul>
            <div className="flex flex-wrap gap-2">
              {SUPPORT_LINKS.map(({ icon: Icon, label, href }) => (
                <Button
                  key={label}
                  variant="outline"
                  size="sm"
                  nativeButton={false}
                  render={<a href={href} target="_blank" rel="noreferrer" />}
                >
                  <Icon aria-hidden />
                  {label}
                </Button>
              ))}
            </div>
          </>
        )}
        {error && <p role="alert">Couldn’t save your choice. Try again.</p>}
        <DialogFooter className="items-center">
          <span
            className="mr-auto flex gap-1.5"
            aria-label={`Page ${page + 1} of ${LAST_PAGE + 1}`}
          >
            {PAGE_TITLES.map((title, index) => (
              <span
                key={title}
                className={`size-1.5 rounded-full ${index === page ? 'bg-foreground' : 'bg-muted-foreground/40'}`}
              />
            ))}
          </span>
          {page > 0 && (
            <Button variant="outline" disabled={saving} onClick={() => setPage(page - 1)}>
              Back
            </Button>
          )}
          {page < LAST_PAGE ? (
            <Button onClick={() => setPage(page + 1)}>Next</Button>
          ) : (
            <Button disabled={saving} onClick={() => void finish()}>
              Start downloading
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
