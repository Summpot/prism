#!/usr/bin/env bash
set -euo pipefail
: "${TARGET:?}" "${VERSION?}" "${CLEAN_VERSION?}"
cd -- "$(dirname "$0")/../.."

OUTDIR="artifacts"
mkdir -p "${OUTDIR}"

BIN_PATH="desktop_publish/prism"
cp -v "${BIN_PATH}" "${OUTDIR}/prism_${VERSION}_${TARGET}"

ARCH="amd64"
RPM_ARCH="x86_64"
APPIMAGE_ARCH="x86_64"
if [[ "${TARGET}" == "aarch64-unknown-linux-gnu" ]]; then
  ARCH="arm64"
  RPM_ARCH="aarch64"
  APPIMAGE_ARCH="aarch64"
fi

# 1. Debian Package (.deb)
DEBDIR="deb_package"
rm -rf "${DEBDIR}"
mkdir -p "${DEBDIR}/DEBIAN"
mkdir -p "${DEBDIR}/usr/bin"
mkdir -p "${DEBDIR}/usr/share/applications"
mkdir -p "${DEBDIR}/usr/share/icons/hicolor/512x512/apps"

cp "${BIN_PATH}" "${DEBDIR}/usr/bin/prism"
chmod 755 "${DEBDIR}/usr/bin/prism"
cp "packaging/linux/prism.desktop" "${DEBDIR}/usr/share/applications/prism.desktop"
cp "crates/prism/icons/icon.png" "${DEBDIR}/usr/share/icons/hicolor/512x512/apps/prism.png"

printf "Package: prism\nVersion: %s\nSection: utils\nPriority: optional\nArchitecture: %s\nMaintainer: Prism <support@prism.com>\nDescription: Prism lightweight client\n" "${CLEAN_VERSION}" "${ARCH}" > "${DEBDIR}/DEBIAN/control"
dpkg-deb --build "${DEBDIR}" "${OUTDIR}/prism_${VERSION}_${ARCH}.deb"

# 2. RPM Package (.rpm)
RPM_ROOT="rpm_root"
rm -rf "${RPM_ROOT}"
mkdir -p "${RPM_ROOT}/BUILD" "${RPM_ROOT}/RPMS" "${RPM_ROOT}/SOURCES" "${RPM_ROOT}/SPECS" "${RPM_ROOT}/SRPMS"
mkdir -p "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/bin"
mkdir -p "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/share/applications"
mkdir -p "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/share/icons/hicolor/512x512/apps"

cp "${BIN_PATH}" "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/bin/prism"
cp "packaging/linux/prism.desktop" "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/share/applications/prism.desktop"
cp "crates/prism/icons/icon.png" "${RPM_ROOT}/BUILDROOT/prism-${CLEAN_VERSION}-1.${RPM_ARCH}/usr/share/icons/hicolor/512x512/apps/prism.png"

printf "Name: prism\nVersion: %s\nRelease: 1\nSummary: Prism lightweight client\nLicense: MIT\n\n%%description\nPrism lightweight client\n\n%%files\n/usr/bin/prism\n/usr/share/applications/prism.desktop\n/usr/share/icons/hicolor/512x512/apps/prism.png\n" "${CLEAN_VERSION}" > "${RPM_ROOT}/SPECS/prism.spec"
rpmbuild -bb --target "${RPM_ARCH}" --define "_topdir $(pwd)/${RPM_ROOT}" "${RPM_ROOT}/SPECS/prism.spec" || true
if ls "${RPM_ROOT}/RPMS/${RPM_ARCH}/"*.rpm 1> /dev/null 2>&1; then
  cp "${RPM_ROOT}/RPMS/${RPM_ARCH}/"*.rpm "${OUTDIR}/prism_${VERSION}_${ARCH}.rpm"
fi

# 3. AppImage
APPDIR="AppDir"
rm -rf "${APPDIR}"
mkdir -p "${APPDIR}/usr/bin"
mkdir -p "${APPDIR}/usr/share/icons/hicolor/512x512/apps"
cp "${BIN_PATH}" "${APPDIR}/usr/bin/prism"
chmod 755 "${APPDIR}/usr/bin/prism"
cp "packaging/linux/prism.desktop" "${APPDIR}/prism.desktop"
cp "crates/prism/icons/icon.png" "${APPDIR}/prism.png"
cp "crates/prism/icons/icon.png" "${APPDIR}/usr/share/icons/hicolor/512x512/apps/prism.png"

{
  echo '#!/bin/sh'
  echo 'SELF=$(readlink -f "$0")'
  echo 'HERE=${SELF%/*}'
  echo 'export PATH="${HERE}/usr/bin:${PATH}"'
  echo 'exec "${HERE}/usr/bin/prism" "$@"'
} > "${APPDIR}/AppRun"
chmod +x "${APPDIR}/AppRun"

APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${APPIMAGE_ARCH}.AppImage"
curl -sSL -o appimagetool "${APPIMAGETOOL_URL}"
chmod +x appimagetool
ARCH="${APPIMAGE_ARCH}" ./appimagetool --appimage-extract-and-run "${APPDIR}" "${OUTDIR}/Prism_${VERSION}_${ARCH}.AppImage" || true
rm -f appimagetool

# Package AppImage tarball for updater
if [[ -f "${OUTDIR}/Prism_${VERSION}_${ARCH}.AppImage" ]]; then
  tar -czf "${OUTDIR}/Prism_${VERSION}_${ARCH}.AppImage.tar.gz" -C "${OUTDIR}" "Prism_${VERSION}_${ARCH}.AppImage"
fi
