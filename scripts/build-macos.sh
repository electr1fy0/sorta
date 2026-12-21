#!/bin/bash
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"
source "$repo_root/scripts/swiftpm.sh"
configuration="${CONFIGURATION:-release}"
if [[ "$configuration" != release && "$configuration" != debug ]]; then
  echo "CONFIGURATION must be release or debug" >&2
  exit 2
fi
architecture="$(uname -m)"
case "$architecture" in
  arm64) go_arch=arm64 ;;
  x86_64) go_arch=amd64 ;;
  *) echo "Unsupported build architecture: $architecture" >&2; exit 2 ;;
esac
configure_swiftpm
revision="$(git rev-parse --short HEAD)"
build_date="$(date -u +%Y-%m-%d)"
mkdir -p dist/macos
staging="$(mktemp -d "$repo_root/dist/macos/.bundle.XXXXXX")"
trap 'rm -rf "$staging"' EXIT
bundle="$staging/Sorta.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Helpers" "$bundle/Contents/Resources"
CGO_ENABLED=0 GOOS=darwin GOARCH="$go_arch" go build -trimpath -ldflags "-s -w -X main.version=$revision" -o "$bundle/Contents/Helpers/sorta-engine" ./engine
CGO_ENABLED=0 GOOS=darwin GOARCH="$go_arch" go build -trimpath \
  -ldflags "-s -w -X 'github.com/electr1fy0/sorta/cmd.Date=$build_date ($revision)'" \
  -o "$bundle/Contents/Helpers/sorta" .
swiftpm_build --package-path macos --configuration "$configuration" --product SortaApp
bin_path="$(swiftpm_build --package-path macos --configuration "$configuration" --show-bin-path)"
cp "$bin_path/SortaApp" "$bundle/Contents/MacOS/Sorta"
cp scripts/macos/Info.plist "$bundle/Contents/Info.plist"
plutil -replace SortaRevision -string "$revision" "$bundle/Contents/Info.plist"
if [[ -n "${APP_VERSION:-}" ]]; then
  if [[ ! "$APP_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then echo "APP_VERSION must be numeric major.minor.patch" >&2; exit 2; fi
  plutil -replace CFBundleShortVersionString -string "$APP_VERSION" "$bundle/Contents/Info.plist"
fi
if [[ -n "${APP_BUILD_NUMBER:-}" ]]; then
  if [[ ! "$APP_BUILD_NUMBER" =~ ^[0-9]+$ ]]; then echo "APP_BUILD_NUMBER must be numeric" >&2; exit 2; fi
  plutil -replace CFBundleVersion -string "$APP_BUILD_NUMBER" "$bundle/Contents/Info.plist"
fi
signing_identity="${SIGNING_IDENTITY:--}"
if [[ "$signing_identity" == - ]]; then
  for helper in sorta-engine sorta; do
    codesign --force --sign - "$bundle/Contents/Helpers/$helper"
  done
  codesign --force --sign - "$bundle"
else
  for helper in sorta-engine sorta; do
    codesign --force --options runtime --timestamp --sign "$signing_identity" "$bundle/Contents/Helpers/$helper"
  done
  codesign --force --options runtime --timestamp --sign "$signing_identity" "$bundle"
fi
codesign --verify --deep --strict --verbose=2 "$bundle"
rm -rf "$repo_root/dist/macos/Sorta.app"
mv "$bundle" "$repo_root/dist/macos/Sorta.app"
echo "Built $repo_root/dist/macos/Sorta.app ($revision, $architecture)"
