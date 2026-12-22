#!/usr/bin/env bash
# Installs the package in dist/ on this system and runs the sorta command that comes with it.
# For throwaway machines, such as the ones that build releases.
set -euxo pipefail
cd "$(dirname "$0")/../dist"

case $(uname) in
  Darwin)
    mount=$(mktemp -d)
    hdiutil attach -nobrowse -readonly -mountpoint "$mount" ./*.dmg
    codesign --verify --deep --strict "$mount/Sorta.app"
    "$mount/Sorta.app/Contents/Resources/bin/sorta" version
    hdiutil detach "$mount"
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
    "$app" --uninstall --quiet
    for _ in $(seq 20); do [ -e "$app" ] || break; sleep 1; done
    [ ! -e "$app" ]
    ;;
esac
