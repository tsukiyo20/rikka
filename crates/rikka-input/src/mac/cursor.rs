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

#[derive(Default)]
pub(crate) struct Cursor {
    hidden: bool,
    retry: Option<Instant>,
    failures: u32,
    trace: Option<(Exit, Instant)>,
    verify: Option<(Instant, u64)>,
}

impl Cursor {
    pub fn deadline(&self) -> Option<Instant> {
        self.retry.or(self.verify.map(|v| v.0))
    }

    fn due(&mut self, hide: bool, now: Instant) -> bool {
        if !hide {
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

    pub fn update(&mut self, hide: bool, now: Instant, stop: &StopHandle) {
        if hide == self.hidden && self.retry.is_none() && self.verify.is_none() {
            return;
        }
        if !self.due(hide, now) {
            if let Some((at, epoch)) = self.verify
                && now >= at
            {
                self.verify = None;
                if crate::verbose_diagnostics() {
                    // Legacy, global visibility is advisory only. It cannot establish
                    // ownership; a second hide based on this value could strand the cursor.
                    unsafe extern "C" {
                        fn CGCursorIsVisible() -> u32;
                    }
                    // SAFETY: CoreGraphics query with no arguments or retained data.
                    record(Trace::Visibility(epoch, unsafe {
                        CGCursorIsVisible() != 0
                    }));
                }
            }
            return;
        }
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
        } else if let Some((exit, woke)) = self.trace.take() {
            self.verify = Some((finished + Duration::from_millis(12), exit.epoch));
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
}
