#!/bin/bash
set -euo pipefail
# Only a distribution with a configured feed shares the installed app's identity.
profile="${RIKKA_MAC_PROFILE:-dev}"
if [[ -n "${RIKKA_UPDATE_URL:-}${RIKKA_UPDATE_REPO:-}${RIKKA_UPDATE_PUBLIC_KEY:-}" ]]; then
  [[ -z "${RIKKA_MAC_PROFILE:-}" || "$profile" == app ]] || { echo "A distribution requires the app profile" >&2; exit 1; }
  profile=app
elif [[ "$profile" != dev && "$profile" != test ]]; then
  echo "Use dev or test for a local build" >&2
  exit 1
fi
plist="${1:?Pass the bundle Info.plist}"
plutil -replace CFBundleIdentifier -string "com.rikka.$profile" "$plist"
if [[ "$profile" != app ]]; then
  plutil -replace CFBundleDisplayName -string "Rikka ($profile)" "$plist"
  plutil -replace CFBundleName -string "Rikka ($profile)" "$plist"
fi
