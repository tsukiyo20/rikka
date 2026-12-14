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
