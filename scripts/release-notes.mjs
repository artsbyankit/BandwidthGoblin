#!/usr/bin/env node
// Builds a GitHub Release from the files in dist/, describing each file with
// scripts/downloads.js.
//
//   node scripts/release-notes.mjs v1.0.0-rc.8              the release body: the version's
//                                                          scripts/changelog.js entry, then the
//                                                          downloads table
//   node scripts/release-notes.mjs v1.0.0-rc.8 --files      the files to upload, one per line
//   node scripts/release-notes.mjs v1.0.0-rc.8 --changelog  just the changelog entry; fails when
//                                                          there isn't one
//
// The notes describe only files the download page knows how to describe; the upload list adds
// what the app's updater reads, and nothing else electron-builder leaves in dist/.
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
const { PlexoDownloads: downloads } = require('./downloads.js')
const { PlexoChangelog: changelog } = require('./changelog.js')

const REPO = 'artsbyankit/BandwidthGoblin'
const HELP = 'https://github.com/artsbyankit/BandwidthGoblin#readme'

const [tag, arg] = process.argv.slice(2)
if (!tag || !/^v\d/.test(tag)) {
  console.error('usage: release-notes.mjs <tag, e.g. v1.0.0-rc.8> [--files | --changelog]')
  process.exit(2)
}

const KIND = { new: 'New', faster: 'Faster', improved: 'Improved', fixed: 'Fixed' }

// At the top of every release: who actually made this
const CREDITS = `BandwidthGoblin isn't original work, and we aren't the creators of the software in it. It combines a few open-source projects into one app:

- **[Plexo](https://github.com/anmolkapil/plexo)** by [Anmol Kapil](https://github.com/anmolkapil) ([getplexo.app](https://getplexo.app)), MIT license. Plexo is the whole app: multi-network downloads, torrents, Usenet, the browser extension and the interface. If you like it, [star Plexo](https://github.com/anmolkapil/plexo) and [support its author](https://ko-fi.com/I5Q128RXSP).
- **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** by the yt-dlp contributors (Unlicense) finds a YouTube video's streams.
- **[FFmpeg](https://ffmpeg.org)** by the FFmpeg developers (LGPL/GPL) joins video, audio and subtitles into one file. Neither yt-dlp nor FFmpeg ships in the installer: the app downloads them from their official builds the first time you download a YouTube video.

The YouTube downloads, the new name and look, and the fixes on top were vibe coded with AI coding tools. Report problems [here](https://github.com/${REPO}/issues), not to Plexo.`

const FIRST_LAUNCH = `## First launch

The installers aren't signed with a paid certificate, so you'll see a warning the first time:
- **Windows:** at "Windows protected your PC", click **More info**, then **Run anyway**.
- **macOS:** if macOS says it can't check the app, right-click it and choose **Open**, or go to System Settings → Privacy & Security → **Open Anyway**.

Licensed MIT. The copyright notice is Plexo's (copyright 2026 Anmol Kapil) and stays with the code.`
const entry = changelog.find((candidate) => candidate.version === tag)
if (!entry) {
  console.error(`No ${tag} entry in scripts/changelog.js — add one, then tag again.`)
  process.exit(1)
}
const whatsNew =
  "## What's new\n\n" +
  entry.items.map((item) => `- **${KIND[item.kind]}: ${item.title}.** ${item.text}`).join('\n')
if (arg === '--changelog') {
  console.log(whatsNew)
  process.exit(0)
}

const version = tag.slice(1)
// RPM names use a dot before the architecture; other builds use a hyphen or underscore.
const artifactName =
  /^bandwidthgoblin[-_](.+)(?:[-_](?:setup|x64|x86_64|amd64|arm64)\.(?:tar\.gz|[^.]+)|\.(?:x86_64|aarch64)\.rpm)$/
const dist = fileURLToPath(new URL('../dist/', import.meta.url))
const files = readdirSync(dist)
  .filter((name) => name.match(artifactName)?.[1] === version && downloads.describe(name))
  .map((name) => ({
    name,
    path: join(dist, name),
    size: statSync(join(dist, name)).size,
    url: `https://github.com/${REPO}/releases/download/${tag}/${name}`
  }))

if (files.length === 0) {
  console.error(
    `No ${version} builds in dist/ — run the build:mac, build:win and build:linux scripts.`
  )
  process.exit(1)
}

if (arg === '--files') {
  // What the app's updater reads (src/main/updater.ts): each OS's latest*.yml (a GitHub-published
  // build never writes an rc*.yml), the zips macOS installs from, and blockmaps, which let an
  // update download only what changed.
  // Named after the build they belong to, so read its version the same way (1.0.0 must not take
  // 1.0.0-rc.15's).
  const buildOf = (name) => name.replace(/\.blockmap$/, '').replace(/-mac\.zip$/, '.zip')
  const updateFiles = readdirSync(dist).filter(
    (name) =>
      /^latest(-[a-z0-9-]+)?\.yml$/.test(name) ||
      ((name.endsWith('-mac.zip') || name.endsWith('.blockmap')) &&
        buildOf(name).match(artifactName)?.[1] === version)
  )
  // Without them the release is invisible to every installed app.
  const channelFiles = updateFiles.filter((name) => name.endsWith('.yml'))
  if (channelFiles.length === 0) {
    console.error('No latest*.yml in dist/ — the app could never update to this release.')
    process.exit(1)
  }
  // Channel files carry no version in their name, so one left over from an older build would
  // point every app at that build.
  for (const name of channelFiles) {
    if (!readFileSync(join(dist, name), 'utf-8').includes(`version: ${version}\n`)) {
      console.error(`dist/${name} isn't for ${version} — rebuild that platform.`)
      process.exit(1)
    }
  }
  console.log(
    [...files.map((file) => file.path), ...updateFiles.map((name) => join(dist, name))].join('\n')
  )
} else {
  console.log([CREDITS, whatsNew, downloads.markdown(files, HELP), FIRST_LAUNCH].join('\n\n'))
  console.error(`${files.length} files: ${files.map((file) => file.name).join(', ')}`)
}
