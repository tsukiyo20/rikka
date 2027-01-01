//! Cursor ownership stays on the event tap thread. Each successful hide
//! increments WindowServer's hide count and must be balanced exactly once.
use super::*;
use crate::handoff::{Event as Trace, record};

#[derive(Clone, Copy)]
pub(crate) struct Exit {
    pub epoch: u64,
    pub received: Instant,
    pub published: Instant,
}

// Diagnostics are bounded, relative to hide completion and advisory only.
const CHECK_MS: [u64; 4] = [12, 100, 500, 1000];

struct Probe {
    epoch: u64,
    hidden_at: Instant,
    index: usize,
}

impl Probe {
    fn deadline(&self) -> Instant {
        self.hidden_at + Duration::from_millis(CHECK_MS[self.index])
    }

    fn advance(mut self, now: Instant) -> Option<Self> {
        self.index += 1;
        while self.index < CHECK_MS.len() && self.deadline() <= now {
            self.index += 1;
        }
        (self.index < CHECK_MS.len()).then_some(self)
    }
}

#[derive(Default)]
pub(crate) struct Cursor {
    hidden: bool,
    retry: Option<Instant>,
    settle: Option<Instant>,
    failures: u32,
    trace: Option<(Exit, Instant)>,
    verify: Option<Probe>,
}

impl Cursor {
    pub fn deadline(&self) -> Option<Instant> {
        [
            self.retry,
            self.settle,
            self.verify.as_ref().map(Probe::deadline),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn due(&mut self, hide: bool, now: Instant) -> bool {
        if !hide {
            self.settle = None;
            self.verify = None;
            self.trace = None;
        }
        if self.hidden == hide {
            self.retry = None;
            self.failures = 0;
            return false;
        }
        self.retry.is_none_or(|deadline| now >= deadline)
    }

    fn complete(&mut self, hide: bool, code: i32, now: Instant) {
        if code == 0 {
            self.hidden = hide;
            self.failures = 0;
            self.retry = None;
        } else {
            self.failures = self.failures.saturating_add(1);
            // Rapid recovery for transient errors, capped for persistent permission failures.
            let ms = match self.failures {
                1 => 2,
                2 => 4,
                3 => 8,
                4 => 16,
                5 => 32,
                _ => 500,
            };
            self.retry = Some(now + Duration::from_millis(ms));
        }
    }

    pub fn update(&mut self, hide: bool, remote: bool, now: Instant, stop: &StopHandle) {
        // Only the tap thread changes remote. The network can change parking
        // or stop the session while CoreGraphics is servicing our request.
        self.reconcile(
            hide,
            now,
            || !stop.is_stopped() && (remote || stop.focus.parked_by(stop)),
            |cursor, target| cursor.apply(target, now, stop),
        );
        if self.hidden && hide && self.settle.is_some_and(|deadline| now >= deadline) {
            self.settle = None;
            if !stop.is_stopped() && stop.focus.parked_by(stop) {
                let target = stop.exit_target.try_lock().ok().and_then(|mut s| s.take());
                if let Some((tx, ty)) = target
                    && super::inject::cursor_snapshot() != Some((tx, ty))
                {
                    let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(tx, ty));
                    super::capture::allow_background_cursor();
                    // SAFETY: `self.hidden` is true, so pairing one show with one hide
                    // preserves our owned hide count while forcing WindowServer to
                    // re-hide the cursor plane if a late-draining CGEventPost woke it.
                    let show_code = unsafe { CGDisplayShowCursor(0) };
                    if show_code == 0 {
                        self.hidden = false;
                        // SAFETY: Balances the `CGDisplayShowCursor(0)` call above.
                        let hide_code = unsafe { CGDisplayHideCursor(0) };
                        self.complete(true, hide_code, Instant::now());
                    }
                }
            }
        }
    }

    pub fn release(&mut self, now: Instant, stop: &StopHandle) {
        if self.due(false, now) {
            self.apply(false, now, stop);
        }
    }

    fn reconcile(
        &mut self,
        hide: bool,
        now: Instant,
        mut desired: impl FnMut() -> bool,
        mut apply: impl FnMut(&mut Self, bool),
    ) {
        if hide == self.hidden && self.retry.is_none() && self.verify.is_none() {
            return;
        }
        if !self.due(hide, now) {
            if self.verify.as_ref().is_some_and(|p| now >= p.deadline())
                && let Some(probe) = self.verify.take()
                && crate::verbose_diagnostics()
                && desired()
            {
                // Legacy, global visibility is advisory only. It cannot establish
                // ownership; a second hide based on this value could strand the cursor.
                unsafe extern "C" {
                    fn CGCursorIsVisible() -> u32;
                }
                // SAFETY: CoreGraphics query with no arguments or retained data.
                let visible = unsafe { CGCursorIsVisible() != 0 };
                record(Trace::Visibility {
                    epoch: probe.epoch,
                    visible,
                    elapsed: now.saturating_duration_since(probe.hidden_at),
                    position: super::inject::cursor_snapshot(),
                });
                self.verify = probe.advance(now);
            }
            return;
        }
        apply(self, hide);
        if self.hidden != hide {
            return; // Failed. Keep the existing backoff.
        }
        let latest = desired();
        if latest != hide && self.due(latest, Instant::now()) {
            apply(self, latest);
            // Yield to input even if ownership flipped again. Reconcile on
            // the next turn without waiting for the normal health check.
            if self.hidden == latest && desired() != latest {
                self.retry = Some(Instant::now());
            }
        }
    }

    fn apply(&mut self, hide: bool, now: Instant, stop: &StopHandle) {
        if hide && self.failures == 0 && crate::verbose_diagnostics() && stop.focus.parked_by(stop)
        {
            self.trace = stop
                .exit_trace
                .try_lock()
                .ok()
                .and_then(|mut slot| slot.take())
                .map(|e| (e, now));
        }
        super::capture::allow_background_cursor();
        let started = Instant::now();
        // SAFETY: the display parameter is ignored. Never increment an owned hide.
        let code = unsafe {
            if hide {
                CGDisplayHideCursor(0)
            } else {
                CGDisplayShowCursor(0)
            }
        };
        let finished = Instant::now();
        let retries = self.failures;
        self.complete(hide, code, finished);
        if code != 0 {
            if self.failures.is_power_of_two() && crate::verbose_diagnostics() {
                record(Trace::Error(hide, code, self.failures));
            }
        } else if !hide {
            let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
        } else {
            if stop.focus.parked_by(stop) {
                self.settle = Some(finished + Duration::from_millis(12));
            }
            if let Some((exit, woke)) = self.trace.take() {
                self.verify = Some(Probe {
                    hidden_at: finished,
                    epoch: exit.epoch,
                    index: 0,
                });
                record(Trace::Hidden {
                    epoch: exit.epoch,
                    received: exit.received,
                    published: exit.published,
                    woke,
                    started,
                    finished,
                    retries,
                });
            }
        }
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        // Capture::restore normally balanced the hide. The loop cannot service
        // another retry after shutdown, so handle a failed final show here.
        if self.hidden {
            // SAFETY: only release our own outstanding hide.
            let code = unsafe { CGDisplayShowCursor(0) };
            if code != 0 {
                tracing::warn!(code, "could not release macOS cursor on shutdown");
            } else {
                let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visibility_probes_skip_missed_deadlines_and_cancel_on_return() {
        let t = Instant::now();
        let probe = Probe {
            epoch: 70,
            hidden_at: t,
            index: 0,
        };
        assert_eq!(probe.deadline(), t + Duration::from_millis(12));
        let probe = probe.advance(t + Duration::from_millis(400)).unwrap();
        assert_eq!(probe.deadline(), t + Duration::from_millis(500));
        assert!(probe.advance(t + Duration::from_secs(1)).is_none());
        let mut c = simulated(true);
        c.verify = Some(Probe {
            epoch: 70,
            hidden_at: t,
            index: 0,
        });
        assert!(c.due(false, t));
        assert!(c.deadline().is_none());
    }

    #[test]
    fn failures_back_off_without_counting_an_extra_hide() {
        let mut c = Cursor::default();
        let mut t = Instant::now();
        for delay in [2, 4, 8, 16, 32, 500, 500] {
            assert!(c.due(true, t));
            c.complete(true, 1, t);
            assert!(!c.due(true, t + Duration::from_millis(1)));
            t += Duration::from_millis(delay);
            assert_eq!(c.deadline(), Some(t));
        }
        assert!(c.due(true, t));
        c.complete(true, 0, t);
        assert!(!c.due(true, t));
        assert!(c.deadline().is_none());
        assert!(c.due(false, t));
        c.complete(false, 0, t);
        assert!(!c.due(false, t));
    }
    #[test]
    fn reversal_cancels_stale_hide_and_show_retries() {
        let mut c = Cursor::default();
        let t = Instant::now();
        c.complete(true, 1, t);
        assert!(!c.due(false, t));
        assert!(c.deadline().is_none());
        assert!(c.due(true, t));
        c.complete(true, 0, t);
        c.complete(false, 1, t);
        assert!(!c.due(false, t));
        assert!(!c.due(true, t));
        assert!(c.deadline().is_none());
        assert!(c.due(false, t));
        c.complete(false, 0, t);
    }

    // Never call the real WindowServer from a simulated cursor's destructor.
    fn simulated(hidden: bool) -> std::mem::ManuallyDrop<Cursor> {
        let mut cursor = std::mem::ManuallyDrop::new(Cursor::default());
        cursor.hidden = hidden;
        cursor
    }

    #[test]
    fn stable_motion_skips_both_recheck_and_system_calls() {
        let mut c = simulated(false);
        let t = Instant::now();
        let mut reads = 0;
        let mut calls = 0;
        for target in [true, false] {
            for _ in 0..8000 {
                c.reconcile(
                    target,
                    t,
                    || {
                        reads += 1;
                        target
                    },
                    |c, h| {
                        calls += 1;
                        c.complete(h, 0, t);
                    },
                );
            }
        }
        assert_eq!((reads, calls), (2, 2));
    }

    #[test]
    fn reversals_during_hide_or_show_are_balanced_immediately() {
        for initial in [true, false] {
            let mut c = simulated(initial);
            let t = Instant::now();
            let mut calls = vec![];
            c.reconcile(
                !initial,
                t,
                || initial,
                |c, h| {
                    calls.push(h);
                    c.complete(h, 0, t);
                },
            );
            assert_eq!(calls, [!initial, initial]);
            assert_eq!(c.hidden, initial);
            assert!(c.deadline().is_none());
        }
    }

    #[test]
    fn failed_compensation_retries_only_the_outstanding_transition() {
        for initial in [true, false] {
            let mut c = simulated(initial);
            let t = Instant::now();
            c.reconcile(
                !initial,
                t,
                || initial,
                |c, h| c.complete(h, i32::from(h == initial), t),
            );
            assert_eq!(c.hidden, !initial);
            assert_eq!(c.deadline(), Some(t + Duration::from_millis(2)));
            c.reconcile(initial, t, || panic!(), |_, _| panic!());
            let later = t + Duration::from_millis(2);
            c.reconcile(
                initial,
                later,
                || initial,
                |c, h| {
                    assert_eq!(h, initial);
                    c.complete(h, 0, later);
                },
            );
            assert_eq!(c.hidden, initial);
            assert!(c.deadline().is_none());
        }
    }

    #[test]
    fn repeated_reversals_yield_after_one_correction_then_converge() {
        let mut c = simulated(false);
        let mut calls = vec![];
        for _ in 0..64 {
            let t = Instant::now();
            let mut targets = [false, true].into_iter();
            c.reconcile(
                true,
                t,
                || targets.next().unwrap(),
                |c, h| {
                    calls.push(h);
                    c.complete(h, 0, t);
                },
            );
            assert_eq!(calls, [true, false]);
            calls.clear();
            assert!(c.deadline().unwrap() <= Instant::now());
        }
        c.reconcile(
            true,
            Instant::now(),
            || true,
            |c, h| c.complete(h, 0, Instant::now()),
        );
        assert!(c.hidden);
        assert!(c.deadline().is_none());
    }

    #[test]
    fn settle_deadline_is_earliest_and_clears_on_reveal() {
        let mut c = simulated(true);
        let t = Instant::now();
        c.settle = Some(t + Duration::from_millis(12));
        c.verify = Some(Probe {
            epoch: 9,
            hidden_at: t,
            index: 1, // 100 ms
        });
        assert_eq!(c.deadline(), Some(t + Duration::from_millis(12)));
        assert!(c.due(false, t));
        assert!(c.settle.is_none());
        assert!(c.deadline().is_none());
    }
}
