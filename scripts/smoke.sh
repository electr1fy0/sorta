#!/usr/bin/env bash
# Opens the real app with a throwaway home and checks that it sorts a file that arrives.
# Leaves a picture of the screen in dist/ where the system can take one.
set -euo pipefail
cd "$(dirname "$0")/.."

native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
home=$(native "$(mktemp -d)")
app=target/debug/sorta-app
mkdir -p "$home/Downloads" "$home/data" dist
echo "{\"folders\":[{\"path\":\"$home/Downloads\",\"automatic\":true}]}" >"$home/data/app.json"

SORTA_DIR=$home/data "$app" &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
sleep 10
echo bill >"$home/Downloads/Bill.pdf"
for _ in $(seq 30); do
  [ -e "$home/Downloads/Documents/Bill.pdf" ] && break
  sleep 1
done

case $(uname) in
  Darwin)
    windows() { osascript -e 'tell application "System Events" to count windows of process "sorta-app"'; }
    before=$(windows)
    osascript -e 'tell application "System Events"
      set frontmost of process "sorta-app" to true
      delay 1
      keystroke "o" using command down
    end tell'
    sleep 4
    screencapture -x dist/screen.png
    sips -Z 1100 -s format jpeg -s formatOptions 50 dist/screen.png --out dist/screen.jpg >/dev/null
    echo "SCREEN $(base64 <dist/screen.jpg | tr -d '\n')"
    after=$(windows)
    echo "windows: $before, then $after"
    ;;
  MINGW* | MSYS*)
    powershell -NoProfile -Command '
      Add-Type -AssemblyName System.Windows.Forms, System.Drawing
      $area = [Windows.Forms.SystemInformation]::VirtualScreen
      $image = New-Object Drawing.Bitmap $area.Width, $area.Height
      [Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
      $image.Save("dist/screen.png")' || true ;;
esac

kill -0 $pid || { echo "the app closed by itself" >&2; exit 1; }
[ -e "$home/Downloads/Documents/Bill.pdf" ] || { echo "the new file wasn't sorted" >&2; exit 1; }
echo "The app is running and sorted the new file."
