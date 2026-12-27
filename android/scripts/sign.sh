#!/bin/sh
# Signs the app file scripts/apk.sh made with the lasting key, which is not in this repository:
#   scripts/sign.sh /path/to/key.jks
# It asks for the key's password, and writes the checksum anew, as signing changes the file.
set -e
cd "$(dirname "$0")/../target/release/apk"
export JAVA_HOME="${JAVA_HOME:-$(ls -d "$HOME"/Library/Java/jdk-17*/Contents/Home | head -1)}"
BT="$HOME/Library/Android/sdk/build-tools/35.0.1"
"$BT/apksigner" sign --ks "$1" --out signed.apk BandwidthGoblin-android.apk
"$BT/zipalign" -c -P 16 4 signed.apk
rm -f signed.apk.idsig
mv signed.apk BandwidthGoblin-android.apk
"$BT/apksigner" verify --print-certs BandwidthGoblin-android.apk | grep -E "DN|SHA-256"
shasum -a 256 BandwidthGoblin-android.apk | tee BandwidthGoblin-android.apk.sha256
