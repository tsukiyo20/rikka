//! Opt-in EXIT diagnostics. All durations are measured on one host. Never wait
//! for log I/O, a peer acknowledgement or a diagnostic queue on the hook thread.
use std::{
    sync::{
        RwLock,
        mpsc::{SyncSender, sync_channel},
    },
    time::Instant,
};

#[derive(Debug)]
pub(crate) enum Event {
    Queued(u64, Instant, SenderMotion),
    Written(u64, Instant, Instant, u64),
    Received(u64, Instant, Instant, bool),
    #[cfg(target_os = "macos")]
    Hidden {
        epoch: u64,
        received: Instant,
        published: Instant,
        woke: Instant,
        started: Instant,
        finished: Instant,
        retries: u32,
    },
    #[cfg(target_os = "macos")]
    Edge(EdgeSample),
    #[cfg(target_os = "macos")]
    Visibility {
        epoch: u64,
        visible: bool,
        elapsed: std::time::Duration,
        position: Option<(f64, f64)>,
    },
    #[cfg(target_os = "macos")]
    Error(bool, i32, u32),
}

// Source sequence numbers count samples, not datagrams. Rate limiting and
// the synthetic edge sample on EXIT can advance them without a lost packet.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct SenderMotion {
    pub exit_seq: u64,
    pub last_move: Option<(u64, Instant)>,
    pub last_absolute: Option<Instant>,
    pub pending: bool,
    pub edge_sent: bool,
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
pub(crate) struct EdgeSample {
    pub epoch: u64,
    pub exit_seq: u64,
    pub last: Option<(u64, Instant)>,
    pub received: Instant,
    pub injected: (f64, f64),
    pub actual: Option<(f64, f64)>,
    pub target: (f64, f64),
    pub probe_us: u64,
    pub warp: Option<(bool, u64)>,
    pub game: bool,
    pub dragging: bool,
}

#[cfg(target_os = "macos")]
impl EdgeSample {
    fn gap(&self) -> (f64, f64) {
        (
            self.target.0 - self.injected.0,
            self.target.1 - self.injected.1,
        )
    }

    fn sequence_gap(&self) -> Option<u64> {
        self.last
            .and_then(|(seq, _)| self.exit_seq.checked_sub(seq))
    }
}

static TX: RwLock<Option<SyncSender<Event>>> = RwLock::new(None);

pub(crate) fn configure(enabled: bool) {
    let Ok(mut sender) = TX.write() else { return };
    if !enabled {
        // Dropping the last sender lets the worker drain and exit without
        // joining it on the UI thread.
        *sender = None;
    } else if sender.is_none() {
        let (tx, rx) = sync_channel(128);
        match std::thread::Builder::new()
            .name("rikka-handoff-log".into())
            .spawn(move || {
                let mut stats = Stats::default();
                for event in rx {
                    stats.record(event);
                }
            }) {
            Ok(_) => *sender = Some(tx),
            Err(err) => tracing::warn!(%err,"could not start handoff diagnostics"),
        }
    }
}

pub(crate) fn record(event: Event) {
    if let Ok(sender) = TX.try_read()
        && let Some(tx) = sender.as_ref()
    {
        let _ = tx.try_send(event);
    }
}

#[derive(Default)]
struct Stats {
    // A capture epoch is process-unique. Bound outstanding entries even when
    // a session ends or diagnostic samples are dropped under pressure.
    queued: std::collections::VecDeque<(u64, Instant)>,
    send: Window,
    #[cfg(target_os = "macos")]
    hide: Window,
}
#[derive(Default)]
struct Window(std::collections::VecDeque<u64>);
impl Window {
    fn push(&mut self, us: u64) -> [u64; 3] {
        if self.0.len() == 128 {
            self.0.pop_front();
        }
        self.0.push_back(us);
        let mut sorted = [0; 128];
        let n = self.0.len();
        for (dst, v) in sorted.iter_mut().zip(&self.0) {
            *dst = *v;
        }
        sorted[..n].sort_unstable();
        [50, 95, 99].map(|p| sorted[(n * p).div_ceil(100) - 1])
    }
}
fn us(start: Instant, end: Instant) -> u64 {
    end.saturating_duration_since(start).as_micros() as u64
}
impl Stats {
    fn record(&mut self, event: Event) {
        use Event::*;
        match event {
            Queued(epoch, t, motion) => {
                tracing::info!(
                    epoch,
                    exit_seq = motion.exit_seq,
                    last_move_seq = ?motion.last_move.map(|(seq,_)| seq),
                    last_move_age_us = ?motion.last_move.map(|(_,sent)| us(sent,t)),
                    last_absolute_age_us = ?motion.last_absolute.map(|at| us(at,t)),
                    pending_move = motion.pending,
                    edge_move_sent = motion.edge_sent,
                    "EXIT source motion"
                );
                if self.queued.len() == 128 {
                    self.queued.pop_front();
                }
                self.queued.push_back((epoch, t));
            }
            Written(epoch, start, end, rtt_us) => {
                let queued = self
                    .queued
                    .iter()
                    .position(|(id, _)| *id == epoch)
                    .and_then(|i| self.queued.remove(i));
                let queue_us = queued.map(|(_, t)| us(t, start));
                let percentiles = queued.map(|(_, t)| self.send.push(us(t, end)));
                tracing::info!(
                    epoch,
                    ?queue_us,
                    write_us = us(start, end),
                    rtt_us,
                    ?percentiles,
                    "EXIT stream write (local enqueue to write p50/p95/p99 us)"
                );
            }
            Received(epoch, start, end, parked) => {
                tracing::info!(epoch, parked, cleanup_us = us(start, end), "EXIT received");
            }
            #[cfg(target_os = "macos")]
            Hidden {
                epoch,
                received,
                published,
                woke,
                started,
                finished,
                retries,
            } => {
                let total_us = us(received, finished);
                let percentiles = self.hide.push(total_us);
                tracing::info!(
                    epoch,
                    total_us,
                    cleanup_us = us(received, published),
                    wake_us = us(published, woke),
                    prepare_us = us(woke, started),
                    hide_us = us(started, finished),
                    retries,
                    ?percentiles,
                    "EXIT macOS hide completed (receive to hide p50/p95/p99 us)"
                );
            }
            #[cfg(target_os = "macos")]
            Edge(sample) => {
                let (gap_x, gap_y) = sample.gap();
                tracing::info!(
                    epoch = sample.epoch,
                    exit_seq = sample.exit_seq,
                    last_motion_seq = ?sample.last.map(|(seq,_)| seq),
                    motion_sequence_gap = ?sample.sequence_gap(),
                    last_motion_age_us = ?sample.last.map(|(_,t)| us(t,sample.received)),
                    last_injected_position = ?sample.injected,
                    actual_cursor_position = ?sample.actual,
                    exit_position = ?sample.target,
                    gap_x, gap_y,
                    gap = gap_x.abs().max(gap_y.abs()),
                    probe_us = sample.probe_us,
                    success = ?sample.warp.map(|(ok,_)|ok),
                    warp_us = ?sample.warp.map(|(_,elapsed)|elapsed),
                    game = sample.game,
                    dragging = sample.dragging,
                    "EXIT macOS edge correction"
                )
            }
            #[cfg(target_os = "macos")]
            Visibility {
                epoch,
                visible,
                elapsed,
                position,
            } => {
                tracing::info!(
                    epoch,
                    visible,
                    elapsed_us = elapsed.as_micros() as u64,
                    ?position,
                    "EXIT macOS cursor visibility hint"
                )
            }
            #[cfg(target_os = "macos")]
            Error(hide, code, attempt) => {
                tracing::warn!(hide, code, attempt, "macOS cursor transition failed")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn edge_metrics_use_local_coordinates_and_do_not_infer_packet_loss() {
        let now = Instant::now();
        let mut sample = EdgeSample {
            epoch: 155,
            exit_seq: 101,
            last: Some((98, now)),
            received: now + std::time::Duration::from_micros(1234),
            injected: (-27., 600.),
            actual: None,
            target: (-1., 597.),
            probe_us: 12,
            warp: None,
            game: false,
            dragging: false,
        };
        assert_eq!(sample.gap(), (26., -3.));
        assert_eq!(sample.sequence_gap(), Some(3));
        assert_eq!(us(sample.last.unwrap().1, sample.received), 1234);
        sample.last = Some((101, now));
        assert_eq!(sample.sequence_gap(), Some(0));
        sample.last = None;
        assert_eq!(sample.sequence_gap(), None);
        Stats::default().record(Event::Edge(sample));
    }

    #[test]
    fn dropped_samples_do_not_mix_epochs_or_grow_without_bound() {
        let mut stats = Stats::default();
        let t = Instant::now();
        for i in 0..150 {
            stats.record(Event::Queued(i, t, SenderMotion::default()));
        }
        assert_eq!(stats.queued.len(), 128);
        stats.record(Event::Written(0, t, t, 0));
        assert!(stats.send.0.is_empty());
        let end = t + std::time::Duration::from_micros(18);
        stats.record(Event::Written(148, t, end, 0));
        stats.record(Event::Written(148, t, end, 0));
        assert_eq!(stats.send.0, [18]);
    }
    #[test]
    fn rolling_nearest_rank_expires_old_spikes() {
        let mut window = Window::default();
        assert_eq!(window.push(999), [999; 3]);
        for i in 1..128 {
            window.push(i);
        }
        assert_eq!(window.push(128), [64, 122, 127]);
    }
}
