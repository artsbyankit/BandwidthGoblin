# BandwidthGoblin for Android

The Android app, on the same engine as the computer version ([crates/bg-core](../crates/bg-core)):
one file over Wi-Fi, mobile data and a USB network adapter at once. All Rust, no Java or Kotlin.

To install it, see [the main page](../README.md#android-8-or-newer). What works and what isn't tried
is in [the checklist](../STATUS.md).

BandwidthGoblin is based on [Plexo](https://github.com/anmolkapil/plexo) by Anmol Kapil (MIT). The font
is Inter (SIL Open Font License, `assets/fonts/Inter-OFL.txt`). Every library inside and its licence
is in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

## Build it yourself

The screens run in a window on a computer, with the real engine or a stand-in:

```bash
cargo run -p bg-preview
BG_ENGINE=real cargo run -p bg-preview
cargo test --workspace
```

The app file needs a Mac with JDK 17, the Android SDK (build tools 35.0.1, platform 35), an NDK
(r27 or newer) and `cargo install cargo-apk`:

```bash
rustup target add aarch64-linux-android
scripts/apk.sh
```

It comes out signed with your own test key, so it can't be installed over the published one.

| Folder | What is in it |
| --- | --- |
| `crates/bg-ui` | the screens |
| `crates/bg-engine` | connects them to the engine |
| `crates/bg-android` | the app: what it asks of the phone |
| `crates/bg-dex` | writes the two tiny classes Android insists on, from Rust |
| `crates/bg-preview` | the screens in a window, not shipped |
