#!/bin/sh
# Builds the phone app: cargo-apk compiles and writes the manifest, then the APK is packed again
# with what cargo-apk can't set:
#   - android:allowBackup="false" and data extraction rules: the download list and its links
#     never leave the phone in a backup or a phone-to-phone transfer;
#   - the library stored uncompressed and 16 KB aligned (Android 15+ page size), so it loads
#     in place;
#   - classes.dex, written by crates/bg-dex from Rust (Main and the download Service), and the
#     <service> element for it;
#   - no folder of this computer inside the library: source paths are rewritten at build time
#     (by environment, so no path is written into a file), and the build fails if one is left.
#   scripts/apk.sh             release build, signed with $CARGO_APK_RELEASE_KEYSTORE (and
#                              _PASSWORD); without them, with the local debug key (testing only)
#   scripts/apk.sh --debug     debug build
set -e
cd "$(dirname "$0")/.."
ROOT=$(pwd)
SDK="$HOME/Library/Android/sdk"
BT="$SDK/build-tools/35.0.1"
export PATH="$HOME/.cargo/bin:$PATH"
export JAVA_HOME="${JAVA_HOME:-$(ls -d "$HOME"/Library/Java/jdk-17*/Contents/Home | head -1)}"
export ANDROID_HOME="$SDK"
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$(ls -d "$SDK"/ndk/* | sort | tail -1)}"
export ANDROID_NDK_HOME="$ANDROID_NDK_ROOT"
NAME=BandwidthGoblin-android.apk
# Test-only switches are read at compile time: never from the shell into a release build.
unset BG_DEBUG_APP BG_LOG BG_MOVE_EXIT BG_MOVE_FAIL
if [ "$1" = --debug ]; then
  PROFILE=debug; FLAG=
  KEY="$HOME/.android/debug.keystore"; PASS=android
else
  PROFILE=release; FLAG=--release
  KEY="${CARGO_APK_RELEASE_KEYSTORE:-$HOME/.android/debug.keystore}"
  PASS="${CARGO_APK_RELEASE_KEYSTORE_PASSWORD:-android}"
  [ -n "$CARGO_APK_RELEASE_KEYSTORE" ] || echo "note: signed with the local debug key (for testing, not for release)"
fi
export CARGO_APK_RELEASE_KEYSTORE="$KEY" CARGO_APK_RELEASE_KEYSTORE_PASSWORD="$PASS"
# cargo-apk passes RUSTFLAGS on as CARGO_ENCODED_RUSTFLAGS, which overrides .cargo/config.toml,
# so the 16 KB page flag is given here too. Set for cargo-apk only (bg-dex below runs on the Mac).
# rustc lets the last matching prefix win, so the general one goes first.
PHONE_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 \
--remap-path-prefix=$HOME=~ \
--remap-path-prefix=$HOME/.cargo/registry/src=crates \
--remap-path-prefix=$HOME/.cargo/git/checkouts=git \
--remap-path-prefix=$HOME/.rustup=rustup \
--remap-path-prefix=$(dirname "$ROOT")=bg \
--remap-path-prefix=$ROOT=bga"
(cd crates/bg-android && RUSTFLAGS="$PHONE_RUSTFLAGS" cargo apk build $FLAG --target aarch64-linux-android)
SO="$ROOT/target/aarch64-linux-android/$PROFILE/libbg_android.so"
if strings "$SO" | grep -q "/Users/"; then
  echo "error: a folder of this computer is still inside the library:" >&2
  strings "$SO" | grep "/Users/" | head -5 >&2
  exit 1
fi

OUT="$ROOT/target/$PROFILE/apk"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
sed -e 's|<application |<application android:allowBackup="false" android:dataExtractionRules="@xml/no_backup" android:extractNativeLibs="false" |' \
  -e 's|<application |<queries><package android:name="app.ketchi"/><package android:name="org.mozilla.firefox"/><package android:name="org.mozilla.firefox_beta"/><package android:name="org.mozilla.fenix"/></queries><application |' \
  -e 's|</activity>|<meta-data android:name="android.app.shortcuts" android:resource="@xml/shortcuts"/></activity>|' \
  -e 's|</application>|<service android:name="io.github.artsbyankit.bandwidthgoblin.Service" android:exported="false" android:foregroundServiceType="dataSync"/></application>|' \
  "$OUT/AndroidManifest.xml" > "$WORK/AndroidManifest.xml"
grep -q 'allowBackup="false"' "$WORK/AndroidManifest.xml"
grep -q '<package android:name="app.ketchi"/>' "$WORK/AndroidManifest.xml"
grep -q 'foregroundServiceType="dataSync"' "$WORK/AndroidManifest.xml"
grep -q 'android:resource="@xml/shortcuts"' "$WORK/AndroidManifest.xml"
grep -q 'android:hasCode="true"' "$WORK/AndroidManifest.xml"
cp -R crates/bg-android/res "$WORK/res"
mkdir "$WORK/assets"
cp ../LICENSE THIRD-PARTY-LICENSES.txt assets/fonts/Inter-OFL.txt "$WORK/assets/"
"$BT/aapt" package -f -A "$WORK/assets" -M "$WORK/AndroidManifest.xml" -S "$WORK/res" \
  -I "$SDK/platforms/android-35/android.jar" -F "$WORK/base.apk"
mkdir -p "$WORK/lib/arm64-v8a"
cp "$SO" "$WORK/lib/arm64-v8a/"
cargo run -q --release -p bg-dex -- "$WORK/classes.dex"
"$BT/dexdump" "$WORK/classes.dex" > /dev/null
(cd "$WORK" && zip -q -0 base.apk lib/arm64-v8a/libbg_android.so && zip -q base.apk classes.dex)
"$BT/zipalign" -f -P 16 4 "$WORK/base.apk" "$WORK/aligned.apk"
"$BT/apksigner" sign --ks "$KEY" --ks-pass "pass:$PASS" --out "$OUT/$NAME" "$WORK/aligned.apk"
rm -f "$OUT/$NAME.idsig"
"$BT/zipalign" -c -P 16 4 "$OUT/$NAME"
# The SHA-256 checksum, published beside the download so anyone can check their copy is the
# exact file (same line format as `shasum -a 256`, so `shasum -a 256 -c` verifies it).
(cd "$OUT" && shasum -a 256 "$NAME" > "$NAME.sha256")
cat "$OUT/$NAME.sha256"
echo "$OUT/$NAME"
