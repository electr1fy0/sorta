#!/usr/bin/env bash
# Opens the real app with a throwaway home and checks that it sorts a file that arrives.
# On a Mac and on Windows it also puts that file back from the menu bar or system tray and pauses
# watching there, with real clicks. On a Mac it checks that the folder picker opens.
# Leaves a picture of the screen in dist/ where the system can take one.
set -euo pipefail
cd "$(dirname "$0")/.."

native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
home=$(native "$(mktemp -d)")
app=target/debug/sorta-app
mkdir -p "$home/Downloads/.sorta" "$home/data" dist
# A folder has no rules until someone chooses how to sort it.
echo "Documents = .pdf" >"$home/Downloads/.sorta/config"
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
    // A negative `down` is that many points up from the bottom, for a window whose height depends on its files.
    const at = { x: x + width * right, y: y + (down < 0 ? height + Number(down) : height * down) }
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

# On a Mac, drags a file from a Finder window onto the icon in the menu bar.
drop_on_icon() {
  osascript -e "tell application \"Finder\"
    activate
    open (POSIX file \"$1\" as alias)
    delay 2
    set current view of front window to icon view
    set toolbar visible of front window to false
    set bounds of front window to {100, 200, 700, 600}
    set position of item \"$2\" of (POSIX file \"$1\" as alias) to {150, 100}
    delay 2
  end tell"
  osascript -l JavaScript -e 'function run([place, size]) {
    ObjC.import("CoreGraphics")
    const [x, y] = place.split(", ").map(Number), [width, height] = size.split(", ").map(Number)
    const post = (type, x, y) =>
      $.CGEventPost($.kCGHIDEventTap, $.CGEventCreateMouseEvent($(), type, { x, y }, $.kCGMouseButtonLeft))
    // The window has a title bar above its files.
    const from = [250, 325], to = [x + width / 2, y + height / 2], steps = 40
    post($.kCGEventMouseMoved, ...from)
    delay(0.3)
    post($.kCGEventLeftMouseDown, ...from)
    delay(0.6)
    for (let i = 1; i <= steps; i++) {
      post($.kCGEventLeftMouseDragged, ...from.map((start, n) => start + ((to[n] - start) * i) / steps))
      delay(0.03)
    }
    delay(0.8)
    post($.kCGEventLeftMouseUp, ...to)
  }' "$(ask "get position of $icon")" "$(ask "get size of $icon")"
  sleep 4
}

not_watching() { tr -d ' \n' <"$home/data/app.json" | grep -q '"paused":true'; }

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
    click "$list" 0.88 0.18
    [ -e "$home/Downloads/Bill.pdf" ] || { echo "the menu bar didn't put the file back" >&2; exit 1; }
    click "$icon" 0.5 0.5
    [ "$(ask "exists $list")" = false ] || { echo "the list didn't close" >&2; exit 1; }
    click "$icon" 0.5 0.5 right
    click "$list" 0.09 -19
    not_watching || { echo "the menu bar didn't turn watching off" >&2; exit 1; }
    mkdir "$home/Work"
    echo plan >"$home/Work/Plan.pdf"
    drop_on_icon "$home/Work" Plan.pdf
    screencapture -x dist/dropped.png
    [ -e "$home/Downloads/Documents/Plan.pdf" ] || { echo "a file dropped on the icon wasn't sorted" >&2; exit 1; }
    osascript -e 'tell application "Finder" to close every window'
    [ "$(ask "exists $list")" = true ] || click "$icon" 0.5 0.5
    click "$list" 0.76 -19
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

# A folder from the right-click menu goes to the app that is open.
mkdir "$home/Other folder"
echo note >"$home/Other folder/Note.pdf"
SORTA_DIR=$home/data "$app" --sort "$home/Other folder"
sleep 3
grep -q "Other folder" "$home/data/app.json" || { echo "the folder from the right-click menu didn't open" >&2; exit 1; }
[ -e "$home/Other folder/Note.pdf" ] || { echo "it moved files without asking" >&2; exit 1; }

kill -0 $pid || { echo "the app closed by itself" >&2; exit 1; }
echo "The app is running and sorted the new file."

if [ "$(uname)" = Darwin ]; then
  osascript -e 'tell application "System Events" to key code 53'
  sleep 2
  ask 'click last menu item of menu 1 of menu bar item 2 of menu bar 1' >/dev/null
  sleep 3
  ! kill -0 $pid 2>/dev/null || { echo "Quit in the menu didn't quit" >&2; exit 1; }
fi
