#!/usr/bin/env bash
# Opens the real app with a throwaway home and checks that it sorts a file that arrives.
# On a Mac and on Windows it also puts that file back from the menu bar or system tray and turns
# watching off there, with real clicks. On a Mac it checks that the folder picker opens.
# Leaves a picture of the screen in dist/ where the system can take one.
set -euo pipefail
cd "$(dirname "$0")/.."

native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
home=$(native "$(mktemp -d)")
app=target/debug/sorta-app
mkdir -p "$home/Downloads" "$home/data" dist
echo "{\"folders\":[{\"path\":\"$home/Downloads\",\"automatic\":true}]}" >"$home/data/app.json"

# On a Mac, asks about the app's windows, and clicks at a place in one of them.
ask() { osascript -e "tell application \"System Events\" to tell process \"sorta-app\" to $1"; }
keys() {
  osascript -e "tell application \"System Events\"
    set frontmost of process \"sorta-app\" to true
    delay 1
    keystroke \"$1\" using command down
  end tell"
  sleep 4
}
click() {
  osascript -l JavaScript -e 'function run([place, size, right, down, button]) {
    ObjC.import("CoreGraphics")
    const [x, y] = place.split(", ").map(Number), [width, height] = size.split(", ").map(Number)
    const at = { x: x + width * right, y: y + height * down }
    const kinds = button === "right"
      ? [$.kCGEventMouseMoved, $.kCGEventRightMouseDown, $.kCGEventRightMouseUp, $.kCGMouseButtonRight]
      : [$.kCGEventMouseMoved, $.kCGEventLeftMouseDown, $.kCGEventLeftMouseUp, $.kCGMouseButtonLeft]
    for (const type of kinds.slice(0, 3)) {
      $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), type, at, kinds[3]))
      delay(0.1)
    }
  }' "$(ask "get position of $1")" "$(ask "get size of $1")" "$2" "$3" "${4:-left}"
  sleep 3
}

not_watching() { tr -d ' \n' <"$home/data/app.json" | grep -q '"automatic":false'; }

SORTA_DIR=$home/data "$app" &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep 10
# Closing it with the keys that usually quit must not stop the watching.
if [ "$(uname)" = Darwin ]; then
  keys q
  [ "$(ask "count windows")" = 0 ] || { echo "Command-Q didn't close the window" >&2; exit 1; }
fi
echo bill >"$home/Downloads/Bill.pdf"
for _ in $(seq 30); do
  [ -e "$home/Downloads/Documents/Bill.pdf" ] && break
  sleep 1
done
[ -e "$home/Downloads/Documents/Bill.pdf" ] || { echo "the new file wasn't sorted" >&2; exit 1; }

case $(uname) in
  Darwin)
    icon='menu bar item 1 of menu bar 2' list='window "Today in Sorta"'
    click "$icon" 0.5 0.5
    screencapture -x dist/today.png
    click "$list" 0.88 0.22
    [ -e "$home/Downloads/Bill.pdf" ] || { echo "the menu bar didn't put the file back" >&2; exit 1; }
    click "$icon" 0.5 0.5
    [ "$(ask "exists $list")" = false ] || { echo "the list didn't close" >&2; exit 1; }
    click "$icon" 0.5 0.5 right
    click "$list" 0.91 0.79
    not_watching || { echo "the menu bar didn't turn watching off" >&2; exit 1; }
    click "$list" 0.82 0.93
    keys o
    screencapture -x dist/screen.png
    pickers=$(osascript -e 'tell application "System Events" to count sheets of window 1 of process "sorta-app"')
    [ "$pickers" = 1 ] || { echo "the folder picker didn't open" >&2; exit 1; }
    ;;
  MINGW* | MSYS*)
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts/smoke.ps1 "$home/Downloads"
    not_watching || { echo "the system tray didn't turn watching off" >&2; exit 1; }
    ;;
esac

kill -0 $pid || { echo "the app closed by itself" >&2; exit 1; }
echo "The app is running and sorted the new file."

if [ "$(uname)" = Darwin ]; then
  osascript -e 'tell application "System Events" to key code 53'
  sleep 2
  ask 'click last menu item of menu 1 of menu bar item 2 of menu bar 1' >/dev/null
  sleep 3
  ! kill -0 $pid 2>/dev/null || { echo "Quit in the menu didn't quit" >&2; exit 1; }
fi
