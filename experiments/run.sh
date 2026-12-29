#!/bin/bash
set -eu
export RIKKA_MAC_PROFILE=test
RIKKA_P0=1 cargo build --locked --release -p nsh-app-rikka --bin nsh-app-rikka
WAKE_TEST=$(cargo test --locked --release -p rikka-input --lib --no-run --message-format=json | python3 -c '
import json, sys
print(next(x["executable"] for x in map(json.loads,sys.stdin) if x.get("executable") and x["target"]["name"]=="rikka_input"))')
export WAKE_TEST
"$WAKE_TEST" --quiet
python3 experiments/idle.py "$@"
