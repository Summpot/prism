#!/usr/bin/env bash
set -euo pipefail
VERSION=$1
DMG_ARCH=$2
case "$3" in
  /*) BIN_PATH=$3 ;;
  *) BIN_PATH="$PWD/$3" ;;
esac
repo=$PWD
OUTDIR=$PWD/artifacts
mkdir -p "$OUTDIR"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"

# Assemble the URL-handling bundle and icon.
mkdir -p Prism.app/Contents/MacOS
mkdir -p Prism.app/Contents/Resources
cp -v "${BIN_PATH}" Prism.app/Contents/MacOS/prism-gui
chmod +x Prism.app/Contents/MacOS/prism-gui

# Generate icon.icns from icon.png
mkdir -p Prism.iconset
sips -z 16 16     "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_16x16.png
sips -z 32 32     "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_16x16@2x.png
sips -z 32 32     "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_32x32.png
sips -z 64 64     "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_32x32@2x.png
sips -z 128 128   "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_128x128.png
sips -z 256 256   "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_128x128@2x.png
sips -z 256 256   "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_256x256.png
sips -z 512 512   "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_256x256@2x.png
sips -z 512 512   "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_512x512.png
sips -z 1024 1024 "$repo"/crates/prism/icons/icon.png --out Prism.iconset/icon_512x512@2x.png
iconutil -c icns Prism.iconset -o Prism.app/Contents/Resources/icon.icns

sed "s/{{VERSION}}/${VERSION%%[-+]*}/g" "$repo"/packaging/macos/Info.plist > Prism.app/Contents/Info.plist

# Ad-hoc code sign
codesign --force --deep -s - Prism.app

# Package DMG
mkdir -p "$work/dmg"
cp -R Prism.app "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -volname "Prism" -srcfolder "$work/dmg" -ov -format UDZO "${OUTDIR}/Prism_${VERSION}_${DMG_ARCH}.dmg"

# App bundle tarball for the updater
tar -czf "${OUTDIR}/Prism_${VERSION}_${DMG_ARCH}.app.tar.gz" Prism.app
