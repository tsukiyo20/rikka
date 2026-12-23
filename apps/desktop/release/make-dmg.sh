#!/bin/bash
# Build a branded macOS DMG with a Retina background image, custom volume icon,
# and clean Finder window layout (gracefully degrades in headless CI).
set -euo pipefail
bundle="${1:?Pass path to Rikka.app}"
out_dmg="${2:?Pass output DMG path}"
repo_root="$(cd "$(dirname "$0")/../../.." && pwd)"
bg_svg="$repo_root/apps/desktop/release/assets/dmg-background.svg"
case "$(plutil -extract CFBundleIdentifier raw "$bundle/Contents/Info.plist")" in
  com.rikka.app) volname=Rikka ;;
  com.rikka.dev) volname="Rikka (dev)" ;;
  com.rikka.test) volname="Rikka (test)" ;;
  *) echo "Unexpected bundle identifier" >&2; exit 1 ;;
esac

tmp="$(mktemp -d)"
mount_dir=""
cleanup() {
  if [[ -n "$mount_dir" && -d "$mount_dir" ]]; then
    hdiutil detach -quiet -force "$mount_dir" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT

stage="$tmp/dmg"
mkdir -p "$stage/.background"
ditto "$bundle" "$stage/$volname.app"
ln -s /Applications "$stage/Applications"

if [[ -f "$bg_svg" ]]; then
  sips -s format png "$bg_svg" --out "$stage/.background/background.png" >/dev/null 2>&1 || true
fi
if [[ -f "$bundle/Contents/Resources/Rikka.icns" ]]; then
  cp "$bundle/Contents/Resources/Rikka.icns" "$stage/.VolumeIcon.icns"
fi

rw_dmg="$tmp/rw.dmg"
rm -f "$out_dmg"
hdiutil create -quiet -volname "$volname" -srcfolder "$stage" -fs HFS+ -format UDRW "$rw_dmg"

mount_dir="$tmp/mnt"
mkdir -p "$mount_dir"
if hdiutil attach -quiet -readwrite -noverify -noautoopen -mountpoint "$mount_dir" "$rw_dmg" 2>/dev/null; then
  if command -v SetFile >/dev/null 2>&1 && [[ -f "$mount_dir/.VolumeIcon.icns" ]]; then
    SetFile -a C "$mount_dir" 2>/dev/null || true
  fi
  # Configure Finder view when a GUI session is available; skip cleanly on headless runners.
  if [[ -f "$mount_dir/.background/background.png" ]]; then
    osascript <<APPLESCRIPT 2>/dev/null || true
tell application "Finder"
  tell disk "$volname"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set bounds of container window to {180, 120, 840, 520}
    set opts to the icon view options of container window
    set arrangement of opts to not arranged
    set icon size of opts to 112
    set background picture of opts to file ".background:background.png"
    set position of item "$volname.app" of container window to {180, 205}
    set position of item "Applications" of container window to {480, 205}
    update without registering applications
    delay 1
    close
  end tell
end tell
APPLESCRIPT
  fi
  sync
  hdiutil detach -quiet "$mount_dir" || hdiutil detach -quiet -force "$mount_dir"
  mount_dir=""
fi

hdiutil convert -quiet "$rw_dmg" -format UDZO -imagekey zlib-level=9 -o "$out_dmg"
hdiutil verify -quiet "$out_dmg"
