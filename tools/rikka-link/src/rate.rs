//! Explicit benchmark modes. The busy-wait pacer is for short test runs only.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Tokio8k,
    Deadline8k,
}

pub const PERIOD: Duration = Duration::from_micros(125);

impl Mode {
    pub fn count(self) -> u64 {
        match self {
            Self::Normal => 1000,
            _ => 80_000,
        }
    }

    pub fn tag(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Tokio8k => 1,
            Self::Deadline8k => 2,
        }
    }
}

/// Never replay a long backlog of missed ticks.
pub fn next_due(due: Instant, actual: Instant) -> Instant {
    let next = due + PERIOD;
    if actual >= next {
        actual + PERIOD
    } else {
        next
    }
}

#[derive(Default)]
pub struct Gaps {
    first: Option<Instant>,
    last: Option<Instant>,
    ns: Vec<u64>,
}

impl Gaps {
    pub fn new(count: usize) -> Self {
        Self {
            ns: Vec::with_capacity(count),
            ..Self::default()
        }
    }
    pub fn mark(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        if let Some(prev) = self.last.replace(now) {
            self.ns.push((now - prev).as_nanos() as u64);
        }
    }
    // Fixed-length high-rate summary: updates, elapsed ns, median, p99, max,
    // short (< 62.5 us) and long (> 250 us) intervals.
    pub fn summary(mut self) -> [u64; 7] {
        let (Some(first), Some(last)) = (self.first, self.last) else {
            return [0; 7];
        };
        self.ns.sort_unstable();
        let n = self.ns.len();
        let rank = |p: usize| {
            if n == 0 {
                0
            } else {
                self.ns[(n * p).div_ceil(100) - 1]
            }
        };
        [
            n as u64 + 1,
            (last - first).as_nanos() as u64,
            rank(50usize),
            rank(99),
            rank(100),
            self.ns.partition_point(|&x| x < 62_500) as u64,
            (n - self.ns.partition_point(|&x| x <= 250_000)) as u64,
        ]
    }
}

pub fn print(label: &str, [count, ns, p50, p99, max, short, long]: [u64; 7]) {
    let gaps = count.saturating_sub(1) as f64;
    println!(
        "{label} count={count} hz={:.1} elapsed_s={:.4} gap_us p50={:.2} p99={:.2} max={:.2} short_pct={:.2} long_pct={:.2}",
        gaps * 1e9 / ns.max(1) as f64,
        ns as f64 / 1e9,
        p50 as f64 / 1e3,
        p99 as f64 / 1e3,
        max as f64 / 1e3,
        short as f64 * 100. / gaps.max(1.),
        long as f64 * 100. / gaps.max(1.)
    );
}

#[cfg(windows)]
mod windows {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(period: u32) -> u32;
        fn timeEndPeriod(period: u32) -> u32;
    }
    pub struct Resolution(());
    impl Resolution {
        pub fn request() -> crate::Result<Self> {
            // SAFETY: valid integer argument; guard pairs a successful request.
            if unsafe { timeBeginPeriod(1) } != 0 {
                return Err("1 ms timer request failed".into());
            }
            Ok(Self(()))
        }
    }
    impl Drop for Resolution {
        fn drop(&mut self) {
            // SAFETY: release the same period exactly once.
            if unsafe { timeEndPeriod(1) } != 0 {
                eprintln!("timer release failed");
            }
        }
    }
}
#[cfg(windows)]
pub use windows::Resolution;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gap_thresholds_and_rank() {
        let mut g = Gaps::default();
        let mut t = Instant::now();
        g.mark(t);
        for ns in [62499, 62500, 250000, 250001] {
            t += Duration::from_nanos(ns);
            g.mark(t);
        }
        assert_eq!(g.summary(), [5, 625000, 62500, 250001, 250001, 1, 1]);
    }
    #[test]
    fn stall_resets_deadline() {
        let start = Instant::now();
        let late = start + PERIOD * 10;
        assert_eq!(next_due(start, late), late + PERIOD);
        assert_eq!(next_due(start, start + PERIOD / 4), start + PERIOD);
    }
}
