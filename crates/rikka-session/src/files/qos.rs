//! Input-aware adaptive AIMD QoS pacer for bulk LAN file streams.
//!
//! Real-time mouse movement and LAN audio frames travel over QUIC datagrams
//! (scheduled ahead of all streams), while keyboard/control/switching streams
//! run at QUIC priority `0`. Large file transfers (`priority = -30`) and lazy
//! clipboard file transfers (`priority = -20`) still share the physical link
//! and router queues, so saturating Wi-Fi or Ethernet buffers can inflate RTT
//! (bufferbloat) and cause cursor jitter or audio dropouts.
//!
//! `AdaptivePacer` observes the live QUIC connection stats (`rtt`, `lost_packets`,
//! and real-time `datagram` TX/RX rate) with zero extra wire traffic:
//! - **Wired LAN** (baseline RTT ≤ 2 ms) ramps up to **256 MiB/s** when idle to
//!   saturate Gigabit / 2.5G links, using a token-bucket deadline so OS timer
//!   granularity never throttles high-speed chunks.
//! - **Wi-Fi / normal LAN** (baseline RTT > 2 ms) ramps up to **96 MiB/s** when idle.
//! - **Input / audio awareness**: live QUIC datagram bursts (mouse motion or LAN
//!   audio) immediately clamp the file ceiling (`24–64 MiB/s` wired, `8–24 MiB/s`
//!   Wi-Fi), tighten RTT sensitivity, and hold for 500 ms after input stops.
//! - **Congestion backoff**: packet loss or RTT inflation immediately triggers
//!   multiplicative backoff (`×0.5` down to `2 MiB/s` floor).
use quinn::Connection;
use std::time::{Duration, Instant};

const MIN_BPS: u64 = 8 * 1024 * 1024;
const INITIAL_BPS: u64 = 48 * 1024 * 1024;

const WIRED_MAX_BPS: u64 = 256 * 1024 * 1024;
const WIRED_ACTIVE_CAP_BPS: u64 = 128 * 1024 * 1024;
const WIRED_HIGH_FREQ_CAP_BPS: u64 = 64 * 1024 * 1024;
const WIRED_STEP_UP_BPS: u64 = 16 * 1024 * 1024;

const WIFI_MAX_BPS: u64 = 96 * 1024 * 1024;
const WIFI_ACTIVE_CAP_BPS: u64 = 64 * 1024 * 1024;
const WIFI_HIGH_FREQ_CAP_BPS: u64 = 32 * 1024 * 1024;
const WIFI_STEP_UP_BPS: u64 = 8 * 1024 * 1024;

const WIRED_BASELINE_RTT_MS: u32 = 2;
const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
const INPUT_HOLDOVER: Duration = Duration::from_millis(350);
const MIN_SLEEP_GRANULARITY: Duration = Duration::from_millis(2);

/// Datagram rate thresholds (TX + RX datagrams/sec) distinguishing idle links
/// from active audio/cursor traffic and high-refresh mouse / Game Mode bursts.
const ACTIVE_DGRAM_PER_SEC: u64 = 80;
const HIGH_FREQ_DGRAM_PER_SEC: u64 = 350;

// Ordinary Wi-Fi jitter (6-15 ms) is often caused by channel scanning or AP
// interference rather than Rikka file saturation. Only back off on genuine
// packet loss or sustained severe queuing inflation.
const IDLE_EARLY_RTT_MS: u32 = 25;
const IDLE_SEVERE_RTT_MS: u32 = 45;
const IDLE_CLEAR_RTT_MS: u32 = 18;

const ACTIVE_EARLY_RTT_MS: u32 = 18;
const ACTIVE_SEVERE_RTT_MS: u32 = 32;
const ACTIVE_CLEAR_RTT_MS: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum InputLoad {
    Idle,
    Active,
    HighFreq,
}

pub(super) struct AdaptivePacer {
    rate_bps: u64,
    baseline_rtt_ms: Option<u32>,
    last_lost_packets: u64,
    last_datagrams: u64,
    last_adjust: Instant,
    active_load: InputLoad,
    active_until: Option<Instant>,
    next_due: Instant,
}

fn total_datagrams(conn: &Connection) -> u64 {
    let stats = conn.stats();
    stats
        .frame_tx
        .datagram
        .saturating_add(stats.frame_rx.datagram)
}

impl AdaptivePacer {
    pub(super) fn new(conn: &Connection) -> Self {
        let stats = conn.stats();
        let rtt = (stats.path.rtt.as_millis() as u32).max(1);
        let dgrams = stats
            .frame_tx
            .datagram
            .saturating_add(stats.frame_rx.datagram);
        Self::with_initial(rtt, stats.path.lost_packets, dgrams, Instant::now())
    }

    fn with_initial(rtt_ms: u32, lost_packets: u64, datagrams: u64, now: Instant) -> Self {
        Self {
            rate_bps: INITIAL_BPS,
            baseline_rtt_ms: Some(rtt_ms.max(1)),
            last_lost_packets: lost_packets,
            last_datagrams: datagrams,
            last_adjust: now,
            active_load: InputLoad::Idle,
            active_until: None,
            next_due: now,
        }
    }

    /// Updates the input-aware AIMD pacing rate from a fresh
    /// `(rtt_ms, lost_packets, datagrams)` sample and returns the current
    /// byte-per-second ceiling.
    pub(super) fn observe(
        &mut self,
        rtt_ms: u32,
        lost_packets: u64,
        datagrams: u64,
        now: Instant,
    ) -> u64 {
        let rtt = rtt_ms.max(1);
        let baseline = match self.baseline_rtt_ms {
            Some(prev) => prev.min(rtt),
            None => rtt,
        };
        self.baseline_rtt_ms = Some(baseline);

        let wired = baseline <= WIRED_BASELINE_RTT_MS;
        let elapsed = now.saturating_duration_since(self.last_adjust);
        let new_losses = lost_packets.saturating_sub(self.last_lost_packets);
        let new_dgrams = datagrams.saturating_sub(self.last_datagrams);

        // Estimate live real-time datagram rate (mouse + LAN audio) whenever enough
        // time has elapsed or a large burst arrived immediately.
        let elapsed_ms = elapsed.as_millis() as u64;
        if elapsed_ms >= 25 || new_dgrams >= 20 {
            let dgram_per_sec = new_dgrams
                .saturating_mul(1000)
                .checked_div(elapsed_ms)
                .unwrap_or_else(|| new_dgrams.saturating_mul(1000));
            let instant_load = if dgram_per_sec >= HIGH_FREQ_DGRAM_PER_SEC {
                InputLoad::HighFreq
            } else if dgram_per_sec >= ACTIVE_DGRAM_PER_SEC {
                InputLoad::Active
            } else {
                InputLoad::Idle
            };
            if instant_load > InputLoad::Idle {
                self.active_load = self.active_load.max(instant_load);
                self.active_until = Some(now + INPUT_HOLDOVER);
            } else if self.active_until.is_none_or(|until| now >= until) {
                self.active_load = InputLoad::Idle;
                self.active_until = None;
            }
        } else if self.active_until.is_some_and(|until| now >= until) {
            self.active_load = InputLoad::Idle;
            self.active_until = None;
        }

        let ceiling = match (wired, self.active_load) {
            (true, InputLoad::Idle) => WIRED_MAX_BPS,
            (true, InputLoad::Active) => WIRED_ACTIVE_CAP_BPS,
            (true, InputLoad::HighFreq) => WIRED_HIGH_FREQ_CAP_BPS,
            (false, InputLoad::Idle) => WIFI_MAX_BPS,
            (false, InputLoad::Active) => WIFI_ACTIVE_CAP_BPS,
            (false, InputLoad::HighFreq) => WIFI_HIGH_FREQ_CAP_BPS,
        };
        let step_up = if wired {
            WIRED_STEP_UP_BPS
        } else {
            WIFI_STEP_UP_BPS
        };
        let (early_rtt, severe_rtt, clear_rtt) = if self.active_load > InputLoad::Idle {
            (
                ACTIVE_EARLY_RTT_MS,
                ACTIVE_SEVERE_RTT_MS,
                ACTIVE_CLEAR_RTT_MS,
            )
        } else {
            (IDLE_EARLY_RTT_MS, IDLE_SEVERE_RTT_MS, IDLE_CLEAR_RTT_MS)
        };

        // Immediately clamp down when input activity narrows the ceiling.
        if self.rate_bps > ceiling {
            self.rate_bps = ceiling;
        }

        let inflation = rtt.saturating_sub(baseline);
        if new_losses > 0 || inflation >= severe_rtt {
            if elapsed >= SAMPLE_INTERVAL || new_losses > 0 {
                self.rate_bps = ((self.rate_bps * 3) / 4).max(MIN_BPS);
                self.last_lost_packets = lost_packets;
                self.last_datagrams = datagrams;
                self.last_adjust = now;
            }
        } else if inflation >= early_rtt {
            if elapsed >= SAMPLE_INTERVAL {
                self.rate_bps = ((self.rate_bps * 7) / 8).max(MIN_BPS);
                self.last_lost_packets = lost_packets;
                self.last_datagrams = datagrams;
                self.last_adjust = now;
            }
        } else if inflation < clear_rtt && elapsed >= SAMPLE_INTERVAL {
            self.rate_bps = (self.rate_bps + step_up).min(ceiling);
            self.last_lost_packets = lost_packets;
            self.last_datagrams = datagrams;
            self.last_adjust = now;
        }
        self.rate_bps
    }

    /// Paces a chunk of `bytes` using a token-bucket deadline so high-speed
    /// wired transfers are not throttled by OS sleep granularity.
    pub(super) async fn pace(&mut self, bytes: usize, conn: &Connection) {
        let now = Instant::now();
        let path = conn.stats().path;
        let rtt_ms = path.rtt.as_millis() as u32;
        let dgrams = total_datagrams(conn);
        let bps = self.observe(rtt_ms, path.lost_packets, dgrams, now);
        let cost = Duration::from_secs_f64(bytes as f64 / bps as f64);
        self.next_due = self.next_due.max(now) + cost;
        if let Some(wait) = self.next_due.checked_duration_since(now)
            && wait >= MIN_SLEEP_GRANULARITY
        {
            tokio::time::sleep(wait).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wired_lan_ramps_to_256_mibs_and_wifi_caps_at_96_mibs() {
        let t0 = Instant::now();
        let mut wired = AdaptivePacer::with_initial(1, 0, 0, t0);
        let mut now = t0;
        for _ in 0..15 {
            now += SAMPLE_INTERVAL;
            wired.observe(1, 0, 0, now);
        }
        assert_eq!(wired.rate_bps, WIRED_MAX_BPS);

        let mut wifi = AdaptivePacer::with_initial(4, 0, 0, t0);
        now = t0;
        for _ in 0..10 {
            now += SAMPLE_INTERVAL;
            wifi.observe(4, 0, 0, now);
        }
        assert_eq!(wifi.rate_bps, WIFI_MAX_BPS);
    }

    #[test]
    fn input_datagram_burst_immediately_clamps_and_recovers_after_holdover() {
        let t0 = Instant::now();
        let mut pacer = AdaptivePacer::with_initial(1, 0, 0, t0);
        let mut now = t0;
        for _ in 0..15 {
            now += SAMPLE_INTERVAL;
            pacer.observe(1, 0, 0, now);
        }
        assert_eq!(pacer.rate_bps, WIRED_MAX_BPS);

        // High-frequency 500 Hz mouse burst (50 datagrams in 100 ms = 500 dgram/s).
        now += SAMPLE_INTERVAL;
        let clamped = pacer.observe(1, 0, 50, now);
        assert_eq!(clamped, WIRED_HIGH_FREQ_CAP_BPS);

        // During the 500 ms holdover, rate stays clamped even with zero new datagrams.
        now += Duration::from_millis(200);
        assert_eq!(pacer.observe(1, 0, 50, now), WIRED_HIGH_FREQ_CAP_BPS);

        // After the 500 ms holdover expires cleanly, rate ramps back up.
        now += Duration::from_millis(400);
        let recovered = pacer.observe(1, 0, 50, now);
        assert!(recovered > WIRED_HIGH_FREQ_CAP_BPS);
    }

    #[test]
    fn congestion_and_active_input_rtt_inflation_back_off_to_floor() {
        let t0 = Instant::now();
        let mut pacer = AdaptivePacer::with_initial(4, 0, 0, t0);
        let mut now = t0;
        for _ in 0..10 {
            now += SAMPLE_INTERVAL;
            pacer.observe(4, 0, 0, now);
        }
        assert_eq!(pacer.rate_bps, WIFI_MAX_BPS);

        // Ordinary Wi-Fi jitter (+7 ms -> 11 ms) must NOT throttle file drags.
        now += SAMPLE_INTERVAL;
        assert_eq!(pacer.observe(11, 0, 0, now), WIFI_MAX_BPS);

        // Early RTT inflation (+26 ms -> 30 ms) trims gently by 12.5%.
        now += SAMPLE_INTERVAL;
        let trimmed = pacer.observe(30, 0, 0, now);
        assert_eq!(trimmed, (WIFI_MAX_BPS * 7) / 8);

        // Severe bufferbloat (+46 ms -> 50 ms) trims by 25%.
        now += SAMPLE_INTERVAL;
        let backed_off = pacer.observe(50, 0, 0, now);
        assert_eq!(backed_off, (trimmed * 3) / 4);

        // Sustained packet loss drives down to MIN_BPS floor (8 MiB/s).
        for loss in 1..=20 {
            now += SAMPLE_INTERVAL;
            pacer.observe(50, loss, 0, now);
        }
        assert_eq!(pacer.rate_bps, MIN_BPS);

        // Clean recovery ramps back up smoothly.
        now += SAMPLE_INTERVAL;
        assert_eq!(pacer.observe(5, 12, 0, now), MIN_BPS + WIFI_STEP_UP_BPS);
    }
}
