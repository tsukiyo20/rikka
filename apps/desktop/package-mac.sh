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
cargo build --locked --release -p nsh-app-orvyn
cp target/release/nsh-app-orvyn "$bundle/Contents/MacOS/Orvyn"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"
ditto "$bundle" "$out/Orvyn.app"
sips -s format ico -Z 256 "$tmp/logo.png" --out "$tmp/Orvyn.ico" >/dev/null
printf '1 ICON "%s/Orvyn.ico"\n' "$tmp" > "$tmp/icon.rc"
x86_64-w64-mingw32-windres "$tmp/icon.rc" -O coff -o "$tmp/icon.o"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo rustc --locked --release --target x86_64-pc-windows-gnu -p nsh-app-orvyn --bin nsh-app-orvyn -- -C "link-arg=$tmp/icon.o"
cp target/x86_64-pc-windows-gnu/release/nsh-app-orvyn.exe "$out/Orvyn.exe"
zip -jq "$out/Orvyn-Windows-x64.zip" "$out/Orvyn.exe" apps/desktop/README.md
