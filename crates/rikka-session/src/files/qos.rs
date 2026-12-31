//! Adaptive AIMD QoS pacer for bulk LAN file streams.
//!
//! Real-time mouse movement and LAN audio frames travel over QUIC datagrams
//! (scheduled ahead of all streams), while keyboard/control/switching streams
//! run at QUIC priority `0`. Large file transfers (`priority = -30`) and lazy
//! clipboard file transfers (`priority = -20`) still share the physical Wi-Fi
//! airtime and router queues, so saturating the link can inflate RTT
//! (bufferbloat) and cause cursor jitter or audio dropouts.
//!
//! `AdaptivePacer` samples the live QUIC path stats (`rtt` and `lost_packets`)
//! with zero extra wire traffic and applies AIMD (Additive Increase /
//! Multiplicative Decrease):
//! - Immediately yields (×0.5 down to a 2 MiB/s floor) on packet loss or
//!   RTT inflation ≥ 15 ms above the link's baseline RTT.
//! - Gently trims (×0.8) on early RTT inflation ≥ 8 ms.
//! - Smoothly reclaims bandwidth (+4 MiB/s every 100 ms up to 64 MiB/s) once
//!   the link returns within 6 ms of baseline with zero loss.
use quinn::Connection;
use std::time::{Duration, Instant};

const MIN_BPS: u64 = 2 * 1024 * 1024;
const INITIAL_BPS: u64 = 32 * 1024 * 1024;
const MAX_BPS: u64 = 64 * 1024 * 1024;
const STEP_UP_BPS: u64 = 4 * 1024 * 1024;
const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
const SEVERE_RTT_INFLATION_MS: u32 = 15;
const EARLY_RTT_INFLATION_MS: u32 = 8;
const CLEAR_RTT_INFLATION_MS: u32 = 6;

pub(super) struct AdaptivePacer {
    rate_bps: u64,
    baseline_rtt_ms: Option<u32>,
    last_lost_packets: u64,
    last_adjust: Instant,
}

impl AdaptivePacer {
    pub(super) fn new(conn: &Connection) -> Self {
        let path = conn.stats().path;
        let rtt = (path.rtt.as_millis() as u32).max(1);
        Self::with_initial(rtt, path.lost_packets, Instant::now())
    }

    fn with_initial(rtt_ms: u32, lost_packets: u64, now: Instant) -> Self {
        Self {
            rate_bps: INITIAL_BPS,
            baseline_rtt_ms: Some(rtt_ms.max(1)),
            last_lost_packets: lost_packets,
            last_adjust: now,
        }
    }

    /// Updates the AIMD pacing rate from a fresh `(rtt_ms, lost_packets)` sample
    /// and returns the current byte-per-second ceiling.
    pub(super) fn observe(&mut self, rtt_ms: u32, lost_packets: u64, now: Instant) -> u64 {
        let rtt = rtt_ms.max(1);
        let baseline = match self.baseline_rtt_ms {
            Some(prev) => prev.min(rtt),
            None => rtt,
        };
        self.baseline_rtt_ms = Some(baseline);

        let new_losses = lost_packets.saturating_sub(self.last_lost_packets);
        let inflation = rtt.saturating_sub(baseline);
        let elapsed = now.saturating_duration_since(self.last_adjust);

        if new_losses > 0 || inflation >= SEVERE_RTT_INFLATION_MS {
            if elapsed >= SAMPLE_INTERVAL || new_losses > 0 {
                self.rate_bps = (self.rate_bps / 2).max(MIN_BPS);
                self.last_lost_packets = lost_packets;
                self.last_adjust = now;
            }
        } else if inflation >= EARLY_RTT_INFLATION_MS {
            if elapsed >= SAMPLE_INTERVAL {
                self.rate_bps = ((self.rate_bps * 4) / 5).max(MIN_BPS);
                self.last_lost_packets = lost_packets;
                self.last_adjust = now;
            }
        } else if inflation < CLEAR_RTT_INFLATION_MS && elapsed >= SAMPLE_INTERVAL {
            self.rate_bps = (self.rate_bps + STEP_UP_BPS).min(MAX_BPS);
            self.last_lost_packets = lost_packets;
            self.last_adjust = now;
        }
        self.rate_bps
    }

    /// Paces a chunk of `bytes` using the live QUIC connection path stats.
    pub(super) async fn pace(&mut self, bytes: usize, conn: &Connection) {
        let path = conn.stats().path;
        let rtt_ms = path.rtt.as_millis() as u32;
        let bps = self.observe(rtt_ms, path.lost_packets, Instant::now());
        tokio::time::sleep(Duration::from_secs_f64(bytes as f64 / bps as f64)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_lan_ramps_to_max_and_congestion_yields_immediately() {
        let t0 = Instant::now();
        let mut pacer = AdaptivePacer::with_initial(3, 0, t0);

        // Clean LAN (3ms RTT, 0 loss) ramps from 32 MiB/s to 64 MiB/s over 8 intervals.
        let mut now = t0;
        for _ in 0..10 {
            now += SAMPLE_INTERVAL;
            pacer.observe(3, 0, now);
        }
        assert_eq!(pacer.rate_bps, MAX_BPS);

        // Early RTT inflation (+10ms -> 13ms) trims gently by 20%.
        now += SAMPLE_INTERVAL;
        let trimmed = pacer.observe(13, 0, now);
        assert_eq!(trimmed, (MAX_BPS * 4) / 5);

        // Severe bufferbloat (+20ms -> 23ms) cuts rate in half immediately.
        now += SAMPLE_INTERVAL;
        let backed_off = pacer.observe(23, 0, now);
        assert_eq!(backed_off, trimmed / 2);

        // Repeated packet losses never drop below MIN_BPS (2 MiB/s floor).
        for loss in 1..=12 {
            now += SAMPLE_INTERVAL;
            pacer.observe(30, loss, now);
        }
        assert_eq!(pacer.rate_bps, MIN_BPS);

        // Once RTT returns to baseline with zero new loss, rate recovers smoothly.
        now += SAMPLE_INTERVAL;
        assert_eq!(pacer.observe(4, 12, now), MIN_BPS + STEP_UP_BPS);
    }
}
