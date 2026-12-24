#!/bin/sh
# Installs HexaTypes for the current user. "./install.sh remove" takes it away again.
set -e
cd "$(dirname "$0")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin"
if [ "$1" = remove ]; then
    rm -f "$bin/hexatypes" "$data/applications/hexatypes.desktop" "$data/icons/hicolor/scalable/apps/hexatypes.svg"
    echo "HexaTypes was removed. Settings and unsaved texts stay in ~/.config/HexaTypes."
    exit
fi
install -Dm755 hexatypes "$bin/hexatypes"
install -Dm644 hexatypes.svg "$data/icons/hicolor/scalable/apps/hexatypes.svg"
mkdir -p "$data/applications"
# The menu may not know ~/.local/bin, so name the full path.
sed "s|^Exec=hexatypes|Exec=\"$bin/hexatypes\"|" hexatypes.desktop > "$data/applications/hexatypes.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$data/applications" || true
echo "Installed. Start HexaTypes from the menu, or run $bin/hexatypes"
