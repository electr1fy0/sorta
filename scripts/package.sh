#!/usr/bin/env bash
# Builds what people download, for the system this runs on: the app with the sorta command inside,
# and the command on its own. Everything ends up in dist/.
#
#   scripts/package.sh [target-triple]
#
# It needs Rune's command line tool at the revision Cargo.toml pins:
#   cargo install --locked --git https://github.com/anomalyco/rune --rev <rev> rune-cli
set -euo pipefail
cd "$(dirname "$0")/.."

# Only the signing gets these, not the build and what it runs.
certificate=${MAC_CERTIFICATE:-} certificate_password=${MAC_CERTIFICATE_PASSWORD:-}
unset MAC_CERTIFICATE MAC_CERTIFICATE_PASSWORD

target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
built=target/$target/release
stage=target/package/$target
rm -rf "$stage"
mkdir -p "$stage/bin" dist

case $target in
  aarch64-*) arch=arm64 ;;
  *) arch=x86_64 ;;
esac
case $target in
  *-apple-darwin) os=Darwin exe='' icon=assets/icon.icns formats=app category=public.app-category.productivity ;;
  *-windows-*) os=Windows exe=.exe icon=assets/icon.ico formats=win-setup,win-zip category=Utility ;;
  *) os=Linux exe='' icon=assets/icon.svg formats=deb category=Utility ;;
esac
if [ $os = Linux ] && command -v appimagetool >/dev/null; then formats=$formats,appimage; fi

cargo build --release --locked --target "$target" -p sorta-cli -p sorta-app
cp "$built/sorta$exe" "$stage/bin/"

# The names the Go version used, so its `sorta update` finds them.
if [ $os = Windows ]; then
  (cd "$stage/bin" && 7z a -bso0 "../../../../dist/sorta_${os}_$arch.zip" "sorta$exe")
else
  tar -C "$stage/bin" -czf "dist/sorta_${os}_$arch.tar.gz" sorta
fi

rune bundle -p sorta-app --bin sorta-app --target "$target" --bin-path "$built/sorta-app$exe" \
  --name Sorta --id io.github.electr1fy0.sorta --version "$version" --icon "$icon" \
  --category "$category" --copyright "Ayush Pandey" \
  --resource "$stage/bin:bin" --format "$formats" --out-dir "$stage/out"

# Finder's right-click menu for folders. Rune can't write this part of Info.plist, so the app is signed
# again after it, and put on a disk image here. An empty NSRequiredContext shows the entry by default.
if [ $os = Darwin ]; then
  app=$stage/out/Sorta.app
  plutil -insert NSServices -json '[{
    "NSMenuItem": { "default": "Sort with Sorta" },
    "NSMessage": "sortFolder",
    "NSPortName": "Sorta",
    "NSSendFileTypes": ["public.folder"],
    "NSRequiredContext": {}
  }]' "$app/Contents/Info.plist"
  MAC_CERTIFICATE=$certificate MAC_CERTIFICATE_PASSWORD=$certificate_password scripts/sign-mac.sh "$app"
  hdiutil create -quiet -volname Sorta -srcfolder "$app" -ov -format UDZO \
    "$stage/out/sorta-app-macos-${target%%-*}.dmg"
fi

# The package manager puts the command on everyone's PATH.
for deb in "$stage"/out/*.deb; do
  [ -e "$deb" ] || continue
  dpkg-deb -R "$deb" "$stage/deb"
  mv "$stage/deb/usr/share/sorta-app/bin/sorta" "$stage/deb/usr/bin/sorta"
  rm -r "$stage/deb/usr/share/sorta-app"
  chmod 755 "$stage/deb/usr/bin/sorta"
  # Most of these are opened while the app runs, so nothing else lists them.
  sed -i '/^Depends:/d; /^Architecture:/a Depends: libc6, libgcc-s1, libfontconfig1, libx11-6, libxcb1, libxkbcommon0, libxkbcommon-x11-0' \
    "$stage/deb/DEBIAN/control"
  (cd "$stage/deb" && find usr -type f -exec md5sum {} + > DEBIAN/md5sums)
  dpkg-deb --root-owner-group -b "$stage/deb" "$deb" >/dev/null
done

find "$stage/out" -maxdepth 1 -type f \( -name '*.dmg' -o -name '*.deb' -o -name '*.AppImage' -o -name '*.exe' -o -name '*.zip' \) \
  -exec cp {} dist/ \;
ls -l dist
