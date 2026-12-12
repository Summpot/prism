#!/usr/bin/env bash
set -euo pipefail
: "${TARGET:?}" "${VERSION?}"
cd -- "$(dirname "$0")/../.."

OUTDIR="artifacts"
mkdir -p "${OUTDIR}"

BIN_PATH="desktop_publish/prism"
cp -v "${BIN_PATH}" "${OUTDIR}/prism_${VERSION}_${TARGET}"

DMG_ARCH="x64"
if [[ "${TARGET}" == "aarch64-apple-darwin" ]]; then
  DMG_ARCH="aarch64"
fi

# 1. Assemble Prism.app
rm -rf Prism.app
mkdir -p Prism.app/Contents/MacOS
mkdir -p Prism.app/Contents/Resources
cp -v "${BIN_PATH}" Prism.app/Contents/MacOS/prism
chmod +x Prism.app/Contents/MacOS/prism

# Generate icon.icns from icon.png
mkdir -p Prism.iconset
sips -z 16 16     crates/prism/icons/icon.png --out Prism.iconset/icon_16x16.png
sips -z 32 32     crates/prism/icons/icon.png --out Prism.iconset/icon_16x16@2x.png
sips -z 32 32     crates/prism/icons/icon.png --out Prism.iconset/icon_32x32.png
sips -z 64 64     crates/prism/icons/icon.png --out Prism.iconset/icon_32x32@2x.png
sips -z 128 128   crates/prism/icons/icon.png --out Prism.iconset/icon_128x128.png
sips -z 256 256   crates/prism/icons/icon.png --out Prism.iconset/icon_128x128@2x.png
sips -z 256 256   crates/prism/icons/icon.png --out Prism.iconset/icon_256x256.png
sips -z 512 512   crates/prism/icons/icon.png --out Prism.iconset/icon_256x256@2x.png
sips -z 512 512   crates/prism/icons/icon.png --out Prism.iconset/icon_512x512.png
sips -z 1024 1024 crates/prism/icons/icon.png --out Prism.iconset/icon_512x512@2x.png
iconutil -c icns Prism.iconset -o Prism.app/Contents/Resources/icon.icns
rm -rf Prism.iconset

sed "s/{{VERSION}}/${VERSION}/g" packaging/macos/Info.plist > Prism.app/Contents/Info.plist

# Ad-hoc code sign
codesign --force --deep -s - Prism.app

# 2. Package DMG
hdiutil create -volname "Prism" -srcfolder Prism.app -ov -format UDZO "${OUTDIR}/Prism_${VERSION}_${DMG_ARCH}.dmg"

# 3. Package App tarball for updater
tar -czf "${OUTDIR}/Prism_${VERSION}_${DMG_ARCH}.app.tar.gz" Prism.app
