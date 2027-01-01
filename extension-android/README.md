# Send to BandwidthGoblin (Firefox for Android)

A small Firefox extension that hands links to the BandwidthGoblin app, so you never copy a link, open the app and paste it.

- **Send this page.** Open Firefox's menu ⋮ → Extensions → Send to BandwidthGoblin → *Send to BandwidthGoblin*. The app opens with the page's link (YouTube, Instagram, TikTok, Reddit, X, a file…).
- **Catch downloads on a site.** In the same screen, turn on *Catch downloads on this site*. Firefox asks once for that one site. After that, tapping a file link there (zip, apk, mp4, pdf, torrent… or any link marked as a download) opens BandwidthGoblin instead of Firefox's own download. Turn it off the same way. It's off everywhere until you turn it on.

Firefox may ask "Open this link in BandwidthGoblin app?" the first time; tap *Open in App*.

## What works on Android, and what doesn't

| Feature | Firefox for Android | Notes |
|---|---|---|
| Menu action (send this page) | 142+ | Under ⋮ → Extensions. |
| Catch downloads per site | 142+ | |
| `downloads` API (`downloads.onCreated`) | **No** | Removed from Firefox for Android in 79, so the extension can't see downloads Firefox starts itself. Catching works on link taps instead. |
| Right-click / long-press menu (`menus`) | **No** | Not available on Android. |

Catching only sees links that look like files (by name, or a `download` mark on the link). A download that a site starts some other way (a button that runs a script, a server that decides it's a file) still goes to Firefox. For those, open the menu action on the page, or long-press the link → Share → BandwidthGoblin.

Private tabs: Firefox keeps extensions out of private tabs unless you allow it in the extension's settings.

## How it hands the link over

The extension opens `bandwidthgoblin://add?url=<the link, percent-encoded>` in the current tab. Android passes it to the app; the page stays as it was. Nothing else is put in that link. The app accepts only `https://`, `http://` and `magnet:?` links. (An `intent:` share link doesn't work: Firefox marks it as coming from a browser, and the app's share target doesn't take those.)

## Install

### For testing (from a computer, until Firefox restarts)

1. On the phone: Firefox → Settings → *Remote debugging via USB* on. USB debugging on in Android's developer options.
2. On the computer, with the phone plugged in:

```bash
cd extension-android
npx web-ext run -t firefox-android --android-device <serial> --firefox-apk org.mozilla.firefox
```

(`adb devices` shows the serial.) Firefox restarts with the extension installed. It stays until Firefox is closed.

### From addons.mozilla.org

It has been submitted to addons.mozilla.org as a public add-on and is waiting for Mozilla's review. Once it's approved, open its page in Firefox for Android and tap *Add to Firefox*.

### From a signed file

Firefox for Android (release) only installs extensions that Mozilla has signed. `web-ext sign --channel unlisted` gets a signed `.xpi` without listing it (needs a free addons.mozilla.org account and API key). On the phone: Settings → About Firefox → tap the logo 5 times, go back to Settings, choose *Install extension from file* and pick the `.xpi`. Tested on Firefox 162.

To publish a new version, raise `version` in `manifest.json` and run `npx web-ext sign --channel listed --amo-metadata amo-metadata.json`. `amo-metadata.json` holds the store listing and the notes for reviewers.

## Files

- `manifest.json`: what the extension is and the one permission it needs.
- `background.js`: builds the app link and opens it; keeps the per-site catching in step with what you allowed.
- `catch.js`: only on sites you turned on; looks at a link when you tap it, nothing else.
- `popup.html`, `popup.css`, `popup.js`: the screen under ⋮ → Extensions.
- `amo-metadata.json`: the store listing sent when publishing. Not part of the installed extension.
- `test/unit.mjs`: tests for the link handling (`node test/unit.mjs`). Not part of the installed extension.

See [PRIVACY.md](PRIVACY.md) for what it can and can't see.
