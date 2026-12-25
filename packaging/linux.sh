#!/bin/sh
# Packs a built program: packaging/linux.sh <hexatypes binary> <output folder>
set -e
bin=$(realpath "$1"); mkdir -p "$2"; out=$(realpath "$2")
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Byte 18 of an ELF file names the processor.
case $(od -An -tu1 -j18 -N1 "$bin" | tr -d ' ') in
    62) arch=amd64 name=linux-x64 ;;
    3) arch=i386 name=linux-x86 ;;
    40) arch=armhf name=linux-armv7 ;;
    *) echo "unknown processor" >&2; exit 1 ;;
esac
libc=$(grep -aoE 'GLIBC_2\.[0-9]+' "$bin" | sed 's/GLIBC_//' | sort -Vu | tail -1)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

dir="$work/hexatypes-$version"
install -Dm755 "$bin" "$dir/hexatypes"
install -m755 packaging/install.sh "$dir/"
install -m644 packaging/hexatypes.desktop "$dir/"
install -m644 web/icon.svg "$dir/hexatypes.svg"
tar -C "$work" --owner=0 --group=0 -czf "$out/HexaTypes-$version-$name.tar.gz" "hexatypes-$version"

deb="$work/deb"
install -Dm755 "$bin" "$deb/usr/bin/hexatypes"
install -Dm644 packaging/hexatypes.desktop "$deb/usr/share/applications/hexatypes.desktop"
install -Dm644 web/icon.svg "$deb/usr/share/icons/hicolor/scalable/apps/hexatypes.svg"
mkdir -p "$deb/DEBIAN"
chmod -R u=rwX,go=rX "$deb"
cat > "$deb/DEBIAN/control" <<EOF
Package: hexatypes
Version: $version
Architecture: $arch
Section: editors
Priority: optional
Maintainer: HexaPro521 <224296389+HexaPro521@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: libc6 (>= $libc), libgcc-s1, libgl1, libegl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libvulkan1, mesa-vulkan-drivers, libwayland-client0, libwayland-egl1, xdg-desktop-portal | zenity
Description: Text editor with tabs, multiple cursors and search in files
 HexaTypes edits text and code, and keeps unsaved text between starts.
EOF
dpkg-deb --root-owner-group --build "$deb" "$out/HexaTypes-$version-$name.deb"
