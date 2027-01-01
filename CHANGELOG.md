# What changed

## 2.1.4

TikTok, a fix for VPNs on Android, and a guide in plain words. Your list and settings are kept.

- **Android with a VPN: please update.** Version 2.1.3 and earlier could send some connections around the VPN,
  over Wi-Fi or mobile data. Now everything goes through the VPN while it is on.
- **TikTok.** The app reads TikTok's pages as they are now. Where TikTok is blocked, turn on a VPN first. When a link
  doesn't work, the app says why: blocked where you are, a sign-in is needed, the short link has expired, or TikTok
  wants to check that a person is asking.
- **A guide** in plain words, for the phone and the computer: [docs/guide.md](docs/guide.md).
- **Android: links that start by themselves.** Choose 2, 3 or 5 seconds in Settings, and a link you share or paste
  starts after that time. Touch the screen to make it wait, or tap "Started · Undo". It still asks first for torrents,
  files over 1 GB, too little room and the like. Off unless you switch it on.
- Android: "Download with BandwidthGoblin" stands at the top of the share menu.
- Linux: two libraries that talk to the desktop are updated, after security notices about them.

## 2.1.3

Downloads sorted into folders, more people for torrents, and fixes for every system. Your list and settings are kept.

- **Downloads are sorted.** They go to `BandwidthGoblin` in your Downloads folder: videos and posts into a folder
  with the site's name (YouTube, Instagram…), everything else into Videos, Photos, Music, Documents, Apps, Archives
  or Other. A folder is made when the first file needs it. If you have chosen another folder, the same
  is made inside that one. What you have already stays where it is.
- **More people for torrents, on computers.** With "Let others connect to you" in Settings, others can connect to you too, and the
  app also speaks uTP, which gets through where the usual way doesn't. It opens a port on your router while a torrent
  runs, and closes it afterwards. Off unless you switch it on.
- **You decide what the app may do.** A page at the first start explains each permission and why the app would like
  it. Skip what you don't want, and change or take back any of it later in Settings, under Permissions.
- **The monthly data count is more exact.** It now takes in what the app reads to find a video or look at a
  link, and the addressing that is sent along with all data, as your phone company does. So a download
  counts as about 5% more than the size of its file.
- **An unfinished torrent no longer looks finished.** Its files end in `.bgpart` until each is whole, as other
  downloads do, so a TV or a gallery doesn't show half a film. Torrents already on your list carry on.
- A web page that a server sends by mistake is no longer saved in place of the file: the app asks again
  until the server says the same twice.
- When a torrent stops because the disk is full, or a magnet link is broken, that is said in plain words.
- With several networks, a person sharing a torrent whom one network can't reach is now tried over the others too.
- A link's title and picture are looked for again when a network is connected.
- A link to a `.torrent` file shows the size of what is in it, not of the little file itself.
- Android: a data limit keeps its count when Android gives the mobile network another name,
  and a download that may only use mobile data carries on over it.
- **Android: save to any folder.** Choose one with Android's own picker, in Settings or for a single download. The
  app sees only the folders you pick. A file is moved there once it is whole.
- Android: the app's own cat in the status bar.
- Android: opening a `.torrent` file from a slow place such as Drive or Gmail no longer freezes the screen, and
  two different files with the same name no longer replace each other.
- Android: a link from a web page or another app always opens the sheet first, so nothing starts unasked.
  What you send with Share still follows your setting.
- Android: a download you resume yourself while Battery Saver is on keeps running.
- Android: a folder picked for one download is used for that one only, "100%" no longer shows too early, long
  messages wrap, and "Reset to defaults" keeps your data limits.
- A torrent that nobody shares says so after half a minute, and goes on looking.
- On a Mac an iPhone's hotspot is called that, and not "Ethernet" like the cable beside it.
- A running torrent shows how many people it comes from, and no longer "0 streams".

## 2.1.2

Wi-Fi and mobile data together on Android, and fixes for every system. Your list and settings are kept.

### Fixed

- **Android: Wi-Fi and mobile data are now really used together.** In 2.1.0 and 2.1.1 the app showed both,
  but Android sent everything over Wi-Fi. Downloads, videos and torrents now use both at once.
- A link's title and picture no longer stay away when one of the networks doesn't answer: the next one
  is asked, and mobile data last.
- When a video site or a social site turns the app away, the download now says so. Before, the site's
  web page could be saved in the video's place.
- Windows: a torrent whose files have names Windows can't have (with `:`, `?` or `"`, say) no longer
  fails. Those characters become `_` on the disk; the torrent stays the same.
- Android: the app could freeze, or crash, when it was closed.
- Android: the list of folders offered some that newer phones don't let it save to. Only those that work are left.
- Android: the app's own copies of opened `.torrent` files are taken away once they aren't needed.

### Better

- With nothing to do the app on the computer takes about half the processor time it did, and only about a
  sixth of it while you work in another app. (The sleeping cat kept the whole window drawing at full speed.)
- Android: Reels, Shorts and TikTok links show an upright picture with the name beside it; a download's page uses two columns when the phone is sideways; "Video quality" is faded while "Sound only" is on.

## 2.1.1

Torrent files on Android. The computer versions are the same as 2.1.0. Your list and settings are kept.

### Fixed

- **Android: tapping a `.torrent` file** in Files didn't offer BandwidthGoblin. It does now, and the file
  opens in New download with its name. (Magnet links already worked.)

### New

- **Android: a "File" button** beside Paste in New download, to pick a `.torrent` file from the phone.

## 2.1.0

BandwidthGoblin comes to Android, and the window on Windows no longer lags. Your list and settings
are kept.

### New: the Android app

- The same engine as on the computer, over Wi-Fi, mobile data and a USB network adapter at once.
- Direct links, YouTube (video, only the sound, subtitles built in), torrents and public posts.
- Downloads carry on with the screen off, wait while there is no internet and go on after it.
- Share a link from any app to BandwidthGoblin, or tap a magnet link.
- A data limit for each network, light and dark, phones and tablets.
- For Android 8 or newer on 64-bit phones. It has been tried on one phone, a Pixel 9a.
- Coming soon: "Send to BandwidthGoblin", an extension for Firefox on Android that hands pages and
  files to the app.

### Tested on Mac, Windows, Ubuntu and Android

- An Intel Mac, a PC with Windows 11 and a Pixel 9a, all with this version, and a PC with Ubuntu with
  2.0.1. The automatic tests run on Mac, Windows and Ubuntu with every change.

### Downloads for each system

- The page has a link for Android, Mac, Windows and Linux that always gets the latest version, and
  the file names no longer carry the version.
- `SHA256SUMS.txt` has a checksum for every file, the Android one too.

### Fixed

- **Windows: the window lagged** while it was dragged or pulled by an edge. It now follows the mouse
  about 125 times a second on a 200 Hz screen, where it managed 28.
- **A black band under the white list**, and buttons without their outline, with the app on Light and the
  system on dark (or the other way round). The app now keeps to its own theme everywhere.
- **"0 KB/s" for a network that brings nothing** (a phone whose hotspot isn't working, say). It now says
  "No answer", keeps being tried, and joins the download once it works.
- macOS: an Android phone that shares its internet by cable showed as a computer, not as a phone.
- The space after "Instagram" in the list was missing.

### Changed

- Windows draws with DirectX 12 first and takes about 40 MB less memory. Without a card for that it
  takes the best other way there is, down to the processor.
- On a computer without a graphics card (a virtual machine, say) the app draws 30 frames a second
  at most, to leave the processor for the rest.
- A double click on the logo opens BandwidthGoblin's page on GitHub. One click still opens About.

## 2.0.1

A release of fixes, after ten rounds of tests: an internet outage, damaged lists, full disks, a
server that misbehaves, thousands of random clicks. Your list and settings are kept.

### When the internet goes away

- A running download waits up to half an hour for it, instead of failing after two minutes. One you resume meanwhile waits too.
- A connection that died unnoticed (after sleep, or a change of network) no longer costs 20 seconds a try.

### Downloads

- A torrent that has gone quiet asks everyone it knows again after three minutes. Before, it could stand still for up to an hour.
- A download waiting because of a data limit no longer gives up, now and then, just as a network with room is connected.
- YouTube subtitles start with the language spoken in the video, then English. Before, a film with many languages started with the first of the alphabet.
- Pictures get the file ending of what they really are, and names no longer show `&amp;`.

### The app

- A damaged download list no longer keeps the app from starting.
- Less memory: the letters the window had drawn could take 128 MB.
- Words in the window no longer roll in again after it has been resting.

### Clearer messages

- A full disk, or a folder the app may not write in, is said in plain words.
- Posts from Threads, Bluesky, Tumblr and LinkedIn: the app says that it can't save them, instead of saving the web page.
- An ordinary web page is called that in the preview of a link.
- A Dailymotion video that was taken down is said to be gone.

## 2.0.0

BandwidthGoblin is a new app: written from scratch in Rust, in place of the Electron one, with no
browser inside. It is still based on
[Plexo](https://github.com/anmolkapil/plexo) by Anmol Kapil.

**Coming from 1.0:** install 2.0 by hand; 1.0 can't update itself to it. Your 1.0 list and settings
aren't taken over, and your downloaded files stay where they are. Not in 2.0: Usenet, schedules, proxies, automatic updates and translations.

**Coming from the Rust test versions (0.1):** your list and settings are kept. Load the browser
extension again: the old one doesn't work with this version.

### New since 0.1.1

- **New connections join by themselves.** Plug in a phone or a cable while something is downloading and it is used at once, with a small message you can switch off. Settings can also have it ask first.
- **Connections have real names**: "iPhone 12", "Pixel 8", "Huawei modem". Your own names and icons still come first.
- **YouTube playlists.** Paste a playlist's link and every video joins the list, 200 at a time. Pasting it again later adds only the new ones.
- **Short Reddit links** (redd.it, /gallery/) work.
- The network threads run all the way to the point where they meet, with no thicker line under them, and the point appears only once a thread touches it.
- **Clear finished** is a proper button now, in both layouts. It empties the list, not your disk.
- **A link you copied is already in the box** when you open New download.
- **See what a link is before you download it**: a file's name and size, or a video's title, channel and picture.
- **Choose for one download**: which networks it uses, and a video's quality. The settings stay as they are.
- **A speed limit for each network**, beside the total one.
- **The browser extension takes over downloads your browser starts**, when the app can get the same file by itself.
- **Torrent files can open in the app**: a button in Settings, offered when no other app opens them.
- **A black and white icon** that turns round with the light and dark theme.
- The window fits narrow tiles on Linux desktops such as Sway and Hyprland.
- Fixed: a network connected in the first moments of a download was left out for a minute.
- **Safer**: a torrent can no longer write outside its own folder, a page can't send the app into your home network, and a damaged settings file costs one setting instead of all of them.
- **Resuming holds up**: an expired link or a Wi-Fi sign-in page no longer replaces a file that is partly there, and addresses that run out during a download are renewed.
- **A VPN is respected**: while one carries your traffic, downloads go through it and nothing goes around it.
- When the internet drops, the queue waits instead of failing.
- A server with a bad security certificate is turned down at once and in plain words; three of them no longer hold up the whole queue.
- Files on this computer or your home network (a NAS, say) download too.
- A paused YouTube video goes on in the quality it began with, also after you change the settings.
- A network that reaches its data limit no longer holds a download up.
- File names are readable in nearly every script your computer has a font for, Google's Noto fonts included.
- Links and torrent files are taken in while the window is minimised.
- Several links pasted at once are all added. Failed downloads show the whole reason. Every file of a torrent can be ticked.
- The keyboard works better: rows can be reached and read out, and a held key no longer answers a question.
- Every library brought up to date.

## 0.1.1 (test version)

- Networks can come and go while a download runs; ones that are gone are greyed out and can be removed.
- Better names for saved posts and videos.
- Privacy, terms and security pages, "Erase my data", and many safety fixes.

## 0.1.0 (test version)

- The first version in Rust.

## 1.0.0

- The first version, built with Electron.
