# Privacy

BandwidthGoblin has no accounts, no ads, no tracking and no servers of its own. Nothing about you or your downloads is sent to the people who make it.

## What it keeps, on your computer only

- Your download list: the links, file names, where they were saved and how far each one got.
- Your settings, the names you gave your networks, and how much data each network used this month.
- While a torrent is unfinished, a copy of its torrent file.
- If you chose to open torrent files with the app, a note of that with your system (on Windows and Linux; "Erase my data" takes it away).

It is in one folder:

- Mac: `~/Library/Application Support/BandwidthGoblin Rust`
- Windows: `%APPDATA%\BandwidthGoblin Rust`
- Linux: `~/.local/share/bandwidthgoblin-rust`
- Android: in the app's own storage, which other apps can't read. It stays out of Android's backups and transfers to another phone.

**To delete it**, open About and credits and choose **Erase my data**. Finished downloads stay where you saved them. Deleting the folder while the app is closed takes away the same, except two things: unfinished downloads (their names end in `.bgpart`) stay in your download folder, and the setting to open torrent files with the app stays with your system.

## Who it talks to

- **The site of each link you add**, and the servers that site keeps its files on. They see your internet address, as they would from a browser, and their own privacy policies apply.
- **For torrents**: the trackers named in the torrent, public ones, the public peer network (DHT), and the other people sharing it. All of them can see your internet address. That is how torrents work. If you switch on **Let others connect to you**, the app also opens a port while a torrent runs, asks your router to pass it on, and tells the trackers and the peer network its number, so that others can connect to you. It is off unless you switch it on; switched off, or when no torrent runs any more, the port is closed again. The router is asked on your own network only.

With several networks in use, each site can see the address of each of them.

**If you use a VPN** that carries all your traffic, downloads go through it alone and your other networks are left out until you turn it off. If the VPN drops, downloads go on over your own networks, and sites then see your own address. A VPN that only leads to some places (a company's network, Tailscale) isn't used. On Mac and Linux, neither is an old L2TP one.

It doesn't look for updates and sends no crash reports.

## You decide what it may do

At the first start a page explains what the app would like to do and why. On a computer that is: reading a link you have copied, taking links from the browser extension, using a new connection by itself, and letting others connect to you for torrents. You can skip all of it and still download, and change your mind any time in Settings, under Permissions. If you used the app before 2.1.3, the page shows what it does already, for you to keep or switch off. Your system may ask as well, for example before the app saves into a folder; that permission you take back in the system's own settings.

## What the Android app may do

It asks for the internet, for seeing which networks are there and using mobile data beside Wi-Fi, for notifications, and for staying awake while something downloads. It may ask once to run without battery limits, so a long download isn't stopped; you can say no. It doesn't ask for your location, contacts, camera, microphone or photos. Uninstalling it deletes its list and settings; finished downloads stay.

## The clipboard

If you allow it, then when you open New download, or come back to it with its box still empty, the app looks whether you have copied a link, and puts it in the box. As with a link you paste, it then asks that site for its title, picture or size, to show you what it is. Links that look like a sign-in, a password reset or an unsubscribe, and links with a password or token in them, are left alone. Anything else you copied is dropped at once. Apart from that it reads the clipboard only when you paste, and no download starts until you say so.

## The browser extension

It reads the page you are on only when you click its button, and passes the links and names of the files it finds to the app on the same computer. When your browser starts a download, it passes on that link, name and size, unless you switch that off in the button's right-click menu; private windows are left alone. The app then asks the site for the file by itself. The extension can't read cookies, passwords or history.

## Children

The app asks nobody for personal details, children included.

## Questions

Open an [issue](https://github.com/artsbyankit/BandwidthGoblin/issues). Issues are public, so leave personal details out.
