# macOS idle P0 at 629701c

Run from the worktree root with `bash experiments/run.sh core hidden warm warm hidden core`.
Each child uses a disposable HOME, test identity, loopback discovery and QUIC, no paired devices or global shortcut registrations. No release updater. Warm opens the first-run window for three seconds then sets its open signal to false. Hidden starts NSH without opening it. Core runs the existing session and power setup with a Foundation run loop and skips NSH startup entirely. All use the same linked Release executable.

After 8 seconds of startup, measure 21 physical footprint samples one second apart (median MiB) and CPU time delta over wall time (100% = one core). Each wake test runs separately in a test process after the idle interval with the child still running. Other compilation was active. These are host scheduling samples, not input latency or proof of equivalence. No live peers, input hooks or IPC. Core omits tray, shortcuts, display reporting and island. Savings are not a prediction for a complete background agent.

```
test result: ok. 67 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.49s
core MiB 5.48 CPU% 0.055
500 wake samples in us: p50=15 p95=29 p99=35 max=74
hidden MiB 18.22 CPU% 0.058
500 wake samples in us: p50=29 p95=43 p99=74 max=93
warm MiB 30.08 CPU% 0.053
500 wake samples in us: p50=22 p95=45 p99=69 max=175
warm MiB 30.61 CPU% 0.06
500 wake samples in us: p50=23 p95=36 p99=64 max=79
hidden MiB 18.33 CPU% 0.058
500 wake samples in us: p50=19 p95=30 p99=43 max=59
core MiB 5.48 CPU% 0.055
500 wake samples in us: p50=25 p95=37 p99=54 max=72
```
