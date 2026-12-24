#!/bin/sh
# Starts the packed app the way a user does and checks what it did. Needs a Mac with a desktop session.
set -e
app="$1"; shots="$2"; mkdir -p "$shots"
data="$HOME/Library/Application Support/HexaTypes"
session="$data/session.json"
fail() { echo "FAILED: $1"; screencapture -x "$shots/failure.png" || true; cat "$session" 2>/dev/null || true
    for r in "$HOME"/Library/Logs/DiagnosticReports/hexatypes*; do [ -f "$r" ] && head -c 6000 "$r"; done
    echo "-- started directly:"
    RUST_BACKTRACE=1 "$app/Contents/MacOS/hexatypes" /tmp/first.rs & sleep 6; kill $! 2>/dev/null
    exit 1
}
wait_for() { # description, command
    i=0; until sh -c "$2"; do i=$((i + 1)); [ $i -lt 40 ] || fail "$1"; sleep 0.5; done; echo "ok  $1"
}
export session
running='pgrep -x hexatypes >/dev/null'
codesign --verify --strict "$app"
lipo -info "$app/Contents/MacOS/hexatypes"
printf 'fn main() {\n    println!("hi");\n}\n' > /tmp/first.rs
printf 'second\n' > /tmp/second.txt

open -a "$PWD/$app" /tmp/first.rs
wait_for "a file starts the app" 'grep -q first.rs "$session" 2>/dev/null'
sleep 2; screencapture -x "$shots/first.png" || true
open -a "$PWD/$app" /tmp/second.txt
wait_for "a second file opens in the running app" 'grep -q second.txt "$session"'
[ "$(pgrep -x hexatypes | wc -l)" -eq 1 ] || fail "one process"

# Typing and Cmd shortcuts through the system's own input path.
if osascript -e 'tell application "System Events" to keystroke "typed "'; then
    osascript -e 'tell application "System Events" to keystroke "s" using command down'
    wait_for "typing and Cmd+S" 'grep -q "typed second" /tmp/second.txt'
    osascript -e 'tell application "System Events" to keystroke "unsaved "'
    sleep 0.5; screencapture -x "$shots/second.png" || true
    osascript -e 'tell application "System Events" to keystroke "q" using command down'
else
    echo "skipped: this machine doesn't allow simulated typing"
    osascript -e 'tell application "HexaTypes" to quit'
fi
wait_for "quit" "! $running"
"$app/Contents/MacOS/hexatypes" >/dev/null 2>&1 &
sleep 4; screencapture -x "$shots/restart.png" || true
grep -rq unsaved "$data/backups" && echo "ok  unsaved text kept after Quit" || fail "unsaved text after Quit"
pkill -x hexatypes || true
