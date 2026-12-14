use serde::{Deserialize, Serialize};
use std::time::Instant;

#[cfg(unix)]
fn cpu() -> Option<f64> {
    let mut ts = std::mem::MaybeUninit::uninit();
    // SAFETY: clock_gettime initializes the supplied timespec on success.
    unsafe {
        if libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, ts.as_mut_ptr()) != 0 {
            return None;
        }
        let t = ts.assume_init();
        Some(t.tv_sec as f64 + t.tv_nsec as f64 / 1e9)
    }
}
#[cfg(windows)]
fn cpu() -> Option<f64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            handle: isize,
            created: *mut u64,
            exited: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
    }
    let (mut a, mut b, mut k, mut u) = (0, 0, 0, 0);
    // SAFETY: four disjoint 8-byte FILETIME outputs, read only on success.
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) } == 0 {
        return None;
    }
    Some((k + u) as f64 / 1e7)
}

pub struct Meter(Instant, Option<f64>);
impl Meter {
    pub fn start() -> Self {
        Self(Instant::now(), cpu())
    }
    pub fn finish(self) -> Option<f64> {
        Some((cpu()? - self.1?) * 100.0 / self.0.elapsed().as_secs_f64())
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Distribution {
    pub count: usize,
    pub hz: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub p999: f64,
    pub max: f64,
    pub short_pct: f64,
    pub over4: usize,
    pub over8: usize,
    pub over16: usize,
}
fn q(v: &[u64], p: usize) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v[(v.len() * p).div_ceil(1000) - 1] as f64 / 1e6
}
pub fn distribution(stamps: &[Instant], target: usize) -> Distribution {
    let mut gaps: Vec<_> = stamps
        .windows(2)
        .map(|p| (p[1] - p[0]).as_nanos() as u64)
        .collect();
    let n = gaps.len();
    let hz = n as f64 * 1e9 / (gaps.iter().sum::<u64>().max(1) as f64);
    gaps.sort_unstable();
    let over = |v| n - gaps.partition_point(|&x| x <= v);
    Distribution {
        count: stamps.len(),
        hz,
        p50: q(&gaps, 500),
        p95: q(&gaps, 950),
        p99: q(&gaps, 990),
        p999: q(&gaps, 999),
        max: q(&gaps, 1000),
        short_pct: 100. * gaps.partition_point(|&x| x * (target as u64) * 2 < 1_000_000_000) as f64
            / n.max(1) as f64,
        over4: over(4_000_000),
        over8: over(8_000_000),
        over16: over(16_000_000),
    }
}

// Estimate age above the fastest observed delivery, without clock synchronization.
// Sample every 100 us even while the receiver is stalled.
pub fn age(log: &[(u64, Instant)], sent: &[u64]) -> f64 {
    if log.len() < 2 {
        return 0.;
    }
    let elapsed = |t: Instant| (t - log[0].1).as_nanos() as i64;
    let offset = log
        .iter()
        .map(|&(seq, t)| elapsed(t) - sent[seq as usize] as i64)
        .min()
        .unwrap();
    let mut ages = Vec::new();
    let mut t = 0;
    for pair in log.windows(2) {
        let origin = sent[pair[0].0 as usize] as i64 + offset;
        while t < elapsed(pair[1].1) {
            ages.push((t - origin).max(0) as u64);
            t += 100_000;
        }
    }
    ages.sort_unstable();
    q(&ages, 990)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn gaps_are_strict_and_depend_on_target() {
        let base = Instant::now();
        let stamps = [0, 1, 5, 13, 29, 46].map(|ms| base + Duration::from_millis(ms));
        let d = distribution(&stamps, 125);
        assert_eq!((d.over4, d.over8, d.over16), (3, 2, 1));
        assert_eq!(d.short_pct, 20.);
        assert_eq!(distribution(&stamps, 500).short_pct, 0.);
        assert_eq!(
            (d.p50, d.p95, d.p99, d.p999, d.max),
            (8., 17., 17., 17., 17.)
        );
    }

    #[test]
    fn age_counts_pauses_and_cancels_a_fixed_clock_offset() {
        let base = Instant::now();
        let stamps = [
            (1, base),
            (2, base + Duration::from_millis(1)),
            (3, base + Duration::from_millis(11)),
        ];
        let sent = [0, 0, 1_000_000, 11_000_000];
        assert_eq!(age(&stamps, &sent), 9.8);
        assert_eq!(age(&stamps, &sent.map(|v| v + 700_000_000)), 9.8);
    }
}
