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
    Queued(u64, Instant),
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
    Edge(u64, u32, bool, u64),
    #[cfg(target_os = "macos")]
    Visibility(u64, bool),
    #[cfg(target_os = "macos")]
    Error(bool, i32, u32),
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
            Queued(epoch, t) => {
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
            Edge(epoch, gap, success, warp_us) => {
                tracing::info!(epoch, gap, success, warp_us, "EXIT macOS edge correction")
            }
            #[cfg(target_os = "macos")]
            Visibility(epoch, visible) => {
                tracing::info!(epoch, visible, "EXIT macOS cursor visibility hint")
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
    #[test]
    fn dropped_samples_do_not_mix_epochs_or_grow_without_bound() {
        let mut stats = Stats::default();
        let t = Instant::now();
        for i in 0..150 {
            stats.record(Event::Queued(i, t));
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
