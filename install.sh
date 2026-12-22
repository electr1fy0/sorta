#!/bin/sh
# Installs Sorta, the app and the sorta command, on macOS and Linux. Run it again to update.
#
#   curl -fsSL https://raw.githubusercontent.com/electr1fy0/sorta/main/install.sh | sh
#
# It only writes to your home folder, and to /Applications on a Mac.
set -eu

releases=https://github.com/electr1fy0/sorta/releases

fail() {
  echo "Sorta wasn't installed: $1" >&2
  exit 1
}

fetch() { curl -fsSL --retry 3 -o "$2" "$1" || fail "couldn't download $1"; }

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Downloads a file of the latest release and checks it.
download() {
  file=$1
  echo "Downloading Sorta $version..."
  fetch "$releases/download/v$version/$file" "$temp/$file"
  fetch "$releases/download/v$version/sorta_${version}_checksums.txt" "$temp/sums"
  expected=$(awk -v file="$file" '$2 == file { print $1 }' "$temp/sums")
  [ -n "$expected" ] && [ "$(sha256 "$temp/$file")" = "$expected" ] || fail "the download is damaged"
}

install_mac() {
  download "sorta-app-macos-$arch.dmg"
  mkdir "$temp/disk"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$temp/disk" "$temp/$file" || fail "couldn't open the download"
  mounted=$temp/disk
  apps=/Applications
  [ -w "$apps" ] || apps=$HOME/Applications
  mkdir -p "$apps"
  # Copied first, so a problem halfway leaves the old version alone.
  rm -rf "$apps/.Sorta.new"
  ditto "$mounted/Sorta.app" "$apps/.Sorta.new"
  rm -rf "$apps/Sorta.app"
  mv "$apps/.Sorta.new" "$apps/Sorta.app"
  link "$apps/Sorta.app/Contents/Resources/bin/sorta" sorta
  where="Open Sorta from $apps"
}

install_linux() {
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  download "sorta-app-linux-$arch.AppImage"
  # Unpacked, because running an AppImage needs FUSE, which many systems don't have.
  chmod +x "$temp/$file"
  (cd "$temp" && "./$file" --appimage-extract >/dev/null) || fail "couldn't unpack the download"
  new=$temp/squashfs-root
  [ -x "$new/usr/bin/sorta-app" ] || fail "the download has no app in it"
  chmod -R u+rwX,go+rX "$new"
  mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
  rm -rf "$data/.sorta-app.new"
  mv "$new" "$data/.sorta-app.new"
  rm -rf "$data/sorta-app"
  mv "$data/.sorta-app.new" "$data/sorta-app"

  id=io.github.electr1fy0.sorta
  cp "$data/sorta-app/$id.svg" "$data/icons/hicolor/scalable/apps/"
  sed "s|^Exec=[^ ]*|Exec=\"$data/sorta-app/usr/bin/sorta-app\"|" "$data/sorta-app/$id.desktop" \
    >"$data/applications/$id.desktop"
  link "$data/sorta-app/usr/share/sorta-app/bin/sorta" sorta
  link "$data/sorta-app/usr/bin/sorta-app" sorta-app
  where="Open Sorta from your apps, or run sorta-app"
}

link() {
  mkdir -p "$HOME/.local/bin"
  ln -sf "$1" "$HOME/.local/bin/$2"
}

# Makes new terminals look in ~/.local/bin.
add_to_path() {
  case :$PATH: in *":$HOME/.local/bin:"*) return ;; esac
  case ${SHELL:-} in
    */zsh) profile=$HOME/.zprofile ;;
    */bash) profile=$HOME/.bashrc ;;
    *) profile=$HOME/.profile ;;
  esac
  if ! grep -qs '\.local/bin' "$profile"; then
    printf '\nexport PATH="$HOME/.local/bin:$PATH"\n' >>"$profile"
    echo "Added ~/.local/bin to your PATH in $profile."
  fi
  new_terminal="Open a new terminal, then "
}

main() {
  command -v curl >/dev/null || fail "it needs curl"
  case $(uname -m) in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "there is no version for $(uname -m) processors" ;;
  esac
  # A terminal that runs under Rosetta says x86_64 on Apple Silicon.
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" != 1 ] || arch=aarch64

  latest=$(curl -fsSLI --retry 3 -o /dev/null -w '%{url_effective}' "$releases/latest") || fail "couldn't reach GitHub"
  version=${latest##*/v}
  case $version in [0-9]*) ;; *) fail "couldn't find the latest version" ;; esac

  temp=$(mktemp -d)
  mounted=
  trap '[ -z "$mounted" ] || hdiutil detach -quiet -force "$mounted" || true; rm -rf "$temp"' EXIT
  trap 'exit 1' INT TERM

  new_terminal=
  case $(uname -s) in
    Darwin) install_mac ;;
    Linux) install_linux ;;
    *) fail "this is for macOS and Linux" ;;
  esac
  add_to_path

  echo "Sorta $version is installed."
  if pgrep -x sorta-app >/dev/null 2>&1; then
    echo "Sorta is running. Quit it and open it again to use this version."
  else
    echo "$where."
  fi
  echo "${new_terminal:-To use the command, }run: sorta --help"
}

# Last, so nothing runs if the download of this script stops halfway.
main
