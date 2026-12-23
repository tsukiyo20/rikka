#!/bin/bash
# Keep the local code-signing identity separate from the NSH feed key.
set -euo pipefail
umask 077
dir="$HOME/.config/rikka/mac-signing"
if [[ "${1:-}" == --init ]]; then
  mkdir -p "$(dirname "$dir")"
  mkdir "$dir" || { echo "Refusing to replace an existing signing identity" >&2; exit 1; }
  openssl req -x509 -newkey rsa:3072 -nodes -days 3650 -sha256 \
    -subj '/CN=Rikka Local Code Signing' \
    -addext basicConstraints=critical,CA:FALSE \
    -addext keyUsage=critical,digitalSignature \
    -addext extendedKeyUsage=critical,codeSigning \
    -keyout "$dir/private.pem" -out "$dir/certificate.pem"
  openssl x509 -in "$dir/certificate.pem" -noout -fingerprint -sha256 -enddate
  exit 0
fi

bundle="${1:?Pass a Rikka.app path or --init}"
bundle_id="$(plutil -extract CFBundleIdentifier raw "$bundle/Contents/Info.plist")"
case "$bundle_id" in
  com.rikka.app|com.rikka.dev|com.rikka.test) ;;
  *) echo "Unexpected bundle identifier" >&2; exit 1 ;;
esac
cert="$dir/certificate.pem"
openssl x509 -in "$cert" -noout -checkend 0
id=$(openssl x509 -in "$cert" -noout -fingerprint -sha1 | cut -d= -f2 | tr -d :)
[[ "$id" =~ ^[[:xdigit:]]{40}$ ]]
# codesign needs a keychain identity. Limit the import to this build and
# codesign, leaving the login keychain and certificate trust settings alone.
tmp=$(mktemp -d)
kc="$tmp/signing.keychain-db"
cleanup() {
  if [[ -e "$kc" ]]; then security delete-keychain "$kc"; fi
  rm -rf "$tmp"
}
trap cleanup EXIT
password=$(openssl rand -hex 32)
openssl pkcs12 -export -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 \
  -inkey "$dir/private.pem" -in "$cert" -out "$tmp/identity.p12" -passout fd:3 3<<<"$password"
security create-keychain -p "$password" "$kc"
security unlock-keychain -p "$password" "$kc"
security import "$tmp/identity.p12" -k "$kc" -P "$password" -T /usr/bin/codesign
if [[ "${GITHUB_ACTIONS:-}" == true && "${RUNNER_ENVIRONMENT:-}" == github-hosted ]]; then
  # Hosted signing runs without a GUI session. Limit the search list and
  # non-interactive access to this job's temporary keychain.
  security list-keychains -d user -s "$kc"
  security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$kc" >/dev/null
  security find-identity -p codesigning "$kc" | grep -qi "$id"
fi
codesign --force --keychain "$kc" --sign "$id" --timestamp=none "$bundle"
codesign --verify --strict --all-architectures \
  -R="identifier \"$bundle_id\" and certificate leaf = H\"$id\"" "$bundle"
