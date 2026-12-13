#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
case "${1:-}" in
  "") set -- ;;
  --8k) set -- --8k ;;
  *) echo "Expected --8k or no arguments"; exit 1 ;;
esac
ip="${ORVYN_IP:-}"
if [[ -z "$ip" ]]; then
  nic=$(/sbin/route -n get default 2>/dev/null | awk '/interface:/{print $2}') || nic=""
  case "$nic" in en*) ip=$(/usr/sbin/ipconfig getifaddr "$nic" || true);; esac
  if [[ -z "$ip" ]]; then
    echo "请填写 Mac 当前局域网 IPv4 地址。"
    /sbin/ifconfig | awk '/^en[0-9]+:/{lan=1;next} /^[^[:space:]]/{lan=0} lan && $1=="inet"{print $2}'
    read -r ip
  fi
fi
[[ "$ip" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ && "$ip" != "0.0.0.0" ]] || exit 1
session=$(mktemp -d "$PWD/Session-XXXXXXXX")
log="$session/Mac-results.txt"
./orvyn-link "$@" host "$ip:0" "$session" >"$log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for ((i=0;i<100;i++)); do
  [[ -s "$session/address.txt" ]] && break
  kill -0 "$pid" 2>/dev/null || break
  sleep .1
done
if [[ ! -s "$session/address.txt" ]]; then cat "$log"; exit 1; fi
zipfile="$session/Orvyn-Windows-x64.zip"
launcher=Start-Windows.cmd
if [[ "${1:-}" == --8k ]]; then
  zipfile="$session/Orvyn-8k-Windows-x64.zip"
  launcher="$session/Start-Windows.cmd"
  sed 's/orvyn-link.exe join/orvyn-link.exe --8k join/' Start-Windows.cmd > "$launcher"
  echo "8 kHz synthetic test. Each sender can use a CPU core for about 10 seconds."
fi
/usr/bin/zip -qj "$zipfile" orvyn-link.exe "$launcher" "$session/address.txt" "$session/server.der"
echo "Mac 地址 ${ip}。请在 10 分钟内把以下压缩包传给同一局域网的 Windows 电脑。"
echo "$zipfile"
echo "解压后双击 Start-Windows.cmd。请保持此窗口打开。"
if [[ "$ip" != 127.0.0.1 ]]; then /usr/bin/open -R "$zipfile" || true; fi
status=0
wait "$pid" || status=$?
trap - EXIT
cat "$log"
echo "结果保存在 $log"
exit "$status"
