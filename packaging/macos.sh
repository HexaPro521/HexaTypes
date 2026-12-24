#!/bin/sh
# Packs a built program: packaging/macos.sh <hexatypes binary> <output folder>
set -e
bin="$1"; out="$2"; here=$(cd "$(dirname "$0")" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../Cargo.toml" | head -1)
app="$out/HexaTypes.app"
rm -rf "$app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/hexatypes"
sed "s/@VERSION@/$version/" "$here/Info.plist" > "$app/Contents/Info.plist"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
set="$work/icon.iconset"; mkdir "$set"
for s in 16 32 128 256 512; do
    sips -z $s $s "$here/icon.png" --out "$set/icon_${s}x$s.png" >/dev/null
    sips -z $((s * 2)) $((s * 2)) "$here/icon.png" --out "$set/icon_${s}x$s@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Contents/Resources/icon.icns"
# Apple silicon only runs signed programs. "-" signs without an identity;
# set SIGN_IDENTITY to a Developer ID to sign properly (and notarize afterwards).
codesign --force --options runtime --sign "${SIGN_IDENTITY:--}" "$app"
mkdir "$work/disk"; cp -R "$app" "$work/disk/"; ln -s /Applications "$work/disk/Applications"
hdiutil create -quiet -ov -volname HexaTypes -srcfolder "$work/disk" -format UDZO "$out/HexaTypes-$version-macos-universal.dmg"
