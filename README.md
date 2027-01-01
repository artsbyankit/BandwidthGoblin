<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.png"><img src="assets/logo.png" width="128" alt="BandwidthGoblin logo"></picture></p>

<h1 align="center">BandwidthGoblin</h1>

<p align="center">
  A free, open-source download manager that uses every connection you have at once:<br>
  Wi-Fi, Ethernet, mobile data and a tethered phone, together on one download.<br>
  For Android, Mac, Windows and Linux. Written in Rust.
</p>

<h3 align="center">Download</h3>

| Android | Mac | Windows | Linux |
| :---: | :---: | :---: | :---: |
| **[Android 8 or newer](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-android.apk)** | **[M1 or later](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-mac-apple-silicon.dmg)** | **[Windows 10 and 11](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-windows-x64.zip)** | **[Ubuntu, Debian](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-amd64.deb)** ([ARM](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-arm64.deb)) |
| | [Intel](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-mac-intel.dmg) | | [Others](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-x86_64.tar.gz) ([ARM](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-aarch64.tar.gz)) |

<p align="center">
  <a href="https://github.com/artsbyankit/BandwidthGoblin/releases/latest">This version's page</a> ·
  <a href="#check-a-download">Checksums</a> ·
  <a href="docs/guide.md"><b>How to use it</b></a> ·
  <a href="STATUS.md"><b>What works and what doesn't yet</b></a> ·
  <a href="CHANGELOG.md">What changed</a> ·
  <a href="ROADMAP.md">What comes next</a> ·
  <a href="#install">Install</a> ·
  <a href="#credits">Credits</a> ·
  <a href="PRIVACY.md">Privacy</a> ·
  <a href="TERMS.md">Terms</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center"><img src="assets/screenshot.png" width="820" alt="Two torrents and a YouTube video downloading"></p>

## How to use it

<p align="center"><a href="docs/guide.md"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/guide-steps-dark.svg"><img src="assets/guide-steps.svg" width="820" alt="Three steps: tap Share, pick BandwidthGoblin, tap Download now"></picture></a></p>

On a computer, copy a link and paste it into the app. The **[guide](docs/guide.md)** shows the rest in plain words: how to make downloads faster, save mobile data, keep only the sound, and find your files.

## New: BandwidthGoblin for Android

The same engine now runs on your phone. One download uses Wi-Fi and mobile data at once, and a USB network adapter if you plug one in.

<p align="center"><img src="assets/screenshot-android.png" width="820" alt="The Android app: downloads over Wi-Fi and mobile data, a download's details, and the dark theme"></p>

- YouTube videos, torrents and ordinary links; share a link from any app to BandwidthGoblin
- Downloads carry on with the screen off, and wait when the internet goes away
- A data limit for each network, so mobile data doesn't run out
- No account, no ads, no tracking. [Install it](#android-8-or-newer)

**Coming soon: a Firefox extension for Android.** "Send to BandwidthGoblin" hands the page you are on, or the file you tap, straight to the app.

Since version 2.0 this is a new app, written from scratch in Rust; version 1.0 was built with Electron. The [change log](CHANGELOG.md) says what that changes for you, and the [checklist](STATUS.md) what works, what is half tested and what is still in progress.

## Credits

BandwidthGoblin is not original work.

- **It is based on [Plexo](https://github.com/anmolkapil/plexo) by [Anmol Kapil](https://github.com/anmolkapil)** ([getplexo.app](https://getplexo.app), MIT). The idea of one download over several networks, the app's design and the download logic come from Plexo. The engine here is a port of Plexo's TypeScript to Rust, and the way the browser extension talks to the app follows Plexo's. If you like it, [star Plexo](https://github.com/anmolkapil/plexo) and [support its author](https://ko-fi.com/I5Q128RXSP).
- **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** (Unlicense): reading video sites follows its methods. **[FFmpeg](https://ffmpeg.org)** does the joining of picture and sound in Plexo. Here both jobs are done by its own Rust code; neither program is inside.
- **[librqbit](https://github.com/ikatson/rqbit)** by Igor Katson (Apache 2.0) is the torrent engine.
- **[Symphonia](https://github.com/pdeljanov/Symphonia)** by Philip Deljanov (MPL 2.0) decodes sound, and **[rusty_mp3](https://github.com/Remade-With-Rust/remade_ffmpeg_rs)** (Apache 2.0) writes MP3s.
- **[egui](https://github.com/emilk/egui)** by Emil Ernerfeldt draws the window; [tokio](https://tokio.rs), [reqwest](https://github.com/seanmonstar/reqwest), [hyper](https://hyper.rs) and [rustls](https://github.com/rustls/rustls) do the networking.
- **[Inter](https://rsms.me/inter)** by Rasmus Andersson (SIL Open Font License) is the font.
- The rules for how many connections to open follow [Gopeed](https://github.com/GopeedLab/gopeed), [aria2](https://aria2.github.io) and [Surge](https://github.com/surge-downloader/surge), as Plexo's notes say.

Every other library and its licence is in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

The work on top of Plexo is vibe coded, written with AI ([Claude Code](https://claude.com/claude-code)) rather than by hand. Problems in it are ours, not Plexo's: please report them [here](https://github.com/artsbyankit/BandwidthGoblin/issues).

## Install

Each link gets the latest version. The builds aren't signed with a paid certificate, so your system asks before the first start.

### Android 8 or newer

1. Download the **[app file](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-android.apk)** on the phone and open it. It is for 64-bit ARM phones, which is nearly every phone of recent years.
2. Android asks whether your browser may install apps: allow it, then choose **Install**.

It isn't in the Play Store. It has been tried on one phone, a Pixel 9a. For a newer version, install the new file over the old one; your list stays.

### Mac (macOS 11 or newer)

1. Download the `.dmg` for **[M1 or later](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-mac-apple-silicon.dmg)** or for **[Intel](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-mac-intel.dmg)**.
2. Open it and drag BandwidthGoblin onto Applications.
3. Open the app. If macOS says it can't check it, go to System Settings, Privacy & Security, and choose **Open Anyway**.

### Windows 10 and 11

1. Download the **[zip](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-windows-x64.zip)** and unpack it anywhere.
2. Start `BandwidthGoblin.exe`. At "Windows protected your PC", choose **More info**, then **Run anyway**.

### Linux

On Ubuntu 22.04, Debian 12 or newer, download the **[`.deb`](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-amd64.deb)** (or the one [for ARM](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-arm64.deb)) and install it:

```bash
sudo apt install ./BandwidthGoblin-linux-*.deb
```

On any other distribution, unpack the **[`.tar.gz`](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-x86_64.tar.gz)** ([ARM](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/BandwidthGoblin-linux-aarch64.tar.gz)) for yourself only:

```bash
tar xzf BandwidthGoblin-linux-*.tar.gz -C ~/.local --strip-components=1
```

### Tested on Mac, Windows, Ubuntu and Android

| System | | What it ran on |
| --- | --- | --- |
| **Mac** | ✅ | an Intel Mac with macOS 15, used every day |
| **Windows** | ✅ | a PC with Windows 11: a file over 5 GB, a torrent, YouTube, and Ethernet with an iPhone on one download |
| **Ubuntu** | ✅ | a PC with Ubuntu, with version 2.0.1; what is new in 2.1.0 hasn't been run there yet |
| **Android** | ✅ | a Pixel 9a with Android 16 |

Those are single devices, so yours may show something new: please [say what breaks](https://github.com/artsbyankit/BandwidthGoblin/issues). Not tried yet: a Mac with M1 or later, other Linux systems beyond a short look, and other phones and tablets.

### Check a download

A checksum shows that a file arrived whole and is the one published here. [SHA256SUMS.txt](https://github.com/artsbyankit/BandwidthGoblin/releases/latest/download/SHA256SUMS.txt) lists one for every file. Work out your file's and compare:

```bash
shasum -a 256 BandwidthGoblin-*
```

On Windows, in PowerShell: `Get-FileHash BandwidthGoblin-windows-x64.zip`.

### Browser extension

It hands the downloads your browser starts to the app, and finds the files of posts a site shows only to you. It isn't in any store: load the [extension](extension) folder by hand, as [its page](extension/README.md) explains. One for Firefox on Android is coming soon.

On Android, [Send to BandwidthGoblin](extension-android) does the same job for Firefox for Android: it sends the page you're on, or file links on sites you choose, to the app.

## What it does

- Downloads one file over several networks at once, with pause, resume (also after a restart), a queue, a total speed limit, and a speed limit and a monthly data limit for each network (not counted while a VPN carries the traffic)
- Downloads sorted for you, in `Downloads/BandwidthGoblin`: YouTube, Instagram and other sites each in their own folder, the rest in Videos, Photos, Music, Documents, Apps, Archives and Other. Choose another folder, and the same is made inside it
- Torrents: magnet links and `.torrent` files. It never writes over a file you already have
- YouTube videos, up to 4K with AV1 or VP9, with subtitles built in; or only the sound as M4A, MP3 or WAV
- Public posts on X, Instagram, Facebook, Reddit and Pinterest, with every picture of a post
- Streamed video (`.m3u8`) and most pages that name their video
- A Simple and a Detailed layout, light and dark, and a Performance mode for slower computers

Only download what you have the right to download.

The [checklist](STATUS.md) goes through all of it, with what isn't there yet.

## Two networks only help when they are two connections

Wi-Fi from your router plus a phone tethered over USB is faster than either. Wi-Fi and Ethernet on the same router share one connection, so the total stays the same.

**With a VPN on**, downloads go through the VPN alone, so using several networks at once waits until
it is off. If the VPN drops, downloads carry on over your own networks.

## Build it yourself

You need [Rust](https://rustup.rs) (stable) and a C compiler. [docs/windows-linux.md](docs/windows-linux.md) has what Windows and Linux need.

```bash
cargo run --release -p bandwidthgoblin
```

To make the files in the releases: `scripts/bundle-macos.sh --dmg`, `scripts/bundle-linux.sh` or `scripts/bundle-windows.ps1`; for Android, see [its page](android/README.md). The tests use a local test server:

```bash
cargo test --workspace
```

| Folder | What is in it |
| --- | --- |
| `crates/bg-core` | the download engine, with no window |
| `crates/bg-desktop` | the desktop app |
| `android` | the Android app, on the same engine |
| `extension` | the browser extension |
| `extension-android` | the Firefox for Android extension |
| `scripts` | make the installers |

## Licence

MIT. [LICENSE](LICENSE) keeps Plexo's copyright notice.
