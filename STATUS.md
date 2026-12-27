# What works, and what is in progress

As of version 2.0.1. "Works" means it was run for real on a Mac, not only in the automatic tests.

What comes next is in the [plan](ROADMAP.md).

✅ works · 🟡 partly, or not fully tested · ❌ not working or not built

If you try something marked 🟡, please [say how it went](https://github.com/artsbyankit/BandwidthGoblin/issues).

| Video sites | | |
| --- | --- | --- |
| YouTube, up to 4K with AV1 or VP9 | ✅ | |
| Pages with a video in them, streamed video (`.m3u8`) | ✅ | |
| Dailymotion | 🟡 | works, but the site often turns the app away |
| Vimeo | 🟡 | most videos are refused by Vimeo |
| TikTok | 🟡 | built, never tested on the real site |
| YouTube playlists | ✅ | public and unlisted ones, 200 videos at a time; not mixes or Watch later |
| Live streams, copy-protected video | ❌ | can't be saved |

| Social posts | | |
| --- | --- | --- |
| Public posts on X, Instagram, Facebook, Reddit, Pinterest | ✅ | every picture of a post |
| Instagram posts with both pictures and videos | ✅ | tested with a post of 5 videos and 3 pictures |
| Private or age-restricted posts | ❌ | only through the browser extension, below |

| Browser extension | | |
| --- | --- | --- |
| Public Instagram posts, YouTube, ordinary video pages | ✅ | in Chromium |
| X | 🟡 | finds the files; sending them to the app isn't tested |
| Facebook, Reddit, TikTok, Pinterest | 🟡 | tested on saved or made-up pages only |
| Taking over downloads the browser starts | ✅ | in Chrome; a file that needs your sign-in stays with the browser |
| Private posts, Firefox | 🟡 | not tested yet |
| Safari | ❌ | not built |

| Sound and subtitles | | |
| --- | --- | --- |
| Sound only, as M4A, MP3 (320 kbps) or WAV | ✅ | |
| Subtitles built into YouTube videos | 🟡 | saved in the file; not checked on screen |

| Torrents | | |
| --- | --- | --- |
| Magnet links, links to `.torrent` files, several at once, resume | ✅ | |
| Never writes over your files; cancelling removes only its own | ✅ | |
| Opening or dropping a `.torrent` file | 🟡 | not tried by hand |
| Sharing finished torrents | 🟡 | works in tests; little tried for real |

| Downloads and networks | | |
| --- | --- | --- |
| Direct links, pause, resume, queue, speed limit, recovery after a forced quit | ✅ | |
| Several networks at once | ✅ | |
| Networks that connect or disconnect during a download | ✅ | tested on files, streamed video and torrents; YouTube uses the same code but wasn't tried |
| Files named after who posted them and the title | ✅ | |
| Speed limit for each network; networks and video quality for one download; a preview of a link | ✅ | in 2.0; tested on files, and the quality choice with whole YouTube downloads |
| Monthly data limit for each network | ✅ | not tested with streamed video |
| Read-only or deleted download folder | 🟡 | not tested |
| All the networks you left on disconnect | ✅ | it waits, and carries on when one is back |
| Usenet, schedules, proxies, automatic updates, translations | ❌ | not built |

| Systems | | |
| --- | --- | --- |
| Mac, Intel | ✅ | the version used every day |
| Mac, Apple silicon | 🟡 | same code, not tried on one |
| Windows 10 and 11 | 🟡 | builds and passes its tests; not tried by hand |
| Linux | 🟡 | tried on Ubuntu with GNOME, and briefly on Sway, Hyprland, labwc and Openbox |
| Android, iPhone | ❌ | not built |
