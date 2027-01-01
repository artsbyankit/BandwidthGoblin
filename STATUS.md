# What works, and what is in progress

As of version 2.1.4. "Works" means it was run for real on a Mac, not only in the automatic tests. Android has its own table at the end.

What comes next is in the [plan](ROADMAP.md).

✅ works · 🟡 partly, or not fully tested · ❌ not working or not built

If you try something marked 🟡, please [say how it went](https://github.com/artsbyankit/BandwidthGoblin/issues).

| Video sites | | |
| --- | --- | --- |
| YouTube, up to 4K with AV1 or VP9 | ✅ | |
| Pages with a video in them, streamed video (`.m3u8`) | ✅ | |
| Dailymotion | 🟡 | works, but the site often turns the app away |
| Vimeo | 🟡 | most videos are refused by Vimeo |
| TikTok | 🟡 | videos and short links work on Android, through a VPN; photo posts, and TikTok on a computer, not tried; TikTok may turn the app away |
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
| "Let others connect to you", and uTP | 🟡 | new in 2.1.3, off unless you switch it on; tested on one Mac with a stand-in router, never on a real one |
| Unfinished files end in `.bgpart` | ✅ | not tried on Windows |

| Downloads and networks | | |
| --- | --- | --- |
| Direct links, pause, resume, queue, speed limit, recovery after a forced quit | ✅ | |
| Several networks at once | ✅ | |
| Networks that connect or disconnect during a download | ✅ | tested on files, streamed video and torrents; YouTube uses the same code but wasn't tried |
| Files named after who posted them and the title | ✅ | |
| Sorted into folders by site or kind, in `Downloads/BandwidthGoblin` | ✅ | new in 2.1.3; not tried on Windows or Linux |
| Speed limit for each network; networks and video quality for one download; a preview of a link | ✅ | in 2.0; tested on files, and the quality choice with whole YouTube downloads |
| Monthly data limit for each network | ✅ | counts about 5% on top of the files for addressing; not compared with a phone company's count |
| Read-only or deleted download folder | 🟡 | not tested |
| All the networks you left on disconnect | ✅ | it waits, and carries on when one is back |
| With a VPN on, everything goes through it | 🟡 | on computers tested with a stand-in VPN, not yet with a real one |
| Usenet, schedules, proxies, automatic updates, translations | ❌ | not built |

| Systems | | |
| --- | --- | --- |
| Mac, Intel | ✅ | the version used every day |
| Mac, Apple silicon | 🟡 | same code, not tried on one |
| Windows 11 | ✅ | tested on one PC: a file over 5 GB, a torrent, YouTube, Ethernet and an iPhone on one download |
| Windows 10 | 🟡 | same app, not tried on one |
| Ubuntu | ✅ | tested on one PC with version 2.0.1; what is new in 2.1.0 not yet |
| Other Linux systems | 🟡 | a short look on Sway, Hyprland, labwc and Openbox |
| Android | ✅ | tested on one phone, a Pixel 9a with Android 16 |
| Older Android (8 to 15), other phones | 🟡 | not tried |
| iPhone | ❌ | not built |

| Android | | |
| --- | --- | --- |
| Direct links, YouTube, torrents | ✅ | torrents aren't shared on after they finish |
| Wi-Fi and mobile data on one download, a data limit for each | ✅ | together since 2.1.2; before, all of it went over Wi-Fi |
| Downloads with the screen off; waiting for the internet and going on | ✅ | |
| Links shared from other apps, magnet links, notifications | ✅ | |
| Opening a `.torrent` file from Files, or picking one in the app | ✅ | from a chat app or a browser not tried |
| Light and dark, sideways, large text | ✅ | |
| With a VPN on, everything goes through it | 🟡 | since 2.1.4; before, some connections went around it. Tested with files and TikTok; not with a torrent, nor with the VPN switched during a download |
| Links that start by themselves | 🟡 | new in 2.1.4, off unless you switch it on; tested on a phone with direct links, not with a TikTok link |
| Sorted into folders by site or kind | ✅ | new in 2.1.3; also inside a folder you pick |
| Saving to a folder you pick | ✅ | new in 2.1.3; a folder that is full or gone was only tried with made-up errors |
| Skipping a permission, and changing it in Settings | 🟡 | new in 2.1.3; tried after an update, not on a new phone |
| Resuming a download by hand with Battery Saver on | 🟡 | new in 2.1.3; not tried on a phone yet |
| "Let others connect to you" for torrents | ❌ | on computers only so far |
| Public posts on X, Facebook, Reddit and Pinterest; Dailymotion, Twitch | 🟡 | same engine as on the computer, not tried on the phone |
| Tablets and folding phones | 🟡 | only in simulated sizes |
| Extension for Firefox on Android | 🟡 | coming soon |
| Phones with a 32-bit processor | ❌ | not built |
