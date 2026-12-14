# Orvyn Link

Orvyn Link tests a QUIC connection in both directions using a fixed synthetic input trace. It does not read or control your keyboard, mouse, clipboard, or displays.

Use a trusted LAN. The client verifies the host using a fresh public certificate. The host keeps the private key in memory, accepts one connection, and does not authenticate the client. Share the session files only with the intended tester.

## Automatic frequency sweep

Run the sweep when both machines can stay awake and otherwise idle for about 12 minutes. The sender deliberately spins on a deadline and can occupy a logical CPU core, even at 125 Hz. This measures timing under controlled pacing, not the power cost of a production input engine.

1. On the Mac, launch `Start-Sweep-Mac.command`. Keep its terminal open. Choose the physical LAN IPv4 address if prompted. The ten-minute limit applies only to waiting for the first connection.
2. Transfer the newly selected `Orvyn-Sweep-Windows-x64.zip` to Windows and extract it into a fresh writable directory. Launch `Start-Windows.cmd` once. The client connects to the Mac and both computers alternate sending on that connection.
3. Wait for 48 completed stages. The Mac reveals `sweep-host.html` in its session folder. Windows writes `sweep-client.html` beside its launcher. Each endpoint receives the results for both directions. Client → Host is Windows → Mac with this setup.

The sweep uses 125, 250, 333, 500, 1,000, 2,000, 4,000 and 8,000 Hz. Each direction gets 15 seconds worth of synthetic samples at each rate in each of three rounds. The second round reverses the rate and direction order. The third begins at 1,000 Hz. Each second of the trace includes one press and release each for a mouse button and a key. No sample is skipped at the generator. After a missed period the sender resets its deadline, so actual duration can be longer. The receiver validates control events and the final position independently of datagram counts.

### CLI and short check

Use the same flag on both peers. Replace the example IP with the Mac's LAN address. Transfer the current session's `address.txt` and `server.der` before running the client. Use a new output directory on every run to preserve earlier results.

```sh
# Mac
cargo run --locked --release -p orvyn-link -- --sweep host 192.168.1.20:0 /tmp/orvyn-sweep-01
```

```powershell
# Windows
cargo run --locked --release -p orvyn-link -- --sweep join "$HOME\Downloads\orvyn-sweep-01"
```

For a single-machine check, run the following from the repository root. The quick version uses one round and one second per direction and rate. Use it for functional checks only. Replace `--quick-sweep` with `--sweep` to run the full schedule. Loopback shares a process, so each CPU figure includes both endpoints. For separate CPU measurements, start two processes with `host 127.0.0.1:0` and `join` using the same session directory.

```sh
cargo run --locked --release -p orvyn-link -- --quick-sweep loopback target/sweep-01
```

### Report files

Each endpoint writes a stage log (`.jsonl`), per-stage metrics (`.csv`), a per-rate rollup (`.summary.csv`) and a standalone interactive report (`.html`). The JSONL file gets one record per completed stage. If interrupted, export the completed rows without reconnecting.

```sh
cargo run --locked --release -p orvyn-link -- report target/sweep-01/sweep-host.jsonl
```

- **Timing.** The detailed CSV reports P50, P95, P99, P99.9 and maximum gaps in milliseconds before QUIC enqueue, on each unique datagram read, and at position application. Rates use the first and last event. Counts include gaps strictly over 4, 8 and 16 ms. Always compare against the nominal period. For instance, 8 ms is normal at 125 Hz. Short gaps span less than half a target period.
- **Completeness.** Missing percentage uses the unique datagrams read before a reliable final marker sent after a 50 ms grace period. Late, discarded and lost samples all contribute. QUIC receipt, pointer application and packet loss on the wire are distinct. A missing motion datagram can be repaired by cumulative motion or a reliable button position. Inspect the missing count even when control checks pass.
- **Relative input age.** Each applied sample keeps its sender timestamp. Subtract the smallest observed receiver-minus-sender time difference in that stage, then sample the age of the most recently applied position every 100 µs between the first and last updates. P99 therefore includes stalls. Clock drift and the sampling grid affect this estimate, especially at high rates. It excludes the fastest delivery time and cannot give absolute one-way latency.
- **Cost.** Sender traffic counts QUIC UDP bytes during the sending phase, including protocol overhead. It excludes link-layer headers. CPU is process CPU time divided by elapsed time. A full logical core is 100%. The receiver includes the short wait for the final marker.
- **Comparison.** Summaries use medians of stage-level rates and percentiles, the largest gap across rounds, and summed counts. Review both directions and the worst gap before selecting a rate. Synthetic loopback alone cannot pick a Wi-Fi default.

## Test a Mac and a Windows PC

### With the Mac test kit

1. On the Mac, double-click `Start-Mac.command` and keep its window open. If prompted, enter the Mac's LAN IPv4 address. The host listens on a dynamic UDP port for up to ten minutes.
2. Transfer the selected `Orvyn-Windows-x64.zip` to the Windows PC using a trusted channel. Extract the entire archive into a writable folder.
3. Double-click `Start-Windows.cmd`. The client requires neither Rust nor administrator privileges. The test build is unsigned. If local policy blocks execution, stop and record the message.
4. Look for `PASS | synthetic input only`. The Mac saves both directions in `Session-*/Mac-results.txt`. The Windows client saves `Windows-results.txt` in the extracted folder.

Every host launch creates a new certificate and address. Use the new archive each time. If a VPN or multiple adapters affect interface selection, run `ORVYN_IP=192.168.1.20 ./Start-Mac.command` from the kit directory, replacing the example address with the Mac's LAN IPv4 address.

### With Rust installed on both machines

Run from the repository root on each machine. On the Mac, substitute its LAN IPv4 address and choose a new session directory outside the checkout.

```sh
cargo run --locked --release -p orvyn-link -- host 192.168.1.20:0 /tmp/orvyn-session
```

Copy only `address.txt` and `server.der` from that session to a new folder on Windows. In PowerShell, point the client at the folder containing both files.

```powershell
cargo run --locked --release -p orvyn-link -- join "$HOME\Downloads\orvyn-session"
```

You can build the Windows client in advance with `cargo build --locked --release -p orvyn-link`. If the host times out, restart it and copy the new session files.

## Isolate sender timing

Run this on one computer without starting the other endpoint.

```sh
cargo run --locked --release -p orvyn-link -- diagnose
```

The first stage runs the same 4 ms Tokio interval as the sender for 1,000 ticks, with no network traffic. It reports the achieved rate, intervals longer than 8 ms, and wake-up delays relative to each scheduled tick. The second stage runs both QUIC endpoints on the same computer using loopback. The two endpoints print overlapping copies of the same statistics.

Compare the timer rate with the loopback and LAN sending rates on the same machine. A slow timer alone shows that the timing problem can occur without Wi-Fi. A slow loopback alone calls for inspecting runtime and transport work. Repeat under similar load before drawing conclusions. These tests measure synthetic packet pacing, not physical mouse polling.

See the [Windows timer diagnostics](windows-timer-diagnostics.md) for the timer resolution experiment and frequency sweep.

## Local checks and packaging

For a single-machine check, run the following command from the repository root. Both endpoints print to the same terminal.

```sh
cargo run --locked --release -p orvyn-link -- loopback
```

To build the kit on an Apple Silicon Mac, install the Rust target `x86_64-pc-windows-gnu` and MinGW-w64. Choose an absolute output path outside the checkout.

```sh
tools/orvyn-link/package-mac.sh "$HOME/Downloads/Orvyn-Link"
```

## Optional 8 kHz comparison

Run the two release tests in sequence on an idle machine. Each sends 80,000 synthetic motion samples per direction, with 640 button and 640 key transitions per direction. Each direction takes about ten seconds at the target rate. The target is capped at 8,000 Hz. No physical mouse is required.

```sh
cargo run --locked --release -p orvyn-link -- --8k-tokio loopback
cargo run --locked --release -p orvyn-link -- --8k loopback
```

- `--8k-tokio` uses a 125 microsecond Tokio interval with the existing delay policy. During transmission on Windows it requests 1 ms timer resolution and releases it afterwards.
- `--8k` waits for absolute deadlines and resets the schedule after a full period of lateness. It can occupy one CPU core during transmission. This is a short benchmark mode only. The default 250 Hz run is unchanged.
- For Windows loopback, place `Compare-8k-Windows.cmd` beside the matching executable and run it. Both runs write to `Orvyn-8k-results.txt`.
- For a LAN test, run `Start-8k-Mac.command` and transfer its fresh `Orvyn-8k-Windows-x64.zip` as above. Both endpoints use the deadline mode. With the CLI, put the same flag before both `host` and `join`.

Compare `Enqueued` (before the QUIC API call) with `Applied` (when the receiver advances the simulated position). Both report their own count, elapsed time, average Hz, and P50, P99, and maximum interval in microseconds. The mean rate uses the time between the first and last event. `short_pct` counts gaps below 62.5 microseconds and `long_pct` counts gaps above 250 microseconds. A high mean rate can hide bursty delivery. A received datagram may be superseded before its motion is applied. Peer lines repeat the remote summary. Neither timing series measures physical mouse polling or screen latency.

## Reading the default results

In each direction, the sender runs 100 sequential stream echoes, then sends 1,000 cumulative motion datagrams at a target rate of 250 Hz. A reliable stream carries eight button transitions, eight key transitions, and a final snapshot 25 ms after motion stops.

The receiver verifies the built-in trace, button coordinates, key state, and final position. A pass confirms the functional checks. It allows some datagrams to be lost or to arrive after the final snapshot.

| Field | Meaning |
|---|---|
| `stream_echo_rtt_ms` | Application round-trip time during the separate echo phase. It does not measure one-way pointer latency. |
| `actual_hz`, `max_send_gap_ms` | Actual sending rate and longest send interval on the sender's clock. |
| `max_update_gap_ms` | Longest gap between applied positions on the receiver, including scheduling delays. |
| `end_error` | Final synthetic position error. A passing run requires zero. |

The clocks are independent and the longest gaps may occur at different times. Subtracting the two maxima cannot isolate network jitter. These tests do not cover native input, display latency, traffic shaping, sleep, or automatic reconnection.
