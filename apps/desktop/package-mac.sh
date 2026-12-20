#!/bin/bash
# Build both native desktop apps on Apple Silicon with the MinGW Rust target.
set -euo pipefail
cd "$(dirname "$0")/../.."
out="${1:?Pass the absolute output directory}"
mkdir -p "$out"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
bundle="$tmp/Orvyn.app"
icons="$tmp/Orvyn.iconset"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources" "$icons"
sips -s format png apps/desktop/Orvyn.svg --out "$tmp/logo.png" >/dev/null
for size in 16 32 128 256 512; do
  sips -Z "$size" "$tmp/logo.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -Z "$((2*size))" "$tmp/logo.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$bundle/Contents/Resources/Orvyn.icns"
cp apps/desktop/Info.plist "$bundle/Contents/"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/desktop/Cargo.toml)"
[[ "$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$bundle/Contents/Info.plist")" == "$version" ]]
grep -Fq "Version=\"$version\"" apps/desktop/windows.wxs
mkdir -p "$tmp/Orvyn"
set --
if [[ -n "${ORVYN_UPDATE_URL:-}${ORVYN_UPDATE_PUBLIC_KEY:-}" ]]; then
  python3 apps/desktop/package-updates.py "$version" "$bundle/Contents/Resources" "$tmp/Orvyn"
  set -- --features release-updates
fi
cargo build "$@" --locked --release -p nsh-app-orvyn
cp target/release/nsh-app-orvyn "$bundle/Contents/MacOS/Orvyn"
if [[ -n "${ORVYN_DEVELOPER_ID:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$ORVYN_DEVELOPER_ID" "$bundle"
  if [[ -n "${ORVYN_NOTARY_PROFILE:-}" ]]; then
    ditto -c -k --keepParent "$bundle" "$tmp/notary.zip"
    xcrun notarytool submit "$tmp/notary.zip" --keychain-profile "$ORVYN_NOTARY_PROFILE" --wait
    xcrun stapler staple "$bundle"
    xcrun stapler validate "$bundle"
  fi
else
  [[ -z "${ORVYN_NOTARY_PROFILE:-}" ]] || { echo "Missing Developer ID" >&2; exit 1; }
  codesign --force --sign - "$bundle"
fi
codesign --verify --strict "$bundle"
[[ ! -e "$out/Orvyn.app" ]] || { echo "Use a fresh output folder" >&2; exit 1; }
ditto "$bundle" "$out/Orvyn.app"
(cd "$tmp" && COPYFILE_DISABLE=1 tar -czf "$out/Orvyn-Mac-arm64.tar.gz" Orvyn.app)
sips -s format ico -Z 256 "$tmp/logo.png" --out "$tmp/Orvyn.ico" >/dev/null
printf '1 ICON "%s/Orvyn.ico"\n' "$tmp" > "$tmp/icon.rc"
x86_64-w64-mingw32-windres "$tmp/icon.rc" -O coff -o "$tmp/icon.o"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo rustc "$@" --locked --release --target x86_64-pc-windows-gnu -p nsh-app-orvyn --bin nsh-app-orvyn -- -C "link-arg=$tmp/icon.o"
cp target/x86_64-pc-windows-gnu/release/nsh-app-orvyn.exe "$out/Orvyn.exe"
cp "$out/Orvyn.exe" apps/desktop/README.md "$tmp/Orvyn/"
cp apps/desktop/windows.wxs "$tmp/Orvyn/"
(cd "$tmp/Orvyn" && wixl -a x64 -o "$out/Orvyn-Windows-x64.msi" windows.wxs)
rm "$tmp/Orvyn/windows.wxs"
(cd "$tmp" && zip -qr "$out/Orvyn-Windows-x64.zip" Orvyn)
