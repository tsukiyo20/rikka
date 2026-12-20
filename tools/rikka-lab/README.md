# Rikka Lab

Compare three pointer delivery strategies under five simulated conditions. Each strategy sees the same movement trace and packet arrival schedule for a given scenario.

Run from the repository root. The optional integer seed defaults to 42. The program writes [CSV](seed42.csv) to standard output.

```sh
cargo run --release --locked -p rikka-lab -- 42
```

## Simulation

Each run covers ten seconds of motion. The source generates one cumulative position per millisecond and periodically reverses direction on each axis. At each tick, the receiver processes arrivals, applies at most one update if ready, and records the resulting position.

| Strategy | Delivery | Application queue |
|---|---|---|
| OrderedFifo | Wait for missing samples and deliver in order | Apply every sample in sequence |
| OrderedLatest | Wait for missing samples and deliver in order | Keep only the newest delivered position |
| DatagramLatest | Accept independent arrivals and reject stale samples | Keep only the newest position |

Ordered delivery assumes recovery 20 ms after capture, delayed until connectivity returns during an outage. The datagram model sends a reliable final snapshot after 10 ms of inactivity and allows 10 ms for delivery. The simulation omits congestion control, OS scheduling, and display refresh.

## Reading the CSV

| Field | Definition |
|---|---|
| `age_p99_ms`, `max_age_ms` | P99 and maximum age of the last applied sample, observed every millisecond during movement. The initial position has timestamp zero. Stalls count even when no updates arrive. |
| `max_gap_ms` | Longest interval between applied updates, including final recovery and excluding startup. |
| `peak_queue` | Largest application queue before consumption, excluding transport buffers. |
| `settle_ms` | Time from the last capture until the receiver applies the final position. |
| `end_error` | Sum of absolute final X and Y errors in simulated motion counts. |
| `applied` | Number of position updates applied. |

## Reference results

Wireless values are medians of per-run statistics over seeds 0 through 99. The other scenarios are deterministic. To reproduce the sweep, run `cargo build --release --locked -p rikka-lab`, then run `target/release/rikka-lab` once with each seed as its first argument.

| Scenario and metric | OrderedFifo | OrderedLatest | DatagramLatest |
|---|---:|---:|---:|
| Clean, fixed 1 ms one-way delay, P99 age | 1 ms | 1 ms | 1 ms |
| Wireless, 3% independent loss, 3–9 ms one-way delay, P99 age | 20 ms | 20 ms | 8 ms |
| Wireless, longest update gap | 12 ms | 18 ms | 7 ms |
| Burst, 50 consecutive losses, longest update gap | 51 ms | 51 ms | 51 ms |
| SlowSink, one update every 2 ms, peak queue | 5000 | 1 | 1 |
| SlowSink, time to settle | 10000 ms | 2 ms | 2 ms |
| LastLost, only the final sample lost, time to settle | 20 ms | 20 ms | 20 ms |

All runs ended at the intended position. A FIFO can keep the cursor moving with old samples even while it lags behind the source. A single pending position prevents that backlog. Ordered delivery can still stall while waiting for a missing sample. All three strategies had to wait through the full outage.

Use [Rikka Link](../rikka-link/README.md) to test a real network with synthetic input.
