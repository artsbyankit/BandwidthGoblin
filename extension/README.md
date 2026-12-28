# Browser extension

It does two things.

**It takes over downloads your browser starts.** The app first checks that it gets the very same file
by itself; only then is the browser's own download stopped. A file that needs your sign-in, or one
from a private window, stays with the browser. So does everything if Chrome is set to ask where to save
each file, and anything the browser warns about. (Firefox doesn't tell the extension that it asks: there the
app can take a file over while the question is still open.) So does everything while the app is closed. To turn
this off, right-click the toolbar button and untick "Send browser downloads to BandwidthGoblin".
Right-clicking any web link, except one to a torrent file, also offers "Download with BandwidthGoblin".

**It finds the files of a post only you can see**: private accounts, or posts a site shows only when signed in. You stay
signed in to the site in your own browser and never sign in to BandwidthGoblin.

Click the toolbar button on a post. The extension finds the video or pictures in the page you are
looking at and sends the app the links of those files, nothing else.

## Where it works

| Site | What it finds |
| --- | --- |
| X, Instagram | the videos and pictures of the post |
| YouTube | the video's own link, which the app reads for itself |
| Facebook | reels, videos, photos, and the photos and videos of a post |
| Reddit | videos, pictures, GIFs and galleries (not old.reddit.com) |
| TikTok | videos and picture posts |
| Pinterest | the picture, video or pages of an opened pin |
| Other sites | the video being shown, if it is one plain file |

It takes the sharpest version that is a single file. Facebook and Reddit often send sound and
picture apart: if the page names no file with both, the video is counted as missed, never sent
silent. The same goes for pictures of an album the page hasn't loaded; open the album's photos
one by one for those. On Facebook, a post that shares another counts only its own files: open the
shared post for the rest.

It asks for the least it can:

- the page you click it on, only when you click (`activeTab`, `scripting`)
- the downloads your browser starts, to hand them over (`downloads`), its two menu entries
  (`contextMenus`) and remembering its one switch (`storage`)
- the app on this computer (`127.0.0.1`)

It can't read cookies, passwords or your history, and doesn't run on a page until you click.

## Try it (not in any store yet)

1. Open `chrome://extensions` and switch on Developer mode.
2. Choose Load unpacked and pick this folder.
3. Open BandwidthGoblin and allow **Take links from your browser** (Settings, Permissions). Then open a post
   and click the button.

In Firefox: `about:debugging`, This Firefox, Load Temporary Add-on, and pick `manifest.json`.

The way the app takes links (`crates/bg-core/src/bridge.rs`) follows Plexo's browser bridge by
Anmol Kapil (MIT). The reading of posts is this project's own.
