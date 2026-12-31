#!/bin/sh
# Makes dittoKEYS.app around the executable, and the zip of it that a release has. Needs macOS.
#   mac-package/pack.sh <executable> <version> <zip>
# The signature is ad hoc: Apple silicon runs nothing unsigned, but macOS still asks about a download from an unknown maker.
set -eu
executable=$1 version=$2 zip=$3
here=$(cd "$(dirname "$0")" && pwd)
made=$(mktemp -d)
trap 'rm -rf "$made"' EXIT
app=$made/dittoKEYS.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$made/icon.iconset" "$(dirname "$zip")"
cp "$executable" "$app/Contents/MacOS/dittoKEYS"
chmod 755 "$app/Contents/MacOS/dittoKEYS"

for size in 16 32 128 256 512; do
  for scale in 1 2; do
    pixels=$((size * scale))
    name=icon_${size}x$size
    [ $scale = 1 ] || name=$name@2x
    sips -z $pixels $pixels "$here/../configurator/icons/dittoKEYS.png" --out "$made/icon.iconset/$name.png" > /dev/null
  done
done
iconutil -c icns "$made/icon.iconset" -o "$app/Contents/Resources/dittoKEYS.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>dittoKEYS</string>
  <key>CFBundleDisplayName</key><string>dittoKEYS</string>
  <key>CFBundleIdentifier</key><string>cat.isy.dittokeys</string>
  <key>CFBundleExecutable</key><string>dittoKEYS</string>
  <key>CFBundleIconFile</key><string>dittoKEYS</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

codesign --force --deep --sign - "$app"
# As a dittoKEYS does before it takes this for its next version.
codesign --verify --deep --strict --verbose=2 "$app"
rm -f "$zip"
/usr/bin/ditto -c -k --keepParent "$app" "$zip"
