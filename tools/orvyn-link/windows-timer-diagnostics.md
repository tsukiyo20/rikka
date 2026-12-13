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
