#!/bin/sh
# Installs Sorta, the app and the sorta command, on macOS and Linux. Run it again to update.
#
#   curl -fsSL https://get.trysorta.app | sh
#
# It only writes to your home folder, and to /Applications on a Mac.
set -eu

releases=https://github.com/electr1fy0/sorta/releases
counter=https://get.trysorta.app

# How it looks

esc=$(printf '\033')
pretty=
if [ -t 1 ] && [ "${TERM:-dumb}" != dumb ]; then
  # A Mac's terminal always shows these characters. Elsewhere the language settings say.
  case $(uname -s)${LC_ALL:-${LC_CTYPE:-${LANG:-}}} in
    Darwin* | *UTF-8* | *utf8* | *utf-8*) pretty=1 ;;
  esac
fi

# Colours, by their number out of 256.
fg() { [ -n "${NO_COLOR:-}" ] || printf '%s[38;5;%sm' "$esc" "$1"; }

# The blues of the icon, from top to bottom: exact where the terminal can, or the nearest of 256.
case ${COLORTERM:-} in
  truecolor | 24bit) blues='2;83;160;252 2;69;142;246 2;56;125;240 2;42;107;233 2;28;89;227' ;;
  *) blues='5;75 5;33 5;33 5;27 5;26' ;;
esac
blue() {
  [ -n "${NO_COLOR:-}" ] || printf '%s[%s;%sm' "$esc" "$1" "$(echo "$blues" | cut -d ' ' -f "$2")"
}
bold=$([ -z "$pretty" ] || printf '%s[1m' "$esc")
dim=$([ -z "$pretty" ] || fg 245)
green=$([ -z "$pretty" ] || fg 41)
red=$([ -z "$pretty" ] || fg 203)
plain=$([ -z "$pretty" ] || printf '%s[0m' "$esc")

# One line of the icon: which blue, the space before the white bar, the bar, the space after, and text.
icon_line() {
  printf '  %s%s%s%s%s%s   %s\n' "$(blue 48 "$1")" "$(fg 231)" "$2" "$3" "$4" "$plain" "$5"
}

welcome() {
  if [ -z "$pretty" ]; then
    echo "Installing Sorta $version"
    return
  fi
  echo
  if [ -n "${NO_COLOR:-}" ]; then
    printf '  %sSorta%s %s\n  Tidy folders, without the surprises.\n\n' "$bold" "$plain" "$version"
    return
  fi
  icon_line 1 '   ' '▄▄▄▄▄' '   ' ''
  icon_line 2 '   ' '▄▄   ' '   ' "${bold}Sorta${plain} ${dim}$version${plain}"
  icon_line 3 '   ' '▄▄▄▄▄' '   ' 'Tidy folders, without the surprises.'
  icon_line 4 '   ' '   ▄▄' '   ' ''
  icon_line 5 '   ' '▄▄▄▄▄' '   ' ''
  printf '  %s▀▀▀▀▀▀▀▀▀▀▀%s\n\n' "$(blue 38 5)" "$plain"
}

# A finished step, such as "Command  ~/.local/bin/sorta".
step() {
  if [ -n "$pretty" ]; then
    printf '  %s✓%s %-12s%s%s%s\n' "$green" "$plain" "$1" "$dim" "$(short "$2")" "$plain"
  else
    echo "$1: $(short "$2")"
  fi
}

short() {
  case $1 in
    "$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
    *) printf '%s' "$1" ;;
  esac
}

# The line under the download, one character per step, prepared once because it is drawn often.
prepare_bar() {
  full='' i=1
  while [ $i -le 5 ]; do
    full="$full$(blue 38 $i)|━|━|━|━|━|━|"
    i=$((i + 1))
  done
}

# Draws how much has arrived, over the line that is there.
bar() {
  now=$1
  [ "$now" -le "$2" ] || now=$2
  awk -v full="$full" -v off="$(fg 238)" -v plain="$plain" -v dim="$dim" -v now="$now" -v total="$2" '
    BEGIN {
      parts = split(full, part, "|")
      lit = int(30 * now / total)
      for (i = 1; i <= parts; i++) {
        if (part[i] != "━") { if (drawn < lit) line = line part[i] }
        else if (drawn++ < lit) line = line part[i]
        else line = line (off == "" ? " " : (drawn == lit + 1 ? off : "") "━")
      }
      printf "\r  %s%s  %3d%%  %s%d of %d MB%s", line, plain, 100 * now / total, dim, now / 1e6, total / 1e6, plain
    }'
}

clear_line() { [ -z "$pretty" ] || printf '\r%s[K' "$esc"; }

fail() {
  clear_line
  if [ -n "$pretty" ]; then
    printf '\n  %s✗ Sorta wasn'"'"'t installed.%s\n    %s\n\n' "$red" "$plain" "$1" >&2
  else
    echo "Sorta wasn't installed: $1" >&2
  fi
  exit 1
}

# Installing

# Gives up on a connection that takes 15 seconds to open, or stays silent for 30, and tries again.
get() { curl -fsSL --connect-timeout 15 --speed-limit 1 --speed-time 30 --retry 3 "$@"; }

fetch() { get -o "$2" "$1" || fail "Couldn't download $1"; }

# The same, with a bar.
fetch_big() {
  if [ -z "$pretty" ]; then
    fetch "$1" "$2"
    return
  fi
  prepare_bar
  printf '%s[?25l' "$esc"
  : >"$2" >"$temp/headers"
  # Stays until the bar, which needs the size of the file.
  printf '  %sConnecting to GitHub...%s' "$dim" "$plain"
  get -S -D "$temp/headers" -o "$2" "$1" 2>"$temp/error" &
  loading=$!
  while kill -0 "$loading" 2>/dev/null; do
    # Redirects come first, and have a size of their own.
    total=$(tr -d '\r' 2>/dev/null <"$temp/headers" | awk '
      /^HTTP/ { ok = $2 == 200 } ok && tolower($1) == "content-length:" { size = $2 } END { print size }') || total=
    [ "${total:-0}" -eq 0 ] || bar "$(($(wc -c <"$2")))" "$total"
    sleep 0.1
  done
  wait "$loading" || fail "Couldn't download $1
    $(tail -n 1 "$temp/error")"
  loading=
  clear_line
  printf '%s[?25h' "$esc"
}

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Where to download a file from. The counter counts the install and answers with the address on GitHub.
# Without an answer, or in a test, it is GitHub right away.
source_of() {
  from=
  [ -n "${CI:-}" ] || from=$(curl -fsS -m 5 -o /dev/null -w '%{redirect_url}' "$counter/$version/$1" 2>/dev/null) || from=
  case $from in
    "$releases/download/"*) echo "$from" ;;
    *) echo "$releases/download/v$version/$1" ;;
  esac
}

# Downloads a file of the latest release and checks it.
download() {
  file=$1
  fetch_big "$(source_of "$file")" "$temp/$file"
  fetch "$releases/download/v$version/sorta_${version}_checksums.txt" "$temp/sums"
  expected=$(awk -v file="$file" '$2 == file { print $1 }' "$temp/sums")
  [ -n "$expected" ] && [ "$(sha256 "$temp/$file")" = "$expected" ] || fail "The download is damaged."
  step Downloaded "$(($(wc -c <"$temp/$file") / 1000000)) MB, and checked"
}

install_mac() {
  download "sorta-app-macos-$arch.dmg"
  mkdir "$temp/disk"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$temp/disk" "$temp/$file" || fail "Couldn't open the download."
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
  step App "$apps/Sorta.app"
  step Command "$HOME/.local/bin/sorta"
  open_it="open -a Sorta"
}

install_linux() {
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  download "sorta-app-linux-$arch.AppImage"
  # Unpacked, because running an AppImage needs FUSE, which many systems don't have.
  chmod +x "$temp/$file"
  (cd "$temp" && "./$file" --appimage-extract >/dev/null) || fail "Couldn't unpack the download."
  new=$temp/squashfs-root
  [ -x "$new/usr/bin/sorta-app" ] || fail "The download has no app in it."
  chmod -R u+rwX,go+rX "$new"
  mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
  rm -rf "$data/.sorta-app.new"
  mv "$new" "$data/.sorta-app.new"
  rm -rf "$data/sorta-app"
  mv "$data/.sorta-app.new" "$data/sorta-app"

  id=io.github.electr1fy0.sorta
  cp "$data/sorta-app/$id.svg" "$data/icons/hicolor/scalable/apps/"
  # The folder can have characters that mean something to sed.
  program=$(printf '%s' "$data/sorta-app/usr/bin/sorta-app" | sed 's/[\\&|]/\\&/g')
  sed "s|^Exec=[^ ]*|Exec=\"$program\"|" "$data/sorta-app/$id.desktop" \
    >"$data/applications/$id.desktop"
  link "$data/sorta-app/usr/share/sorta-app/bin/sorta" sorta
  link "$data/sorta-app/usr/bin/sorta-app" sorta-app
  step App "$data/sorta-app"
  step Command "$HOME/.local/bin/sorta"
  open_it="sorta-app"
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
    step PATH "$profile"
  fi
  new_terminal=1
}

hint() { printf '    %s%-24s%s%s%s%s\n' "$([ -z "$pretty" ] || fg 75)" "$1" "$plain" "$dim" "$2" "$plain"; }

main() {
  command -v curl >/dev/null || fail "It needs curl."
  case $(uname -m) in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "There is no version for $(uname -m) processors." ;;
  esac
  # A terminal that runs under Rosetta says x86_64 on Apple Silicon.
  [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" != 1 ] || arch=aarch64

  latest=$(get -I -o /dev/null -w '%{url_effective}' "$releases/latest") || fail "Couldn't reach GitHub."
  version=${latest##*/v}
  case $version in [0-9]*) ;; *) fail "Couldn't find the latest version." ;; esac

  welcome

  temp=$(mktemp -d)
  mounted=
  loading=
  trap '[ -z "$loading" ] || kill "$loading" 2>/dev/null || true; [ -z "$pretty" ] || printf "%s[?25h" "$esc"; [ -z "$mounted" ] || hdiutil detach -quiet -force "$mounted" || true; rm -rf "$temp"' EXIT
  trap 'exit 1' INT TERM

  new_terminal=
  case $(uname -s) in
    Darwin) install_mac ;;
    Linux) install_linux ;;
    *) fail "This is for macOS and Linux." ;;
  esac
  add_to_path

  if pgrep -x sorta-app >/dev/null 2>&1; then
    printf '\n  %sSorta %s is ready.%s To switch to it, click Sorta'\''s icon, then Quit, and open it again.\n\n' "$bold" "$version" "$plain"
  else
    printf '\n  %sSorta is ready.%s\n\n' "$bold" "$plain"
  fi
  [ -z "$new_terminal" ] || printf '  %sIn a new terminal:%s\n' "$dim" "$plain"
  hint "$open_it" "Open the app"
  hint "sorta sort ~/Downloads" "Sort from here. It asks before moving anything"
  echo
}

# Last, so nothing runs if the download of this script stops halfway.
main
