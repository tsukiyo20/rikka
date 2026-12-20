#!/bin/bash
# Build both native desktop apps on Apple Silicon with the MinGW Rust target.
set -euo pipefail
cd "$(dirname "$0")/../.."
out="${1:?Pass the absolute output directory}"
mkdir -p "$out"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
bundle="$tmp/Rikka.app"
icons="$tmp/Rikka.iconset"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources" "$icons"
# Derive the light tile from the same geometry as the dark tile.
icon=apps/desktop/Rikka.svg
case "${RIKKA_ICON:-dark}" in
  dark) ;;
  light)
    sed 's/#080808/#TEMP/g;s/#ffffff/#080808/g;s/#TEMP/#ffffff/g' "$icon" > "$tmp/light.svg"
    icon="$tmp/light.svg" ;;
  *) echo "RIKKA_ICON must be dark or light" >&2; exit 1 ;;
esac
sips -s format png "$icon" --out "$tmp/logo.png" >/dev/null
for size in 16 32 128 256 512; do
  sips -Z "$size" "$tmp/logo.png" --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -Z "$((2*size))" "$tmp/logo.png" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$bundle/Contents/Resources/Rikka.icns"
cp LICENSE "$bundle/Contents/Resources/"
cp apps/desktop/Info.plist "$bundle/Contents/"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/desktop/Cargo.toml)"
[[ "$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$bundle/Contents/Info.plist")" == "${version%%-*}" ]]
grep -Fq "Version=\"${version%%-*}\"" apps/desktop/windows.wxs
mkdir -p "$tmp/Rikka"
set --
if [[ -n "${RIKKA_UPDATE_URL:-}${RIKKA_UPDATE_REPO:-}${RIKKA_UPDATE_PUBLIC_KEY:-}" ]]; then
  python3 apps/desktop/package-updates.py "$version" "$bundle/Contents/Resources" "$tmp/Rikka"
  set -- --features release-updates
fi
cargo build "$@" --locked --release -p nsh-app-rikka
cp target/release/nsh-app-rikka "$bundle/Contents/MacOS/Rikka"
if [[ -n "${RIKKA_DEVELOPER_ID:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$RIKKA_DEVELOPER_ID" "$bundle"
  if [[ -n "${RIKKA_NOTARY_PROFILE:-}" ]]; then
    ditto -c -k --keepParent "$bundle" "$tmp/notary.zip"
    xcrun notarytool submit "$tmp/notary.zip" --keychain-profile "$RIKKA_NOTARY_PROFILE" --wait
    xcrun stapler staple "$bundle"
    xcrun stapler validate "$bundle"
  fi
else
  [[ -z "${RIKKA_NOTARY_PROFILE:-}" ]] || { echo "Missing Developer ID" >&2; exit 1; }
  codesign --force --sign - "$bundle"
fi
codesign --verify --strict "$bundle"
[[ ! -e "$out/Rikka.app" ]] || { echo "Use a fresh output folder" >&2; exit 1; }
ditto "$bundle" "$out/Rikka.app"
(cd "$tmp" && COPYFILE_DISABLE=1 tar -czf "$out/Rikka-Mac-arm64.tar.gz" Rikka.app)
sips -s format ico -Z 256 "$tmp/logo.png" --out "$tmp/Rikka.ico" >/dev/null
printf '1 ICON "%s/Rikka.ico"\n' "$tmp" > "$tmp/icon.rc"
x86_64-w64-mingw32-windres "$tmp/icon.rc" -O coff -o "$tmp/icon.o"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo rustc "$@" --locked --release --target x86_64-pc-windows-gnu -p nsh-app-rikka --bin nsh-app-rikka -- -C "link-arg=$tmp/icon.o"
cp target/x86_64-pc-windows-gnu/release/nsh-app-rikka.exe "$out/Rikka.exe"
cp "$out/Rikka.exe" LICENSE apps/desktop/README.md "$tmp/Rikka/"
cp apps/desktop/windows.wxs "$tmp/Rikka/"
if [[ "$version" != *-* ]]; then
  (cd "$tmp/Rikka" && wixl -a x64 -o "$out/Rikka-Windows-x64.msi" windows.wxs)
fi
rm "$tmp/Rikka/windows.wxs"
(cd "$tmp" && zip -qr "$out/Rikka-Windows-x64.zip" Rikka)
