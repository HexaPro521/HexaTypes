#!/bin/sh
# Packs a built program: packaging/linux.sh <hexatypes binary> <output folder>
set -e
bin=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2")
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

dir="$work/hexatypes-$version"
install -Dm755 "$bin" "$dir/hexatypes"
install -m755 packaging/install.sh "$dir/"
install -m644 packaging/hexatypes.desktop "$dir/"
install -m644 web/icon.svg "$dir/hexatypes.svg"
tar -C "$work" --owner=0 --group=0 -czf "$out/HexaTypes-$version-linux-x64.tar.gz" "hexatypes-$version"

deb="$work/deb"
install -Dm755 "$bin" "$deb/usr/bin/hexatypes"
install -Dm644 packaging/hexatypes.desktop "$deb/usr/share/applications/hexatypes.desktop"
install -Dm644 web/icon.svg "$deb/usr/share/icons/hicolor/scalable/apps/hexatypes.svg"
mkdir -p "$deb/DEBIAN"
chmod -R u=rwX,go=rX "$deb"
cat > "$deb/DEBIAN/control" <<EOF
Package: hexatypes
Version: $version
Architecture: amd64
Section: editors
Priority: optional
Maintainer: HexaPro521 <224296389+HexaPro521@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libgl1, libegl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, libwayland-egl1, xdg-desktop-portal | zenity
Description: Text editor with tabs, multiple cursors and search in files
 HexaTypes edits text and code, and keeps unsaved text between starts.
EOF
dpkg-deb --root-owner-group --build "$deb" "$out/HexaTypes-$version-linux-x64.deb"
