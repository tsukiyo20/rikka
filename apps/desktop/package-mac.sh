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
# Ship localized InfoPlist.strings so macOS system permission prompts match the user's OS language.
write_lproj() {
  local locale="$1" desktop_desc="$2" downloads_desc="$3" lan_desc="$4"
  mkdir -p "$bundle/Contents/Resources/${locale}.lproj"
  cat > "$bundle/Contents/Resources/${locale}.lproj/InfoPlist.strings" <<EOF
"NSDesktopFolderUsageDescription" = "${desktop_desc}";
"NSDownloadsFolderUsageDescription" = "${downloads_desc}";
"NSLocalNetworkUsageDescription" = "${lan_desc}";
EOF
}
write_lproj "en" \
  "Rikka saves files received from paired computers to your Desktop when selected." \
  "Rikka saves received files to your Downloads folder so you can view or drag them into apps." \
  "Rikka uses the local network to discover nearby computers and connect to your paired devices."
write_lproj "zh-Hans" \
  "Rikka 会将配对设备发来的文件保存到你选择的桌面。" \
  "Rikka 会将接收的文件保存到下载目录，方便你查看或拖入应用。" \
  "Rikka 使用本地网络查找附近的电脑并连接你已配对的设备。"
write_lproj "zh-Hant" \
  "Rikka 會將配對裝置傳來的檔案儲存到你選擇的桌面。" \
  "Rikka 會將接收的檔案儲存到下載目錄，方便你檢視或拖入應用程式。" \
  "Rikka 使用區域網路尋找附近的電腦並連線至你已配對的裝置。"
write_lproj "ja" \
  "Rikka はペアリング済みデバイスから受信したファイルをデスクトップに保存します。" \
  "Rikka は受信したファイルをダウンロードフォルダに保存します。" \
  "Rikka はローカルネットワークを使用して近くのコンピュータを検索し、ペアリング済みデバイスに接続します。"
write_lproj "ko" \
  "Rikka는 페어링된 기기에서 받은 파일을 선택한 데스크탑에 저장합니다." \
  "Rikka는 받은 파일을 다운로드 폴더에 저장합니다." \
  "Rikka는 로컬 네트워크를 사용하여 근처 컴퓨터를 찾고 페어링된 기기에 연결합니다."
plist="$bundle/Contents/Info.plist"
bash apps/desktop/release/mac-profile.sh "$plist"
app_name="$(plutil -extract CFBundleName raw "$plist").app"
version="$(cargo metadata --no-deps --format-version 1 --locked | python3 -c '
import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "nsh-app-rikka"))
')"
[[ "$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$bundle/Contents/Info.plist")" == "${version%%-*}" ]]
build="$(/usr/libexec/PlistBuddy -c "Print CFBundleVersion" "$bundle/Contents/Info.plist")"
python3 - "$version" "$build" <<'CHECK'
import json, sys
info = json.load(open("apps/desktop/nsh.json"))
if (info["version"], str(info["build"])) != tuple(sys.argv[1:]) or not 0 < info["build"] <= 65535:
    raise SystemExit("Check version and build in nsh.json and Info.plist")
CHECK
# MSI compares three integers. Use the increasing build for beta-to-final upgrades.
msi_version="${version%%-*}"
msi_version="${msi_version%.*}.$build"
mkdir -p "$tmp/Rikka"
set --
if [[ -n "${RIKKA_UPDATE_URL:-}${RIKKA_UPDATE_REPO:-}${RIKKA_UPDATE_PUBLIC_KEY:-}" ]]; then
  python3 apps/desktop/package-updates.py "$version" "$bundle/Contents/Resources" "$tmp/Rikka"
  set -- --features release-updates
fi
cargo build "$@" --locked --release -p nsh-app-rikka --bin nsh-app-rikka
cargo build "$@" --locked --release -p nsh-app-rikka --bin nsh-app-rikka --target x86_64-apple-darwin
lipo -create target/release/nsh-app-rikka target/x86_64-apple-darwin/release/nsh-app-rikka \
  -output "$bundle/Contents/MacOS/Rikka"
for cpu in arm64 x86_64; do lipo "$bundle/Contents/MacOS/Rikka" -verify_arch "$cpu"; done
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
  if [[ -d "$HOME/.config/rikka/mac-signing" ]]; then
    apps/desktop/release/local-sign.sh "$bundle"
  else
    codesign --force --sign - "$bundle"
  fi
fi
codesign --verify --strict "$bundle"
[[ ! -e "$out/Rikka.app" ]] || { echo "Use a fresh output folder" >&2; exit 1; }
bash apps/desktop/release/make-dmg.sh "$bundle" "$out/Rikka-Mac-universal.dmg"
# Keep each signed update small while the initial installer supports both Macs.
for arch in arm64 x86_64; do
  mkdir "$tmp/$arch"
  ditto --arch "$arch" "$bundle" "$tmp/$arch/$app_name"
  codesign --verify --strict "$tmp/$arch/$app_name"
  (cd "$tmp/$arch" && COPYFILE_DISABLE=1 tar -czf "$out/Rikka-Mac-$arch.tar.gz" "$app_name")
done
sips -s format ico -Z 256 "$tmp/logo.png" --out "$tmp/Rikka.ico" >/dev/null
printf '1 ICON "%s/Rikka.ico"\n' "$tmp" > "$tmp/icon.rc"
x86_64-w64-mingw32-windres "$tmp/icon.rc" -O coff -o "$tmp/icon.o"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo rustc "$@" --locked --release --target x86_64-pc-windows-gnu -p nsh-app-rikka --bin nsh-app-rikka -- -C "link-arg=$tmp/icon.o"
cp target/x86_64-pc-windows-gnu/release/nsh-app-rikka.exe "$out/Rikka.exe"
cp "$out/Rikka.exe" LICENSE apps/desktop/README.md "$tmp/Rikka/"
mkdir "$tmp/msi"
cp apps/desktop/windows.wxs "$tmp/msi/"
cp "$out/Rikka.exe" "$tmp/Rikka.ico" LICENSE "$tmp/msi/"
worker=()
if [[ $# -gt 0 ]]; then
  cargo build "$@" --locked --release --target x86_64-pc-windows-gnu -p nsh-app-rikka --bin msi-worker
  cp target/x86_64-pc-windows-gnu/release/msi-worker.exe "$tmp/msi/RikkaUpdate.exe"
  worker=(-D UpdateWorker=1)
fi
(cd "$tmp/msi" && wixl ${worker[@]+"${worker[@]}"} -D AppIcon=1 -D "ProductVersion=$msi_version" -a x64 -o "$out/Rikka-Windows-x64.msi" windows.wxs)
ui_args=()
if [[ $# -gt 0 && "$version" != *-* ]]; then ui_args+=(--stable); fi
python3 apps/desktop/release/msi_ui.py "$out/Rikka-Windows-x64.msi" ${ui_args[@]+"${ui_args[@]}"}
(cd "$tmp" && zip -qr "$out/Rikka-Windows-x64.zip" Rikka)
