#!/usr/bin/env bash
# Run from the repository root with the release binary and a local appimagetool.
set -euo pipefail
version=$1
target=$2
bin=$(realpath "$3")
tool=$(realpath "$4")
case "$target" in
    x86_64-unknown-linux-gnu) deb_arch=amd64; arch=x86_64 ;;
    aarch64-unknown-linux-gnu) deb_arch=arm64; arch=aarch64 ;;
    *) echo "Unsupported desktop target $target" >&2; exit 1 ;;
esac
out=$PWD/artifacts
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
name="Prism_${version}_${deb_arch}"
desktop-file-validate packaging/linux/prism.desktop

# Share exactly the same installation tree across all three formats.
tree=$work/root
install -Dm755 "$bin" "$tree/usr/bin/prism-gui"
install -Dm644 packaging/linux/prism.desktop "$tree/usr/share/applications/prism.desktop"
install -Dm644 crates/prism/icons/icon.png "$tree/usr/share/icons/hicolor/512x512/apps/prism.png"

mkdir -p "$tree/DEBIAN"
cat > "$tree/DEBIAN/control" <<EOF
Package: prism
Version: ${version/-/\~}
Section: net
Priority: optional
Architecture: $deb_arch
Maintainer: Prism <support@prism.com>
Depends: $(paste -sd, packaging/linux/debian-runtime.txt)
Recommends: xdg-desktop-portal
Description: Prism tunnel client and administration console
EOF
dpkg-deb --root-owner-group --build "$tree" "$out/prism_${version}_${deb_arch}.deb"

# RPM creates BUILDROOT itself during %install.
mkdir -p "$work/rpm"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
cp -R "$tree/usr" "$work/rpm/SOURCES/"
cat > "$work/rpm/SPECS/prism.spec" <<EOF
Name: prism
Version: ${version%%[-+]*}
Release: 1
Summary: Prism tunnel client and administration console
License: MIT
Requires: xdg-utils, fontconfig, libwayland-client, libwayland-cursor
Requires: libX11-xcb, libXcursor, libXi, libxkbcommon, libxkbcommon-x11
%global debug_package %{nil}

%description
Native desktop client for Prism tunnels.

%install
mkdir -p %{buildroot}
cp -a %{_sourcedir}/usr %{buildroot}/

%files
/usr/bin/prism-gui
/usr/share/applications/prism.desktop
/usr/share/icons/hicolor/512x512/apps/prism.png
EOF
rpmbuild -bb --target "$arch" --define "_topdir $work/rpm" "$work/rpm/SPECS/prism.spec"
cp "$work/rpm/RPMS/$arch/"*.rpm "$out/prism_${version}_${deb_arch}.rpm"

appdir=$work/Prism.AppDir
mkdir "$appdir"
cp -R "$tree/usr" "$appdir/"
cp packaging/linux/prism.desktop crates/prism/icons/icon.png "$appdir/"
mv "$appdir/icon.png" "$appdir/prism.png"
install -m755 packaging/linux/AppRun "$appdir/AppRun"
ARCH=$arch "$tool" --appimage-extract-and-run "$appdir" "$out/$name.AppImage"
tar -czf "$out/$name.AppImage.tar.gz" -C "$out" "$name.AppImage"
