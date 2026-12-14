# Windows timer diagnostics

On this Windows PC, requesting 1 ms timer resolution for the Orvyn Link process raised QUIC loopback pacing from about 64 Hz to 250 Hz. Releasing the request returned pacing to about 64 Hz. The timer-only test tracked the same change, which isolates the slowdown to timer wake-ups on this machine.

## Test setup

- Windows x86-64, OS build `10.0.26300.0`, using a release build from Orvyn commit `8178324`.
- `orvyn-link diagnose` measures 1,000 Tokio interval ticks without network activity, then runs a QUIC loopback exchange with 1,000 synthetic motion datagrams per direction.
- The experiment used a temporary build with an opt-in call to `timeBeginPeriod(1)` and a matching `timeEndPeriod(1)`. Both calls succeeded. [Microsoft timer resolution API](https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod)

## Default and 1 ms comparison

All three runs used the same release binary and targeted 250 Hz.

| Condition | Timer only | Median timer gap | Timer gaps over 8 ms | QUIC TX, client / host |
| --- | ---: | ---: | ---: | ---: |
| Default | 64.3 Hz | 15.559 ms | 999/999 | 64.3 / 64.4 Hz |
| 1 ms request | 249.9 Hz | 4.002 ms | 0/999 | 250.0 / 250.0 Hz |
| Default again | 64.3 Hz | 15.551 ms | 999/999 | 64.4 / 64.3 Hz |

Each direction received all 1,000 datagrams and passed the button, key, and final-position checks.

## Frequency sweep

The sweep used the 1 ms timer request, kept the Tokio interval's existing `MissedTickBehavior::Delay`, and changed only its requested period to the reciprocal of each target frequency. It also recorded send gaps to distinguish evenly spaced sends from short bursts. The send gap is measured immediately before each datagram is queued for QUIC.

The highest tested rate with fewer than 1% of send gaps shorter than half the target period was **333 Hz**. Both runs met that threshold in both directions. At 350 Hz, 28–29 of 999 gaps per direction were shorter than half the target period.

Selected results are shown below. Ranges cover both directions and any repeat runs. The table excludes two trials that briefly overlapped.

| Target | Measured enqueue rate | Send gap p99 | Gaps below half the target period, out of 999 | Motion updates applied, out of 1,000 |
| ---: | ---: | ---: | ---: | ---: |
| 250 Hz | 250.0 Hz | 5.032–5.059 ms | 0 | 1,000 |
| 300 Hz | 299.9–300.1 Hz | 5.006–5.031 ms | 0–3 | 1,000 |
| 333 Hz | 332.9–333.1 Hz | 4.025–4.099 ms | 1–4 | 1,000 |
| 350 Hz | 349.9–350.1 Hz | 4.038–4.058 ms | 28–29 | 1,000 |
| 375 Hz | 375.0–375.1 Hz | 4.030–4.055 ms | 64–81 | 1,000 |
| 400 Hz | 399.8–400.0 Hz | 4.023–4.869 ms | 106–123 | 1,000 |
| 500 Hz | 500.1 Hz | 3.062–3.103 ms | 61–76 | 1,000 |
| 1,000 Hz | 999.8–1,000.3 Hz | 2.672–2.895 ms | 360–406 | 999–1,000 |
| 4,000 Hz | 3,984.5–4,009.8 Hz | 2.009–2.969 ms | 825–862 | 973–995 |
| 64,000 Hz | 61,655.2–65,461.0 Hz | 0.119–0.902 ms | 929–936 | 535–696 |

Every included trial received 1,000 datagrams per direction and passed the button, key, and final-position checks. At the highest target, the 1,000 samples were enqueued in roughly 15–16 ms and the receiver applied 535–696 position updates. The measured rate at that target describes brief bursts entering the QUIC queue. These trials establish neither a sustained throughput ceiling nor a LAN or physical-input rate.

## Sustained 8 kHz loopback and LAN

Release builds from commit `5061bdf` targeted a 125 µs interval for 80,000 synthetic datagrams per direction, about ten seconds per direction. Windows x86-64 ran both loopback modes. The LAN run used `--8k` on both the Windows client and the Apple Silicon Mac host.

| Test | Enqueue rate | Enqueue gap p99 | Applied update rate | Applied gap p99 | Applied gap max | Applied gaps under 62.5 µs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Windows loopback, `--8k-tokio` | 7,999.6–8,000.4 Hz | 1,999.20–2,000.30 µs | 7,670.0–7,707.6 Hz | 2,015.00–2,025.40 µs | 3,555.30–3,581.00 µs | 91.10–91.12% |
| Windows loopback, `--8k` | 7,999.4–7,999.5 Hz | 125.00 µs | 7,999.2–7,999.5 Hz | 173.40–173.60 µs | 438.60–458.20 µs | 0.30–0.40% |
| Windows → Mac LAN, `--8k` | 7,998.4 Hz | 125.10 µs | 7,202.4 Hz | 3,843.17 µs | 28,245.12 µs | 94.11% |
| Mac → Windows LAN, `--8k` | 7,999.8 Hz | 125.04 µs | 7,450.6 Hz | 2,895.60 µs | 18,724.30 µs | 93.08% |

All runs passed. Both receivers counted all 80,000 datagrams per direction, validated all 640 button and 640 key transitions, and finished with zero position error. On the LAN, the Mac applied 72,043 updates and Windows applied 74,501. Received motion can be superseded before it is applied.

With `--8k`, sender pacing was similar on loopback and across the LAN. The LAN receivers applied updates in bursts, with much longer pauses than the Windows loopback receiver. Enqueue timestamps are taken before the QUIC API call, and application timestamps are taken when the receiver advances the simulated position. The single LAN run cannot locate where the batching occurred between those two points.

## Locating the LAN bursts

Two follow-up runs used a temporary instrumented release build from `5061bdf` and kept both peers in `--8k` mode. The probe timed successful UDP socket sends and receives, QUIC `read_datagram()` completions, and applied updates. The first follow-up used a Mac tcpdump capture and found bursty Windows traffic already present at Mac ingress. The second captured the same exchange at both hosts, using Windows PktMon in NIC-only mode and tcpdump on the Mac. Windows was connected over 5 GHz Wi-Fi.

| Direction | Sender NIC capture gap p99 | Receiver NIC capture gap p99 | QUIC read gap p99 | Applied update gap p99 |
| --- | ---: | ---: | ---: | ---: |
| Windows → Mac | 150.92 µs | 4,230.98 µs | 4,351.88 µs | 4,543.96 µs |
| Mac → Windows | 131.13 µs | 3,962.99 µs | 3,387.10 µs | 3,493.30 µs |

The NIC columns use six-second windows during each direction's send phase. Each gap uses the observing host's clock and measures spacing at that point. In the NIC capture windows, gaps below 62.5 µs rose from 0.21% at the Windows sender to 95.62% at the Mac receiver, and from 0.00% at the Mac sender to 94.13% at the Windows receiver.

The bursts were visible by the receiving NIC capture point in both directions, and persisted through the UDP socket and QUIC read. Both runs passed with 80,000 of 80,000 QUIC datagrams received per direction and zero final position error. The simultaneous run's Windows ingress capture contained 31,752 matching UDP records in its sampling window, compared with 48,000 records in the corresponding Mac egress window. The Windows ingress gap statistics cover the captured sample.

The captures bound the onset of batching to the path between the host NIC observation points. That path includes driver and hardware processing, the wireless link, and the access point. A repeat with both peers on wired Ethernet would test whether removing wireless access reduces the batching.

## Automatic LAN frequency sweep

Release builds from commit `aebbe28` passed all 16 stages of the Windows quick loopback and all 48 stages of the Windows–Mac LAN sweep. The LAN run covered eight rates in both directions for three rounds, with 15 seconds of synthetic samples per stage. Windows was the client and Mac was the host. Both endpoints exported identical per-stage CSV data.

| Target | Windows → Mac applied gap p99 | Mac → Windows applied gap p99 | Windows → Mac relative age p99 | Mac → Windows relative age p99 |
| ---: | ---: | ---: | ---: | ---: |
| 125 Hz | 14.67 ms | 11.43 ms | 15.39 ms | 11.32 ms |
| 250 Hz | 7.23 ms | 7.58 ms | 7.54 ms | 8.21 ms |
| 333 Hz | 7.05 ms | 7.04 ms | 8.54 ms | 12.23 ms |
| 500 Hz | 6.68 ms | 5.92 ms | 11.26 ms | 10.04 ms |
| 1,000 Hz | 6.53 ms | 5.17 ms | 8.97 ms | 13.67 ms |
| 2,000 Hz | 5.85 ms | 4.73 ms | 14.44 ms | 8.80 ms |
| 4,000 Hz | 5.43 ms | 3.95 ms | 17.59 ms | 12.50 ms |
| 8,000 Hz | 4.15 ms | 3.43 ms | 22.92 ms | 11.70 ms |

Table entries are medians of the three stage-level p99 values for each rate and direction. Relative age measures how old the most recently applied position is after subtracting the shortest observed sender-to-receiver time difference in that stage. For the full metric definitions, see the [sweep report fields](README.md#report-files).

The receivers counted 1,458,680 of 1,458,720 enqueued datagrams before their stages' final markers. The 40 missing at that point were all Mac → Windows, with 4 at 333 Hz, 2 at 1,000 Hz, and 34 at 4,000 Hz.

The 8,000 Hz target had the lowest median applied gap p99 in both directions. Its longest applied gap was 119.19 ms, and the longest in the full sweep was 194.97 ms at 250 Hz. Windows → Mac relative age p99 was 22.92 ms at 8,000 Hz versus 7.54 ms at 250 Hz. These measures describe different aspects of how regularly the receiver advances to fresh input. A Wi-Fi default needs to account for both, along with the worst gaps across repeated runs.
