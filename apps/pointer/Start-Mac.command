#!/bin/zsh
cd "${0:A:h}" || exit 1
echo 'Mac Wi-Fi or Ethernet addresses'
for nic in en0 en1 en2 en3; do
  ipconfig getifaddr "$nic" 2>/dev/null
done
read 'rate?Motion limit in Hz [500] > '
read 'side?Windows display on left or right [right] > '
args=(--hz "${rate:-500}")
case "${side:l}" in
  left|l) args+=(--left) ;;
  right|r|'') ;;
  *) echo 'Unknown display side'; exit 1 ;;
esac
./orvyn-pointer "${args[@]}"
read '?Press Enter to close '
