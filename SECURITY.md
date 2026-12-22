# Security policy

## Reporting a vulnerability

Please don't open a public issue for a security problem. Report it privately through GitHub instead: open the [Security tab](https://github.com/artsbyankit/BandwidthGoblin/security) and click **Report a vulnerability**. Only the maintainer can see the report.

A useful report includes:

- what an attacker can do, and what they need first (a crafted link or file, a malicious website, code already running on the computer)
- the steps or a small test that shows it, and the BandwidthGoblin version and operating system
- a suggested fix, if you have one

## What to expect

BandwidthGoblin is maintained by one person, so these are aims rather than promises:

- a reply within a week
- an assessment, and a planned fix or an explanation, within a few weeks
- a new release once it's fixed, which reaches users through automatic updates

The advisory is published once the fix has been released, with credit to you unless you'd rather stay anonymous. Please keep the details private until then.

## Supported versions

Only the latest release gets security fixes. BandwidthGoblin updates itself, so most people are already on it.

## Scope

In scope:

- the BandwidthGoblin app for macOS, Windows, and Linux, including its download, torrent, and update code
- the browser extension in `extension/`
- the release workflows and build setup in this repository

A problem that is in Plexo itself, which BandwidthGoblin is built on, is worth reporting to [Plexo](https://github.com/anmolkapil/plexo/security) too.

Out of scope:

- problems in a dependency that BandwidthGoblin doesn't expose (please report those upstream)
- a malicious server sending the wrong content for a link you chose to download, unless BandwidthGoblin makes it worse (for example, by writing outside the folder you picked)
