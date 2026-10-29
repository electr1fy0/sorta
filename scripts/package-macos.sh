#!/bin/bash
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"
if [[ "${SIGNING_IDENTITY:--}" == - || -z "${NOTARY_PROFILE:-}" ]]; then
  echo "Set SIGNING_IDENTITY to a Developer ID Application identity and NOTARY_PROFILE to a notarytool keychain profile." >&2
  exit 2
fi
./scripts/build-macos.sh
notary_options=(--keychain-profile "$NOTARY_PROFILE")
if [[ -n "${NOTARY_KEYCHAIN:-}" ]]; then notary_options+=(--keychain "$NOTARY_KEYCHAIN"); fi
bundle="$repo_root/dist/macos/Sorta.app"
zip_path="$repo_root/dist/macos/Sorta-notarization.zip"
ditto -c -k --keepParent "$bundle" "$zip_path"
xcrun notarytool submit "$zip_path" "${notary_options[@]}" --wait
xcrun stapler staple "$bundle"
xcrun stapler validate "$bundle"
spctl --assess --type execute --verbose=2 "$bundle"
image_root="$(mktemp -d "$repo_root/dist/macos/.image.XXXXXX")"
trap 'rm -rf "$image_root"' EXIT
ditto "$bundle" "$image_root/Sorta.app"
ln -s /Applications "$image_root/Applications"
dmg_path="$repo_root/dist/macos/Sorta.dmg"
hdiutil create -volname Sorta -srcfolder "$image_root" -ov -format UDZO "$dmg_path"
codesign --force --timestamp --sign "$SIGNING_IDENTITY" "$dmg_path"
xcrun notarytool submit "$dmg_path" "${notary_options[@]}" --wait
xcrun stapler staple "$dmg_path"
xcrun stapler validate "$dmg_path"
echo "Packaged $dmg_path"
