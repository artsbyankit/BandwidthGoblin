# Security

Found a way BandwidthGoblin could harm someone's computer or privacy? Open an issue saying that you
found a security problem and which part it is in, but leave out how to use it. We'll arrange a
private way to send the details.

What the app does to keep you safe:

- Secure connections are always checked (TLS 1.2 or newer, with a valid certificate), and a secure link that sends the app on to an unsecured one is refused.
- File names from websites are cleaned, so a download can't land outside your download folder.
- Finished files are marked as coming from the internet, so macOS and Windows check a program before it first runs.
- Only a browser extension can hand the app links, over a connection that never leaves your computer. In Chrome it has to be BandwidthGoblin's own; Firefox doesn't let the app tell extensions apart. Web pages can't.
- The app never opens or runs a downloaded file by itself.
- The libraries inside are checked for known security holes with every change to the code.
- It has no account, and it never reads your browser's cookies or passwords.

Nothing on the internet can connect to the app, unless you switch on **Let others connect to you**. Then, while a torrent runs, a port is open for other torrent programs. Whoever connects has to name a torrent you are downloading or sharing; anyone else is turned away without an answer, and only so many are let in at a time. The router forgets the port by itself within 20 minutes should the app crash.

On Android the app passes its own connections through a small relay inside the app, which is how each one is kept to its network. It listens on the phone only, wants a password that is new each time, and can't read what is encrypted (https).

The Android app is signed with one lasting key: Android refuses an update from anyone else.

What it doesn't have yet: a paid signing certificate for Mac and Windows, so those can't confirm who made it. Get it
only from this page, and compare a file with SHA256SUMS.txt in its release if you want to be sure.

What it can't do: tell whether a file you chose is safe. Open only files from sources you trust.
