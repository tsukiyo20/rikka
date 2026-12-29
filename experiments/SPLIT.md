# macOS split-process experiment

This worktree has an opt-in Cargo feature, `mac-split`. Normal builds and Windows
keep the existing application lifecycle. Do not ship this experiment yet.

The main executable owns the session lock, permissions, power observers,
display inventory, DDC worker and native drag tickets. In P2 it runs NSH
in accessory mode, with the main window closed. The permanent tray, global
shortcuts, transient file island, native drop targets and 24-hour update
schedule use the same implementations as the single-process app. A drag
never has to cold-start a child. The main window and installer UI live in a
separate process. The child runs the same executable with an inherited socket pair. There is no
listening IPC port. Closing the window exits the child. Reopening creates
a new socket and hydrates the UI from the current snapshot. Only explicit
quit or update shutdown requests stop the actor.

Only Core writes the schedule. The child mirrors the badge and preferences,
reports installation activity and forwards manual results and deferrals.
Core can route requests to an existing child or spawn one with the latest
destination. An acknowledgment is scoped to the request sequence so an old
acknowledgment cannot discard a newer navigation request.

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
P2_LOGIN=1 python3 experiments/split.py
cargo test --locked --release --lib -p nsh-app-rikka -p rikka-session -p rikka-input \
  --features nsh-app-rikka/mac-split,nsh-app-rikka/release-updates
```

The test checks native close, duplicate reopen, preference round trips,
suspended child, forced child exit, reconnect, stable Core PID and loopback
ports, and the pre-restart shutdown barrier including a clean session lock.
Optionally set WAKE_TEST to the rikka-input test executable to run independent
scheduler and loopback tests during suspension.

P2_LOGIN simulates the launch reason. It checks that no main window or child
appears, then explicitly opens the UI. Both paths exercise tab routing and
verify the real AppKit window count and accessory activation policy before,
during and after opening the file island without a UI child. The probe
disables global shortcut registration and does not simulate OS login itself.

## P1 baseline

Two loopback runs after close and reopen measured 17.09 and 17.05 MiB
physical footprint and 0.040% and 0.078% CPU over ten seconds. P0 after
opening and closing the window was 30.35 MiB. No paired device or live input
hooks. The P0 bare service did not include the AppKit menu and display work.

## Before enabling by default

- NSH still handles the package in the UI process. Install and stable return
  both wait for Core exit before restart. Verify a signed bundle upgrade,
  permissions and relaunch on real Macs, including login launch and rollback.
- Verify real Mac/Windows handoff latency, held keys, display changes, drag
  continuity and reconnect while the UI is closed, suspended or restarting.

## P1 verification

The combined Release suite passed 271 tests with 6 opt-in checks excluded.
The watchdog and wake probes also passed separately. A standalone wake probe
during UI suspension measured p50/p95/p99/max of 16/34/51/6280 us. In two
interleaved 500-sample runs per input test binary, default p95 was 39/42 us
and split p95 was 40/40 us. These measure host scheduling, not the UI socket
or end-to-end input. The isolated 6.28 ms outlier has no confirmed cause.

## P2 verification

The Release build with both features enabled and a disposable home directory
used the loopback transport. To repeat, add `,release-updates` to the build
feature list above. The test profile has no production update assets. It
exercises the restart barrier, not a signed download and install.

| Phase | Physical footprint (MiB) | CPU (one core, 10 s) |
| --- | ---: | ---: |
| Simulated login, no UI yet | 19.19 | 0.086% |
| Main window open | 19.75 Core + 28.83 UI | not sampled |
| Reopened and closed | 19.81 | 0.048% |
| File island opened and dismissed | 22.14 | 0.043% |

These are single-run samples. The foreground process has a cost while it is
alive. The accessory retains some graphics resources after showing its first
popup. Compare the closed-window result with 30.35 MiB for the warm P0
single-process build. The different builds and short CPU samples do not
establish a CPU improvement.

The combined Release library suite passed 275 tests with six opt-in tests
excluded. The watchdog and wake tests were also run separately. With the UI
suspended, the standalone 500-sample wake test recorded p50/p95/p99 of
22/37/53 us and a 14,371 us maximum. A standalone bidirectional QUIC crossing
test passed. These probes do not time actual cross-machine input. Investigate
tail latency on paired hardware before enabling the feature.

A second run with normal startup measured 19.27 MiB / 0.060% after
reopening and closing, 22.00 MiB / 0.095% after the island, and 19.16 +
29.30 MiB with the main window open. Its wake p95/p99/max was 41/58/953 us.
Interleaving default, split, split and default test binaries (500 samples
each) produced p95 of 34, 36, 33 and 49 us. The large outlier did not repeat.

During development one run showed an unexpected extra child and an NSH
disposed-window signal panic. The request acknowledgment now runs on the
socket reader and publication is serialized with acknowledgment. Both
final runs asserted child counts and absence of panics. The original
failure was intermittent and its cause was not conclusively isolated.
