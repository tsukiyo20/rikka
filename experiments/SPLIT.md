# macOS split-process experiment

This worktree has an opt-in Cargo feature, `mac-split`. Normal builds and Windows
keep the existing application lifecycle. Do not ship this experiment yet.

The main executable owns the session lock, permissions, power observers,
native menu, display inventory, DDC worker and native drag tickets. The NSH
child runs the same executable with an inherited socket pair. There is no
listening IPC port. Closing the window exits the child. Reopening creates
a new socket and hydrates the UI from the current snapshot. Only explicit
quit or update shutdown requests stop the actor.

Commands and UI snapshots use bounded length-prefixed JSON. The writer
serializes a cloned snapshot outside the session actor and watch borrow.
When the child stalls the writer can block independently. There is no
snapshot IPC worker when the UI is gone. Permission controls have their
own priority queue. Local display probes and live drag tickets stay in Core.
Mouse/keyboard frames, capture hooks, focus ownership, injection and QUIC
are unchanged. Do not route them through the UI.

## Repeat on a Mac

Use a logged-in interactive desktop. The smoke test briefly opens windows.
The compile-time test flags and disposable HOME are required. Do not install
the resulting executable or use it to test an actual update.

```sh
RIKKA_MAC_PROFILE=test RIKKA_P0=1 cargo build --locked --release \
  -p nsh-app-rikka --bin nsh-app-rikka --features mac-split
python3 experiments/split.py
cargo test --locked --release --lib -p nsh-app-rikka -p rikka-session -p rikka-input \
  --features nsh-app-rikka/mac-split,nsh-app-rikka/release-updates
```

The test checks native close, duplicate reopen, preference round trips,
suspended child, forced child exit, reconnect, stable Core PID and loopback
ports, and the pre-restart shutdown barrier including a clean session lock.
Optionally set WAKE_TEST to the rikka-input test executable to run independent
scheduler and loopback tests during suspension.

Two loopback runs after close and reopen measured 17.09 and 17.05 MiB
physical footprint and 0.040% and 0.078% CPU over ten seconds. P0 after
opening and closing the window was 30.35 MiB. No paired device or live input
hooks. The P0 bare service did not include the AppKit menu and display work.

## Before enabling by default

- Bring the full menu, global hotkeys, drop targets, island and background
  update timer into the Core lifecycle. The current menu only opens and quits.
- NSH still handles the package in the UI process. Install and stable return
  both wait for Core exit before restart. Verify a signed bundle upgrade,
  permissions and relaunch on real Macs, including login launch and rollback.
- Verify real Mac/Windows handoff latency, held keys, display changes, drag
  continuity and reconnect while the UI is closed, suspended or restarting.

## Local verification

The combined Release suite passed 271 tests with 6 opt-in checks excluded.
The watchdog and wake probes also passed separately. A standalone wake probe
during UI suspension measured p50/p95/p99/max of 16/34/51/6280 us. In two
interleaved 500-sample runs per input test binary, default p95 was 39/42 us
and split p95 was 40/40 us. These measure host scheduling, not the UI socket
or end-to-end input. The isolated 6.28 ms outlier has no confirmed cause.
