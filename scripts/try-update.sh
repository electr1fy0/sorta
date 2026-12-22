#!/usr/bin/env bash
# Updates an installed Sorta for real: once with `sorta update`, and once by the app itself.
# For throwaway machines, such as the ones that build releases.
#
#   scripts/try-update.sh <old> <new>
#
# Both are folders made by package.sh. The old one has to be built with
# SORTA_RELEASES=http://127.0.0.1:8765, and the new one with version 99.0.0.
set -euo pipefail

old=$(cd "$1" && pwd) new=$(cd "$2" && pwd)
temp=$(mktemp -d)
export SORTA_DIR=$temp/data
unset APPIMAGE_EXTRACT_AND_RUN
case $(uname -m) in arm64 | aarch64) arch=aarch64 ;; *) arch=x86_64 ;; esac

# The same addresses as on GitHub.
(cd "$new" && sha256sum -- * >"$temp/sums" 2>/dev/null || shasum -a 256 -- * >"$temp/sums")
# Windows puts a star before each name. The releases are made on Linux.
sed 's/ \*/  /' "$temp/sums" >"$new/sorta_99.0.0_checksums.txt"
cat >"$temp/serve.py" <<'PY'
import http.server, os, sys
class Handler(http.server.SimpleHTTPRequestHandler):
    def do_HEAD(self): self.answer(super().do_HEAD)
    def do_GET(self): self.answer(super().do_GET)
    def answer(self, serve):
        if self.path == "/latest":
            self.send_response(302)
            self.send_header("Location", "/tag/v99.0.0")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif self.path == "/tag/v99.0.0":
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()
        else:
            self.path = self.path.replace("/download/v99.0.0/", "/")
            serve()
os.chdir(sys.argv[1])
http.server.ThreadingHTTPServer(("127.0.0.1", 8765), Handler).serve_forever()
PY
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else echo "$1"; fi; }
python=$(command -v python3 || command -v python)
"$python" -I "$(native "$temp/serve.py")" "$(native "$new")" 2>"$temp/requests" &
server=$!

case $(uname) in
  Darwin)
    root=/Applications/Sorta.app
    command=$HOME/.local/bin/sorta
    app=$root/Contents/MacOS/sorta-app
    install() {
      mkdir -p "$temp/disk" "$HOME/.local/bin"
      hdiutil attach -quiet -nobrowse -readonly -mountpoint "$temp/disk" "$old"/*.dmg
      rm -rf $root
      ditto "$temp/disk/Sorta.app" $root
      hdiutil detach -quiet -force "$temp/disk"
      ln -sf $root/Contents/Resources/bin/sorta "$command"
    }
    open_app() { open --env "SORTA_DIR=$SORTA_DIR" $root; }
    ;;
  Linux)
    export XDG_DATA_HOME=$temp/share
    root=$XDG_DATA_HOME/sorta-app
    command=$HOME/.local/bin/sorta
    app=$root/usr/bin/sorta-app
    install() {
      mkdir -p "$XDG_DATA_HOME" "$HOME/.local/bin"
      rm -rf "$root"
      chmod +x "$old"/*.AppImage
      (cd "$XDG_DATA_HOME" && "$old"/*.AppImage --appimage-extract >/dev/null && mv squashfs-root sorta-app)
      ln -sf "$root/usr/share/sorta-app/bin/sorta" "$command"
    }
    open_app() { "$app" & }
    ;;
  *)
    SORTA_DIR=$(cygpath -w "$SORTA_DIR")
    root=$(cygpath -u "$LOCALAPPDATA")/Programs/Sorta
    command=$(cygpath -u "$LOCALAPPDATA")/Microsoft/WindowsApps/sorta.exe
    app=$root/sorta-app.exe
    install() {
      "$old"/*"$arch"-setup.exe --quiet --no-launch
      [ -e "$app" ] || { find "$(dirname "$root")" -maxdepth 2 >&2; exit 1; }
      cp "$root/bin/sorta.exe" "$command"
    }
    open_app() { "$app" & }
    ;;
esac

is_open() {
  if [ "$(uname -o 2>/dev/null)" = Msys ]; then tasklist | grep -q sorta-app.exe; else pgrep -x sorta-app >/dev/null; fi
}
close_app() {
  if [ "$(uname -o 2>/dev/null)" = Msys ]; then taskkill //F //IM sorta-app.exe >/dev/null; else pkill -x sorta-app; fi
  for _ in $(seq 50); do is_open || return 0; sleep 0.2; done
  return 1
}
finish() {
  code=$?
  [ $code = 0 ] || { echo "It didn't work." >&2; cat "$temp/requests" "$temp/data/update.json" >&2 || true; ls -la "$(dirname "$root")" >&2; }
  close_app 2>/dev/null || true
  kill $server 2>/dev/null || true
}
trap finish EXIT
version() { "$1" version | tr -d '\r'; }
inside() { case $(uname) in Darwin) echo $root/Contents/Resources/bin/sorta ;; Linux) echo "$root/usr/share/sorta-app/bin/sorta" ;; *) echo "$root/bin/sorta.exe" ;; esac; }
wait_for() {
  for _ in $(seq 90); do if "$@" 2>/dev/null; then return; fi; sleep 1; done
  echo "Waited too long: $*" >&2
  return 1
}
is_new() { [ "$(version "$(inside)")" = "sorta 99.0.0" ]; }

echo "1. The command"
install
version "$command"
"$command" update
is_new
[ "$(version "$command")" = "sorta 99.0.0" ]
"$command" update | grep -q "is the latest version"

echo "2. The app"
install
[ "$(version "$command")" != "sorta 99.0.0" ]
open_app
wait_for grep -q '"new"' "$temp/data/update.json"
echo "The new version is ready."
if is_new; then echo "It was replaced too early" >&2; exit 1; fi
close_app
open_app
wait_for is_new
sleep 5
wait_for is_open
sleep 20
is_open
left=$(find "$(dirname "$root")" -maxdepth 1 -name '.*update-*')
[ -z "$left" ] || { echo "Left behind: $left" >&2; exit 1; }
echo "Both ways work."
