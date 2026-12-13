# Orvyn Link

Orvyn Link tests a QUIC connection in both directions using a fixed synthetic input trace. It does not read or control your keyboard, mouse, clipboard, or displays.

Use a trusted LAN. The client verifies the host using a fresh public certificate. The host keeps the private key in memory, accepts one connection, and does not authenticate the client. Share the session files only with the intended tester.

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
