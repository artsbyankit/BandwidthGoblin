# What changed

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
