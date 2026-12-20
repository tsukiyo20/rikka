#!/bin/bash
set -eu
cd "$(dirname "$0")/../.."
dest="${1:?Supply an absolute output directory}"
mkdir -p "$dest"
cargo build -p rikka-link --locked --release
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc cargo build -p rikka-link --locked --release --target x86_64-pc-windows-gnu
cp target/release/rikka-link target/x86_64-pc-windows-gnu/release/rikka-link.exe tools/rikka-link/{Start-Mac.command,Start-8k-Mac.command,Start-Sweep-Mac.command,README.md,windows-timer-diagnostics.md} "$dest"
awk '{sub(/\r$/,"");printf "%s\r\n",$0}' tools/rikka-link/Start-Windows.cmd > "$dest/Start-Windows.cmd"
awk '{sub(/\r$/,"");printf "%s\r\n",$0}' tools/rikka-link/Compare-8k-Windows.cmd > "$dest/Compare-8k-Windows.cmd"
awk '{sub(/\r$/,"");printf "%s\r\n",$0}' tools/rikka-link/Sweep-Windows.cmd > "$dest/Sweep-Windows.cmd"
