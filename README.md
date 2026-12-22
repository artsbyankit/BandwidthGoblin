<p align="center">
  <img src="build/icon.png" width="128" alt="BandwidthGoblin icon">
</p>

<h1 align="center">BandwidthGoblin</h1>

<p align="center">
  One free, open-source app for torrents, YouTube videos and other downloads.<br>
  It combines Wi-Fi, Ethernet, mobile networks and other connections to make downloads faster.
</p>

<p align="center">
  <a href="https://github.com/artsbyankit/BandwidthGoblin/releases/latest">Download</a> ·
  <a href="#credits">Credits</a> ·
  <a href="#system-requirements">Requirements</a> ·
  <a href="#features">Features</a> ·
  <a href="#troubleshooting">Troubleshooting</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#build-from-source">Build</a>
</p>

## Credits

BandwidthGoblin isn't original work, and we aren't the creators of the software in it. It combines a few open-source projects into one app, and the credit belongs to the people who built them:

- **[Plexo](https://github.com/anmolkapil/plexo)** by [Anmol Kapil](https://github.com/anmolkapil) ([getplexo.app](https://getplexo.app)), MIT license. Plexo is the whole app: multi-network downloads, torrents, Usenet, the browser extension and the interface. BandwidthGoblin is Plexo with YouTube downloading added and a new name. If you like it, [star Plexo](https://github.com/anmolkapil/plexo) and [support its author](https://ko-fi.com/I5Q128RXSP).
- **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** by the yt-dlp contributors, Unlicense. It finds a YouTube video's streams and subtitles.
- **[FFmpeg](https://ffmpeg.org)** by the FFmpeg developers, LGPL/GPL. It joins the video, audio and subtitles into one file.

Plexo itself is built on many other open-source projects, among them [Electron](https://www.electronjs.org), [React](https://react.dev), [WebTorrent](https://webtorrent.io) and the libraries listed in [package.json](package.json). Each keeps its own license.

What BandwidthGoblin adds is the glue: the YouTube downloads, a new name and look, and some fixes. That work was vibe coded, written with AI coding tools ([Claude Code](https://claude.com/claude-code)) rather than by hand, so treat it as a hobby project, not a product from Plexo's author. Problems in it are ours, not Plexo's: please report them [here](https://github.com/artsbyankit/BandwidthGoblin/issues), not to Plexo.

Neither yt-dlp nor FFmpeg ships inside BandwidthGoblin. The first time you download a YouTube video, the app downloads yt-dlp from its official GitHub releases, and an FFmpeg build from [martin-riedl.de](https://ffmpeg.martin-riedl.de) on macOS or [BtbN's FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) on Windows and Linux (see [YouTube downloads](#youtube-downloads)).

## System requirements

| System  | Versions                                                                  | Processors              | Download                                              |
| ------- | ------------------------------------------------------------------------- | ----------------------- | ----------------------------------------------------- |
| Windows | Windows 10 and 11                                                         | x64 and ARM64           | One installer (`.exe`) for both                       |
| macOS   | macOS 13 Ventura and later                                                | Apple Silicon and Intel | `.dmg` for your Mac's processor                       |
| Linux   | Current Ubuntu, Debian, Fedora, Mint, openSUSE, Arch and others like them | x64 and ARM64 (aarch64) | `.AppImage` (any distro), `.deb`, `.rpm` or `.tar.gz` |

These are the systems Electron 44, which the app is built on, supports. 32-bit Windows and Linux, and macOS 12 and older, aren't supported. On Linux, the versions are those their makers still support for free (for example Ubuntu 22.04 and newer, Debian 12 and newer). The `.AppImage` needs FUSE 2 (`libfuse2` on Ubuntu 22.04 and later); without it, use the `.deb`, `.rpm` or `.tar.gz`.

YouTube downloads also fetch yt-dlp and FFmpeg builds made for each of these systems and processors. Converting to H.265 uses the Mac's hardware encoder where there is one, and the x265 encoder everywhere else.

## Features

### Multi-network downloads

- Combine multiple internet connections for faster downloads
- Enable or disable networks during a download
- Rename networks and customize their colors
- Download file chunks in parallel across connections
- Balance chunks across connections, with faster networks handling more of the download
- Automatically adjust parallel streams to network, server and disk performance
- Race slow chunks on idle connections to avoid a slow finish
- View live speeds, time remaining and per-network progress

### YouTube downloads

- Paste a YouTube link (watch, youtu.be, Shorts, live or embed) into **New download**
- Get the highest quality yt-dlp can find (4K or more, where YouTube has it), or pick a lower resolution or audio only
- Download the video over all your selected networks, like any other file
- Get subtitles in every language the video has, built into the file as tracks you can switch in VLC or any other player, with English selected by default
- Save as MP4 or WebM, whichever fits the streams, or as MKV when the video has subtitles

The first YouTube download fetches yt-dlp (about 38 MB) and, if FFmpeg isn't already installed, FFmpeg. Both are saved in the app's data folder, and yt-dlp updates itself every week. On macOS, FFmpeg comes from [martin-riedl.de](https://ffmpeg.martin-riedl.de); on Windows and Linux, from [BtbN's FFmpeg builds](https://github.com/BtbN/FFmpeg-Builds).

Only download videos you have the right to download.

### Browser integration

- Capture downloads or send individual links to BandwidthGoblin
- Download files using your browser’s authenticated session
- Exclude websites and skip small files

### Download management

- Download direct links, magnet links, `.torrent` files and Usenet NZBs
- Select torrent files before or during a download
- Pause and resume supported downloads across restarts
- Automatically reconnect downloads after sleep
- Replace expired links without losing progress
- Queue downloads and configure concurrent downloads
- Pause, resume, retry or remove downloads in bulk

### Bandwidth controls

- Set global and per-network speed limits
- Switch to Slow mode for calls and streaming
- Set daily, weekly or monthly data allowances
- Schedule downloads by time and day

<a id="set-up-more-than-one-network"></a>

## Troubleshooting

If your problem isn't covered here, [open an issue](https://github.com/artsbyankit/BandwidthGoblin/issues).

<details>
<summary><strong>Windows says "Windows protected your PC"</strong></summary>
<br>

The installer isn't code-signed yet. Click **More info**, then **Run anyway**.

</details>

<details>
<summary><strong>A second network doesn't make downloads faster</strong></summary>
<br>

BandwidthGoblin adds speed only when each network reaches the internet through its own connection. Wi-Fi from your home router plus a phone tethered over USB works. Wi-Fi and Ethernet plugged into the same router doesn't: both share one connection, so the total stays the same.

VPN, virtual, and isolated adapters show up in BandwidthGoblin too, so check each network's latency and speed there.

</details>

<details>
<summary><strong>A network doesn't appear in BandwidthGoblin</strong></summary>
<br>

BandwidthGoblin can use any connection your operating system shows as a network adapter.

- **iPhone on macOS**: in **System Settings › Network**, open **iPhone USB** and turn off **Disable unless needed**
- **Android on macOS**: install TetherKit, as described below
- **Phone on Windows**: install your phone maker's driver if the phone doesn't appear in Network Settings

</details>

<details>
<summary><strong>Windows uses only one network</strong></summary>
<br>

If Windows turns Wi-Fi off when Ethernet is plugged in, open the Group Policy Editor (`gpedit.msc`), go to _Computer Configuration_ › _Administrative Templates_ › _Network_ › _Windows Connection Manager_, and set **Minimize the number of simultaneous connections to the Internet or a Windows domain** to **Disabled**.

If both stay connected but one sits idle in BandwidthGoblin, Windows may be sending its traffic out the other network. Plexo tracks this in [anmolkapil/plexo#65](https://github.com/anmolkapil/plexo/issues/65).

</details>

<details>
<summary><strong>A network stays idle after reconnecting a phone</strong></summary>
<br>

Pause the download, then resume it.

</details>

<details>
<summary><strong>Downloads to a hard drive are slow</strong></summary>
<br>

Leave **Streams** on **Auto** in **New download**. Auto lowers the streams when the disk can't keep up; a fixed number doesn't.

</details>

### Use an Android phone over USB on macOS

macOS has no driver for RNDIS, the protocol Android's USB tethering uses, so the phone charges but no network adapter appears. [TetherKit](https://github.com/XiaoMiku01/TetherKit) is an open-source app that adds one without a kernel extension.

1. Install TetherKit: `brew install XiaoMiku01/tap/tetherkit`
2. Connect your phone over USB.
3. On the phone, open **Settings › Network & internet › Hotspot & tethering** and turn on **USB tethering**.
4. Open TetherKit. On first run, approve its helper with your password.
5. Pick your phone, click **Connect**, then apply the IP settings.
6. Open BandwidthGoblin. The phone appears in the networks list.

Thanks to [@XiaoMiku01](https://github.com/XiaoMiku01) for building and open-sourcing TetherKit.

## How it works

BandwidthGoblin downloads different parts of the same file through each internet connection you select, then assembles them on disk.

For direct downloads, BandwidthGoblin uses HTTP range requests to fetch chunks in parallel. Streams take new chunks from a shared queue as they finish, so faster connections handle more of the file. BandwidthGoblin adjusts stream counts to network, server and disk performance. Near the end, idle streams can race slow chunks; the first to finish wins. Servers without range support use a single stream.

For torrents, BandwidthGoblin distributes peer connections across your selected networks. New peers connect through the network with the fewest peers.

For Usenet NZBs, BandwidthGoblin shares your news server account's connections evenly across your selected networks. Each article is decoded and written straight to its place in its file; articles the server no longer has are left as gaps. BandwidthGoblin doesn't repair or unpack downloads.

For YouTube, yt-dlp picks the best video and audio streams. BandwidthGoblin downloads the video stream across your networks like a direct download, then fetches the audio and subtitles and has FFmpeg join them into one file. MP4, MKV and WebM with the original sound are copied as YouTube sent them; H.265 and the other sound formats (AAC, MP3, Opus, FLAC, WAV) are converted on your computer, which takes longer.

Each network needs its own internet connection to add bandwidth. BandwidthGoblin combines connections for its own downloads and requires no VPN or virtual network adapter.

## Build from source

You need Node.js 22.13 or later and npm 9 or later.

```bash
git clone https://github.com/artsbyankit/BandwidthGoblin.git
cd BandwidthGoblin
npm ci
npm run dev
```

| Command                   | What it does                                                  |
| ------------------------- | ------------------------------------------------------------- |
| `npm run test:e2e:smoke`  | Playwright smoke tests                                        |
| `npm run test:e2e`        | The full end-to-end suite                                     |
| `npm run build:mac`       | Creates macOS packages in `dist/`                             |
| `npm run build:win`       | Creates the Windows installer in `dist/`                      |
| `npm run build:unpack`    | Creates an unpacked app for the current platform in `dist/`   |
| `npm run build:linux`     | Creates AppImage, `.deb`, `.rpm` and `.tar.gz` in `dist/`     |
| `npm run build:extension` | Builds the Chrome and Firefox extensions in `extension/dist/` |

Run platform packaging commands on the corresponding operating system. Local builds are unsigned unless signing credentials are configured. [CONTRIBUTING.md](CONTRIBUTING.md) covers packaging requirements, extension setup and testing.

## Contributing

Start with [open issues](https://github.com/artsbyankit/BandwidthGoblin/issues), or contribute a reproducible bug report, a fix, network compatibility testing or documentation improvements.

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, required checks and pull request guidance. For a substantial feature, [open an issue](https://github.com/artsbyankit/BandwidthGoblin/issues/new) to discuss the approach before implementing it. Fixes to Plexo's own features are best sent to [Plexo](https://github.com/anmolkapil/plexo) too, so everyone using it benefits.

## License

[MIT](LICENSE). The copyright notice in LICENSE is Plexo's (copyright 2026 Anmol Kapil) and stays with the code, as the MIT license requires. yt-dlp (Unlicense) and FFmpeg (LGPL/GPL) keep their own licenses; BandwidthGoblin downloads them at runtime and doesn't bundle them.
