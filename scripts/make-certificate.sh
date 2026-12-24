#!/usr/bin/env bash
# Run once, on a Mac. Makes the certificate that every release of the Mac app is signed with, and adds
# it to the repository's secrets. A Mac keeps the folders someone allowed Sorta to open only while
# releases are signed with the same one, so a lost or new certificate makes everyone be asked again.
#
#   scripts/make-certificate.sh
#
# It is kept in ~/sorta-signing. Running this again adds that same one.
set -euo pipefail
umask 077

repo=electr1fy0/sorta
dir=${SORTA_SIGNING_DIR:-$HOME/sorta-signing}
# The Mac's own. Newer ones from Homebrew write files that `security` can't read.
openssl=/usr/bin/openssl

if [ ! -f "$dir/certificate.p12" ]; then
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  cat > "$work/config" <<END
[req]
distinguished_name = name
x509_extensions = signing
prompt = no
[name]
CN = Sorta signing
[signing]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
END
  mkdir -p "$dir"
  "$openssl" rand -hex 24 | tr -d '\n' > "$dir/password.txt"
  "$openssl" req -x509 -newkey rsa:2048 -nodes -days 9125 -config "$work/config" \
    -keyout "$work/key.pem" -out "$work/certificate.pem" 2>/dev/null
  "$openssl" pkcs12 -export -name "Sorta signing" -inkey "$work/key.pem" -in "$work/certificate.pem" \
    -out "$dir/certificate.p12" -passout "file:$dir/password.txt"
  echo "Made a certificate in $dir"
fi

# Both go to GitHub from the files, so that neither is shown or left in the shell's history.
if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  base64 -i "$dir/certificate.p12" | gh secret set MAC_CERTIFICATE -R "$repo"
  gh secret set MAC_CERTIFICATE_PASSWORD -R "$repo" < "$dir/password.txt"
  echo "Added both secrets to $repo."
else
  echo "Add two secrets at https://github.com/$repo/settings/secrets/actions/new"
  base64 -i "$dir/certificate.p12" | pbcopy
  read -rp "1. Name it MAC_CERTIFICATE, paste, and save. Then press Return here. "
  pbcopy < "$dir/password.txt"
  read -rp "2. Name it MAC_CERTIFICATE_PASSWORD, paste, and save. Then press Return here. "
  printf '' | pbcopy
fi

echo
echo "Now save both files in $dir somewhere safe, such as your password manager."
