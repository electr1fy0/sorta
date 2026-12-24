#!/usr/bin/env bash
# Signs a Mac app. With MAC_CERTIFICATE (the .p12 from make-certificate.sh, in base64) and
# MAC_CERTIFICATE_PASSWORD, every version counts as the same app, so a Mac keeps the folders it was
# allowed to open. Without them it is signed ad hoc, and each version counts as a new app.
#
#   scripts/sign-mac.sh Sorta.app
set -euo pipefail
app=$1

if [ -z "${MAC_CERTIFICATE:-}" ]; then
  [ -z "${CI:-}" ] || echo "::warning::No MAC_CERTIFICATE secret, so a Mac will ask for folder access again after updating to this build."
  codesign --force --deep --sign - "$app"
  exit
fi

# A keychain of its own, gone again afterwards. codesign only finds what is in the search list.
work=$(mktemp -d)
keychain=$work/signing.keychain-db
searched=()
while IFS= read -r line; do
  line=${line#*\"}
  searched+=("${line%\"*}")
done < <(security list-keychains -d user)
trap 'security list-keychains -d user -s "${searched[@]}"; security delete-keychain "$keychain" 2>/dev/null || true; rm -rf "$work"' EXIT

password=$(openssl rand -hex 24)
printf '%s' "$MAC_CERTIFICATE" | base64 --decode > "$work/certificate.p12"
security create-keychain -p "$password" "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$work/certificate.p12" -k "$keychain" -P "${MAC_CERTIFICATE_PASSWORD:?}" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
security list-keychains -d user -s "$keychain" "${searched[@]}"
# Not `-v`: nothing trusts a certificate we made ourselves, and signing doesn't need that.
identity=$(security find-identity -p codesigning "$keychain" | awk '/\) [0-9A-F]+ / { print $2; exit }')
codesign --force --deep --keychain "$keychain" --sign "${identity:?no signing identity in MAC_CERTIFICATE}" "$app"
