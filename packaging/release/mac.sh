#!/usr/bin/env bash
# The part of release.sh that runs on a Mac, in a clean copy of the commit:
#   mac.sh TAG
# Builds the programs, makes Auriscope.app, tries it, and zips it as
# ../auriscope-TAG-x86_64-macos.zip. What it keeps between builds is in ../target.
set -euo pipefail
export PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=$PWD/../target CARGO_TERM_COLOR=never
# The oldest macOS it is tried on: the Mac mini's.
LEAST=12.0
TAG=$1
VERSION=${TAG#v}
NAME=auriscope-$TAG-x86_64-macos
OUT=$PWD/../package
APP=$OUT/Auriscope.app

caffeinate -i cargo build --release --locked
programs=$CARGO_TARGET_DIR/release

rm -rf "$OUT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$programs/auriscope" "$programs/auriscope-cli" "$APP/Contents/MacOS/"

# The icon, from the one of the other systems.
set_dir=$(mktemp -d)/icon.iconset
mkdir -p "$set_dir"
for size in 16 32 64 128 256; do
  sips -z $size $size assets/icon.png --out "$set_dir/icon_${size}x${size}.png" >/dev/null
done
for size in 16 32 64 128; do
  cp "$set_dir/icon_$((size * 2))x$((size * 2)).png" "$set_dir/icon_${size}x${size}@2x.png"
done
rm "$set_dir/icon_64x64.png"
iconutil -c icns "$set_dir" -o "$APP/Contents/Resources/Auriscope.icns"

cat >"$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Auriscope</string>
  <key>CFBundleDisplayName</key><string>Auriscope</string>
  <key>CFBundleIdentifier</key><string>io.github.frdcmp.Auriscope</string>
  <key>CFBundleExecutable</key><string>auriscope</string>
  <key>CFBundleIconFile</key><string>Auriscope</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>$LEAST</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Auriscope records from the microphone.</string>
</dict>
</plist>
EOF

# Not signed by a developer: signed by itself, so that the system runs it at all
# once the person has said yes.
codesign --force --deep --sign - "$APP"

# Tried: the version, making a project, opening it.
try=$(mktemp -d)
said=$("$APP/Contents/MacOS/auriscope-cli" --version)
[ "$said" = "$VERSION" ] || { echo "the program says it is '$said', not $VERSION" >&2; exit 1; }
"$APP/Contents/MacOS/auriscope" --version >/dev/null
(cd "$try" && "$APP/Contents/MacOS/auriscope-cli" script template Try.csv >/dev/null \
  && "$APP/Contents/MacOS/auriscope-cli" project new Try.csv >/dev/null \
  && "$APP/Contents/MacOS/auriscope-cli" project check Try/Try.auri >/dev/null)

cp LICENSE README.md "$OUT/"
rm -f "../$NAME.zip"
(cd "$OUT" && ditto -c -k --sequesterRsrc . "../$NAME.zip")
echo "made $NAME.zip"
