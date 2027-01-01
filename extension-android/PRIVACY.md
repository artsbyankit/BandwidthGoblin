# Privacy

Send to BandwidthGoblin sends nothing to any server. The only place a link ever goes is the BandwidthGoblin app on your own device, when you ask it to.

- No network requests of any kind. No analytics, no crash reports, no remote code, no update checks of its own.
- It keeps no links and no history. The only thing remembered is which sites you turned *Catch downloads* on for, and Firefox keeps that itself as the permission you gave. Remove it with the same switch, or in Firefox's extension settings.
- A link leaves the extension only one way: to the BandwidthGoblin app on your phone, when you tap *Send* or tap a file link on a site where you turned catching on.
- In Firefox's terms it declares **browsing activity** (`data_collection_permissions: browsingActivity`). That's because the link you send leaves Firefox for another app, even though it never leaves your device. Firefox shows this when you install it. Nobody else, including the developer, ever receives anything.

## When it sees a link

- **When you tap its menu action:** the address of the tab you're on, for that moment only.
- **On sites where you turned catching on:** the one link you tap, to check whether it's a file. It reads nothing else on the page.
- **At any other time:** nothing.

## Permissions

| Permission | When | Why |
|---|---|---|
| `activeTab` | Always (asked at install, shows no warning) | Lets the extension read the current tab's address, only after you open its menu action. Used instead of `tabs`, which would show every tab's address all the time. |
| Access to one site (`*://site/*`) | Only when you turn on *Catch downloads on this site*, one site at a time | Lets the small tap-checker (`catch.js`) run on that site. Never granted for all sites. Removed when you turn the switch off. |

Not used: `<all_urls>`, `tabs`, `downloads`, `webRequest`, `history`, `cookies`, `storage`, `scripting`, `nativeMessaging`.
