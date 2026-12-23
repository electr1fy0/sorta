#!/usr/bin/env bash
# Installs the package in dist/ on this system and runs the sorta command that comes with it.
# For throwaway machines, such as the ones that build releases.
set -euxo pipefail
cd "$(dirname "$0")/../dist"

# Waits until a folder is in the app's list.
opened() {
  for _ in $(seq 30); do
    if grep -q "$2" "$1" 2>/dev/null; then return; fi
    sleep 1
  done
  echo "Sorta didn't open $2" >&2
  exit 1
}

case $(uname) in
  Darwin)
    mount=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$mount" ./*.dmg
    codesign --verify --deep --strict "$mount/Sorta.app"
    "$mount/Sorta.app/Contents/Resources/bin/sorta" version
    # What Finder does for "Sort with Sorta" in the right-click menu, while Sorta isn't running and while it is.
    ditto "$mount/Sorta.app" /Applications/Sorta.app
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/Sorta.app
    /System/Library/CoreServices/pbs -update
    for name in First Second; do
      mkdir -p "$HOME/$name folder"
      osascript -l JavaScript -e 'function run([folder]) {
        ObjC.import("AppKit")
        const board = $.NSPasteboard.pasteboardWithUniqueName
        board.clearContents
        board.writeObjects($([$.NSURL.fileURLWithPath(folder)]))
        if (!$.NSPerformService("Sort with Sorta", board)) throw new Error("the service did not run")
      }' "$HOME/$name folder"
      opened "$HOME/.sorta/app.json" "$name folder"
    done
    pkill -x sorta-app
    ;;
  Linux)
    sudo apt-get install -y -q ./*.deb
    sorta version
    test -x /usr/bin/sorta-app
    ;;
  *)
    installed=$(cygpath -u "$LOCALAPPDATA")/Programs
    ./*-setup.exe --quiet --no-launch
    command=$(find "$installed" -path '*bin/sorta.exe')
    "$command" version
    app=$(find "$installed" -name sorta-app.exe)
    # The first start puts "Sort with Sorta" into Explorer's right-click menu, and uninstalling takes it out.
    entry='HKCU\Software\Classes\Directory\shell\io.github.electr1fy0.sorta'
    "$app" --background &
    for _ in $(seq 30); do MSYS_NO_PATHCONV=1 reg query "$entry" && break; sleep 1; done
    MSYS_NO_PATHCONV=1 reg query "$entry" /s
    # What Explorer does for that entry, while Sorta is running.
    mkdir -p "$USERPROFILE/First folder"
    powershell -NoProfile -Command "(New-Object -ComObject Shell.Application).NameSpace(\$env:USERPROFILE).ParseName('First folder').InvokeVerb('io.github.electr1fy0.sorta')"
    opened "$(cygpath -u "$USERPROFILE")/.sorta/app.json" "First folder"
    "$app" --uninstall --quiet
    for _ in $(seq 30); do [ -e "$app" ] || break; sleep 1; done
    [ ! -e "$app" ]
    ! MSYS_NO_PATHCONV=1 reg query "$entry"
    ;;
esac
