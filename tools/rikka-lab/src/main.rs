//! Virtual clock, 1 ms ticks. No sleeps, sockets or desktop input.
use rikka_core::pointer::{Boundary, Receiver, Snapshot, Source};
use std::collections::VecDeque;

const N: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    OrderedFifo,
    OrderedLatest,
    DatagramLatest,
}
#[derive(Clone, Copy, Debug)]
enum Profile {
    Clean,
    Wireless,
    Burst,
    SlowSink,
    LastLost,
}

struct Sample {
    snapshot: Snapshot,
    arrival: Option<usize>,
}

fn trace(profile: Profile, seed: u64) -> (Vec<Sample>, Boundary) {
    let mut source = Source::default();
    let mut rng = seed;
    let samples = (1..=N)
        .map(|t| {
            let dx = if t % 160 < 80 { 4 } else { -3 };
            let dy = if t % 200 < 100 { 2 } else { -2 };
            let snapshot = source.sample(dx, dy).unwrap();
            let mut roll = || {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                (rng >> 32) as usize
            };
            let arrival = match profile {
                Profile::Wireless if roll() % 100 < 3 => None,
                Profile::Wireless => Some(t + 3 + roll() % 7),
                Profile::Burst if (4000..4050).contains(&t) => None,
                Profile::LastLost if t == N => None,
                _ => Some(t + 1),
            };
            Sample { snapshot, arrival }
        })
        .collect();
    (samples, source.settle())
}

#[derive(Debug, PartialEq)]
struct Stats {
    age99: usize,
    max_age: usize,
    gap: usize,
    peak: usize,
    finish: usize,
    error: u64,
    applied: usize,
}

fn run(profile: Profile, mode: Mode, samples: &[Sample], settle: Boundary) -> Stats {
    let mut deliveries = Vec::new();
    let mut ready = 0;
    for sample in samples {
        let frame = sample.snapshot;
        if mode == Mode::DatagramLatest {
            if let Some(t) = sample.arrival {
                deliveries.push((t, frame));
            }
        } else {
            // Each hole is recovered 20 ms after capture. Later bytes wait.
            let recovery = frame.motion.seq as usize + 20;
            let earliest = if matches!(profile, Profile::Burst) {
                4051
            } else {
                0
            };
            ready = ready.max(sample.arrival.unwrap_or(recovery.max(earliest)));
            deliveries.push((ready, frame));
        }
    }
    deliveries.sort_by_key(|&(t, _)| t);
    let mut incoming = deliveries.into_iter().peekable();
    let mut receiver = Receiver::default();
    let mut fifo = VecDeque::new();
    let mut ages = Vec::with_capacity(N);
    let (mut x, mut y) = (0_i64, 0_i64);
    let (mut seq, mut last, mut gap, mut peak, mut applied) = (0, 0, 0, 0, 0);
    let period = if matches!(profile, Profile::SlowSink) {
        2
    } else {
        1
    };
    let mut next_free = 0;
    // Reliable end-of-motion snapshot sent after 10 ms idle, 10 ms delivery.
    let mut tail = (mode == Mode::DatagramLatest).then_some(N + 20);
    for now in 1..=N * period + 100 {
        while incoming.peek().is_some_and(|(t, _)| *t <= now) {
            let (_, frame) = incoming.next().unwrap();
            if mode == Mode::OrderedFifo {
                fifo.push_back(frame);
            } else {
                receiver.offer(frame);
            }
        }
        peak = peak.max(fifo.len() + usize::from(receiver.pending()));
        if now >= next_free {
            if let Some(frame) = fifo.pop_front() {
                receiver.offer(frame);
            }
            let step = if tail.is_some_and(|t| now >= t) {
                tail = None;
                receiver.boundary(settle).and_then(|a| a.step)
            } else {
                receiver.drain()
            };
            if let Some(step) = step {
                x += step.delta.0;
                y += step.delta.1;
                seq = step.seq as usize;
                if last > 0 {
                    gap = gap.max(now - last);
                }
                last = now;
                applied += 1;
                next_free = now + period;
            }
        }
        // Include frozen intervals even when no events are injected.
        if now <= N {
            ages.push(now - seq);
        }
        if seq == N {
            break;
        }
    }
    assert_eq!(seq, N, "final sample was not applied");
    ages.sort_unstable();
    Stats {
        age99: ages[N * 99 / 100 - 1],
        max_age: ages[N - 1],
        gap,
        peak,
        finish: last - N,
        error: x.abs_diff(settle.at.motion.x) + y.abs_diff(settle.at.motion.y),
        applied,
    }
}

const PROFILES: [Profile; 5] = [
    Profile::Clean,
    Profile::Wireless,
    Profile::Burst,
    Profile::SlowSink,
    Profile::LastLost,
];
const MODES: [Mode; 3] = [Mode::OrderedFifo, Mode::OrderedLatest, Mode::DatagramLatest];

fn main() {
    let seed = std::env::args()
        .nth(1)
        .map_or(42, |s| s.parse().expect("expected a u64 seed"));
    println!(
        "seed,profile,mode,age_p99_ms,max_age_ms,max_gap_ms,peak_queue,settle_ms,end_error,applied"
    );
    for profile in PROFILES {
        let (samples, tail) = trace(profile, seed);
        for mode in MODES {
            let Stats {
                age99,
                max_age,
                gap,
                peak,
                finish,
                error,
                applied,
            } = run(profile, mode, &samples, tail);
            println!(
                "{seed},{profile:?},{mode:?},{age99},{max_age},{gap},{peak},{finish},{error},{applied}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converges_even_with_last_packet_lost() {
        for profile in PROFILES {
            let (samples, tail) = trace(profile, 42);
            for mode in MODES {
                let s = run(profile, mode, &samples, tail);
                assert_eq!(s.error, 0);
                if matches!(profile, Profile::Burst) {
                    assert_eq!(s.gap, 51);
                }
                if mode != Mode::OrderedFifo {
                    assert_eq!(s.peak, 1);
                }
                if matches!(profile, Profile::LastLost) {
                    assert_eq!(s.finish, 20);
                }
            }
        }
    }
    #[test]
    fn slow_consumer_does_not_replay_history() {
        let (samples, tail) = trace(Profile::SlowSink, 42);
        let fifo = run(Profile::SlowSink, Mode::OrderedFifo, &samples, tail);
        let latest = run(Profile::SlowSink, Mode::OrderedLatest, &samples, tail);
        assert_eq!(fifo.peak, 5000);
        assert!(latest.finish <= 2);
        assert!(latest.age99 <= 2);
    }
}
