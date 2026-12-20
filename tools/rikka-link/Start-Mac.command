#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
umask 077
case "${1:-}" in
  "") set -- ;;
  --8k) set -- --8k ;;
  --sweep|--quick-sweep) set -- "$1" ;;
  *) echo "Expected --sweep, --quick-sweep, --8k or no arguments"; exit 1 ;;
esac
ip="${RIKKA_IP:-}"
if [[ -z "$ip" ]]; then
  nic=$(/sbin/route -n get default 2>/dev/null | awk '/interface:/{print $2}') || nic=""
  case "$nic" in en*) ip=$(/usr/sbin/ipconfig getifaddr "$nic" || true);; esac
  if [[ -z "$ip" ]]; then
    # A VPN may own the default route. Only auto-select an unambiguous LAN interface.
    candidates=$(/sbin/ifconfig | awk '/^en[0-9]+:/{lan=1;next} /^[^[:space:]]/{lan=0} lan && $1=="inet" && $2 ~ /^(10[.]|192[.]168[.]|172[.](1[6-9]|2[0-9]|3[01])[.])/{print $2}')
    if [[ -n "$candidates" && "$candidates" != *$'\n'* ]]; then ip="$candidates"; fi
  fi
  if [[ -z "$ip" ]]; then
    echo "请填写 Mac 当前局域网 IPv4 地址。"
    /sbin/ifconfig | awk '/^en[0-9]+:/{lan=1;next} /^[^[:space:]]/{lan=0} lan && $1=="inet"{print $2}'
    read -r ip
  fi
fi
[[ "$ip" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ && "$ip" != "0.0.0.0" ]] || exit 1
session=$(mktemp -d "$PWD/Session-XXXXXXXX")
log="$session/Mac-results.txt"
if [[ "${1:-}" == *sweep ]]; then
  ./rikka-link "$@" host "$ip:0" "$session" > >(tee "$log") 2>&1 &
else
  ./rikka-link "$@" host "$ip:0" "$session" >"$log" 2>&1 &
fi
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for ((i=0;i<100;i++)); do
  [[ -s "$session/address.txt" ]] && break
  kill -0 "$pid" 2>/dev/null || break
  sleep .1
done
if [[ ! -s "$session/address.txt" ]]; then cat "$log"; exit 1; fi
zipfile="$session/Rikka-Windows-x64.zip"
launcher=Start-Windows.cmd
if [[ "${1:-}" == *sweep ]]; then
  zipfile="$session/Rikka-Sweep-Windows-x64.zip"
  launcher="$session/Start-Windows.cmd"
  sed "s/--sweep join/$1 join/" Sweep-Windows.cmd > "$launcher"
  echo "全程合成事件，不采集键鼠。完整扫描约 12 分钟，发送时可能占用一个 CPU 核心。"
elif [[ "${1:-}" == --8k ]]; then
  zipfile="$session/Rikka-8k-Windows-x64.zip"
  launcher="$session/Start-Windows.cmd"
  sed 's/rikka-link.exe join/rikka-link.exe --8k join/' Start-Windows.cmd > "$launcher"
  echo "8 kHz synthetic test. Each sender can use a CPU core for about 10 seconds."
fi
/usr/bin/zip -qj "$zipfile" rikka-link.exe "$launcher" "$session/address.txt" "$session/server.der"
echo "Mac 地址 ${ip}。请在 10 分钟内把以下压缩包传给同一局域网的 Windows 电脑。"
echo "$zipfile"
echo "解压后双击 Start-Windows.cmd。请保持此窗口打开。"
if [[ "$ip" != 127.0.0.1 ]]; then /usr/bin/open -R "$zipfile" || true; fi
status=0
wait "$pid" || status=$?
trap - EXIT
if [[ "${1:-}" != *sweep ]]; then cat "$log"; fi
if [[ -f "$session/sweep-host.summary.csv" ]]; then
  echo "本次报告 $session/sweep-host.summary.csv"
  if [[ "$ip" != 127.0.0.1 ]]; then /usr/bin/open -R "$session/sweep-host.summary.csv" || true; fi
fi
echo "结果保存在 $log"
exit "$status"
