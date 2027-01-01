//! Shared native capture state and ordered focus transitions.
use crate::{
    Result, StopHandle,
    protocol::*,
    routing::{Lease, Routes, Step},
};
use rikka_core::pointer::{Button, Source};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

pub(crate) struct Capture {
    pub(crate) dragging: bool,
    pub(crate) close_drop: Option<Instant>,
    pub(crate) native: bool,
    pub(crate) home: Option<(quinn::Connection, Sender<Frame>, StopHandle)>,
    #[cfg(windows)]
    pub(crate) cursor: crate::windows::cursor::Hider,
    #[cfg(windows)]
    pub(crate) anchor: (i32, i32),
    #[cfg(windows)]
    pub(crate) last_local: Option<(i32, i32)>,
    #[cfg(windows)]
    pub(crate) settle_until: Option<Instant>,
    #[cfg(windows)]
    pub(crate) defer_reveal_until: Option<Instant>,
    pub(crate) conn: quinn::Connection,
    pub(crate) out: Sender<Frame>,
    pub(crate) control: StopHandle,
    pub(crate) motion: crate::routing::Motion,
    pub(crate) routes: Routes,
    pub(crate) lease: Option<Lease>,
    pub(crate) back: (i32, i32),
    pub(crate) receiving: Arc<AtomicBool>,
    pub(crate) remote: bool,
    #[cfg(target_os = "macos")]
    pub(crate) detached: bool,
    #[cfg(target_os = "macos")]
    pub(crate) cursor: crate::mac::cursor::Cursor,
    #[cfg(target_os = "macos")]
    pub(crate) pinch_accum: f64,
    #[cfg(target_os = "macos")]
    pub(crate) last_swipe: Option<Instant>,
    pub(crate) failed: bool,
    pub(crate) captured: crate::keys::Captured,
    pub(crate) held: u8,
    pub(crate) epoch: u64,
    pub(crate) source: Source,
    pub(crate) relative: Relative,
    auto_game_active: bool,
    pub(crate) hz: u32,
    pub(crate) next: Instant,
    pub(crate) dirty: bool,
    trace: crate::handoff::SenderMotion,
    pub(crate) rest: Option<Instant>,
    pub(crate) edge_gate: EdgeGate,
    redundant: Option<(Frame, Instant)>,
}

#[derive(Default)]
pub(crate) struct EdgeGate {
    dwell: Option<(Instant, Instant)>,
    bump: crate::routing::Bump,
}
impl EdgeGate {
    pub fn reset(&mut self) {
        self.dwell = None;
        self.bump.clear();
    }
    #[inline]
    pub fn leave(&mut self, p: (i32, i32), blocked: bool) {
        self.dwell = None;
        self.bump.retreat(p, blocked);
    }
    pub fn allows(
        &mut self,
        control: &StopHandle,
        routes: &Routes,
        back: (i32, i32),
        entry: (i32, i32),
        held: impl FnOnce(crate::EdgeModifier) -> bool,
    ) -> bool {
        let modifier = crate::EdgeModifier::from_u8(control.edge_modifier.load(Ordering::Relaxed));
        if modifier != crate::EdgeModifier::None && !held(modifier) {
            self.reset();
            return false;
        }
        match control.edge_delay_ms.load(Ordering::Relaxed) {
            0 => {
                self.reset();
                true
            }
            StopHandle::DOUBLE_BUMP => {
                self.dwell = None;
                self.bump.hit(routes, back, entry, Instant::now())
            }
            delay => {
                self.bump.clear();
                dwell_elapsed(&mut self.dwell, Instant::now(), delay)
            }
        }
    }
}

fn dwell_elapsed(dwell: &mut Option<(Instant, Instant)>, now: Instant, delay_ms: u16) -> bool {
    const RESET_GAP: Duration = Duration::from_millis(350);
    let required = Duration::from_millis(u64::from(delay_ms));
    match *dwell {
        Some((first, last)) if now.saturating_duration_since(last) <= RESET_GAP => {
            if now.saturating_duration_since(first) >= required {
                *dwell = None;
                true
            } else {
                *dwell = Some((first, now));
                false
            }
        }
        _ => {
            *dwell = Some((now, now));
            false
        }
    }
}

// Keep the sampling phase across late callbacks. Restarting from `now`
// repeatedly skips a sample when the device polls at the requested rate.
// Discard excess lateness so a stall cannot trigger a catch-up burst.
fn motion_deadline(due: Instant, now: Instant, period: Duration) -> Instant {
    (due + period).max(now + (period - period / 4))
}

impl Capture {
    // The hook is event driven. Preserve fast polling for active deadlines
    // and as a fallback if the OS wake source could not be installed.
    pub(crate) fn poll_ms(&self, wakeable: bool) -> u32 {
        if self.redundant.is_some() {
            2
        } else if self.remote
            || self.dirty
            || self.dragging
            || self.control.remote_focus()
            || self.rest.is_some()
            || self.close_drop.is_some()
            || (!wakeable
                && self.control.handoff
                && (cfg!(target_os = "macos") || self.control.keyboard.load(Ordering::Acquire)))
        {
            10
        } else {
            500
        }
    }

    pub(crate) fn new(
        conn: quinn::Connection,
        out: Sender<Frame>,
        control: StopHandle,
        receiving: Arc<AtomicBool>,
        routes: Routes,
        hz: u32,
    ) -> Self {
        Self {
            conn,
            out,
            motion: Default::default(),
            routes,
            control,
            home: None,
            lease: None,
            back: (0, 0),
            receiving,
            dragging: false,
            close_drop: None,
            remote: false,
            native: false,
            #[cfg(windows)]
            cursor: Default::default(),
            #[cfg(windows)]
            anchor: (0, 0),
            #[cfg(windows)]
            last_local: None,
            #[cfg(windows)]
            settle_until: None,
            #[cfg(windows)]
            defer_reveal_until: None,
            #[cfg(target_os = "macos")]
            detached: false,
            #[cfg(target_os = "macos")]
            cursor: Default::default(),
            #[cfg(target_os = "macos")]
            pinch_accum: 0.0,
            #[cfg(target_os = "macos")]
            last_swipe: None,
            failed: false,
            captured: Default::default(),
            held: 0,
            epoch: 0,
            source: Source::default(),
            relative: Default::default(),
            auto_game_active: false,
            hz,
            next: Instant::now(),
            dirty: false,
            trace: Default::default(),
            rest: None,
            edge_gate: Default::default(),
            redundant: None,
        }
    }

    pub(crate) fn drag_at(&mut self, p: (i32, i32)) -> bool {
        if !self.control.drop_target.enabled.load(Ordering::Acquire) {
            return false;
        }
        self.close_drop = None;
        self.control.drag_point(Some(p));
        self.control.drop_target.hovered.load(Ordering::Acquire)
    }
    // Let the native source complete the original drop. No button press or
    // release is synthesized on the other computer.
    pub(crate) fn release_drag(&mut self) -> bool {
        if self.dragging
            || (!self.remote && self.control.drop_target.enabled.load(Ordering::Acquire))
        {
            self.close_drop = Some(Instant::now() + Duration::from_millis(350));
        }
        std::mem::take(&mut self.dragging)
    }
    fn frame(&self, kind: u8, value: i32) -> Frame {
        self.relative.frame(Frame {
            at: self.source.snapshot(),
            kind,
            value,
        })
    }

    pub(crate) fn key_monitor(&self) -> bool {
        self.key_active()
            || (self.control.handoff
                && self.receiving.load(Ordering::Acquire)
                && self.control.keyboard.load(Ordering::Acquire))
    }
    pub(crate) fn key_active(&self) -> bool {
        self.remote
            && !self.dragging
            && !self.failed
            && self.control.can_send()
            && self.control.keyboard.load(Ordering::Acquire)
    }
    pub(crate) fn ordered(&mut self, kind: u8, value: i32) -> Result<()> {
        if kind != EXIT && !self.control.can_send() {
            return Ok(());
        }
        if matches!(kind, KEY_DOWN | KEY_UP)
            && let Some(toggle) = self.captured.game_key(
                value,
                kind == KEY_DOWN,
                self.control.game.load(Ordering::Acquire) && self.held == 0,
            )
        {
            if toggle {
                self.set_game(!self.relative.active())?;
            }
            return Ok(());
        }
        if kind == REST && self.out.capacity() == 0 {
            return Ok(());
        }
        if matches!(kind, WHEEL | GESTURE) && self.out.capacity() == 0 {
            tracing::debug!("dropping excess scroll/gesture frame under channel backpressure");
            return Ok(());
        }
        if kind != REST
            && (self.relative.active() || matches!(kind, GAME | KEY_DOWN | KEY_UP))
            && (self.dirty || self.rest.is_some())
            && self.out.capacity() > 1
        {
            let _ = self.out.try_send(self.frame(REST, 0));
        }
        let frame = self.frame(kind, value);
        if matches!(kind, GAME | DOWN | UP | WHEEL | HWHEEL | KEY_DOWN | KEY_UP) {
            self.source
                .button(Button {
                    usage: match kind {
                        WHEEL => 3,
                        HWHEEL => 4,
                        _ => value as u16,
                    },
                    down: matches!(kind, DOWN | KEY_DOWN),
                })
                .ok_or("button overflow")?;
        }
        let pending = self.dirty;
        self.dirty = false;
        self.rest = None;
        if kind == EXIT && crate::verbose_diagnostics() {
            crate::handoff::record(crate::handoff::Event::Queued(
                frame.at.motion.epoch,
                Instant::now(),
                crate::handoff::SenderMotion {
                    exit_seq: frame.at.motion.seq,
                    pending,
                    ..self.trace
                },
            ));
        }
        self.out.try_send(frame)?;
        Ok(())
    }

    fn set_game(&mut self, enabled: bool) -> Result<()> {
        self.ordered(GAME, i32::from(enabled))?;
        self.relative.set(enabled, self.epoch);
        self.control.in_game.store(enabled, Ordering::Release);
        Ok(())
    }
    pub(crate) fn flush(&mut self, now: Instant) -> Result<()> {
        #[cfg(windows)]
        if !self.remote {
            self.idle_cursor(
                self.control.focus.parked_by(&self.control) && !self.control.is_stopped(),
            );
        }
        if self.close_drop.is_some_and(|t| now >= t) {
            self.close_drop = None;
            self.control.drag_point(None);
            #[cfg(any(windows, target_os = "macos"))]
            if self.remote && self.native {
                self.resume_anchor();
            }
        }
        if self.dragging
            && (!self.control.drop_target.enabled.load(Ordering::Acquire)
                || !self.control.drop_target.hovered.load(Ordering::Acquire))
        {
            self.ordered(EXIT, 0)?;
            self.restore();
            return Ok(());
        }
        if self.remote && self.control.is_stopped() {
            let _ = self.ordered(EXIT, 0);
            self.held = 0;
            self.restore();
            return Ok(());
        }
        if self.remote && !self.key_active() {
            for scan in self.captured.drain_pressed() {
                let _ = self.ordered(KEY_UP, scan);
            }
        }
        if self.relative.active()
            && (!self.control.game.load(Ordering::Acquire) || !self.key_active())
        {
            self.set_game(false)?;
            self.auto_game_active = false;
        } else if self.remote
            && self.control.game.load(Ordering::Acquire)
            && self.key_active()
            && self.held == 0
        {
            let want = self.control.auto_game.load(Ordering::Acquire);
            if want && !self.auto_game_active {
                self.auto_game_active = true;
                if !self.relative.active() {
                    self.set_game(true)?;
                }
            } else if !want && self.auto_game_active {
                self.auto_game_active = false;
                if self.relative.active() {
                    self.set_game(false)?;
                }
            }
        }
        if self.remote
            && (!self.control.can_send()
                || self.control.returning.swap(0, Ordering::AcqRel) == self.epoch
                || (self.held == 0 && self.control.preempt.swap(false, Ordering::AcqRel)))
        {
            self.ordered(EXIT, 0)?;
            self.held = 0;
            self.restore();
            return Ok(());
        }
        if self.remote && self.held == 0 {
            let current = self
                .control
                .routes
                .read()
                .map_err(|_| "routing unavailable")?;
            if let Some(routes) = current.as_ref().filter(|r| *r != &self.routes) {
                self.back = routes.visible_point(self.back);
                drop(current);
                self.ordered(EXIT, 0)?;
                self.dirty = false;
                self.rest = None;
                self.restore();
                return Ok(());
            }
        }
        if self.rest.is_some_and(|at| now >= at) {
            self.ordered(REST, 0)?;
        }
        if self.dirty && now >= self.next {
            self.redundant = None;
            self.send_motion(now)?;
            self.next = motion_deadline(self.next, now, self.control.period(self.hz));
        } else if !self.dirty
            && let Some((frame, due)) = self.redundant
            && now >= due
        {
            self.redundant = None;
            let _ = self.conn.send_datagram(frame.bytes().to_vec().into());
        }
        Ok(())
    }

    fn send_motion(&mut self, now: Instant) -> std::result::Result<(), quinn::SendDatagramError> {
        let frame = self.frame(MOVE, 0);
        self.conn.send_datagram(frame.bytes().to_vec().into())?;
        self.trace.last_move = (frame.kind == MOVE && crate::verbose_diagnostics())
            .then(|| (frame.at.motion.seq, Instant::now()));
        self.dirty = false;
        // Only schedule a single 2 ms redundant resend for idempotent absolute
        // `MOVE` frames on lossy/jittery links (never `REL_MOVE`).
        if frame.kind == MOVE && self.control.motion_redundancy.load(Ordering::Relaxed) {
            self.redundant = Some((frame, now + Duration::from_millis(2)));
        } else {
            self.redundant = None;
        }
        Ok(())
    }

    // Fold the rate-limited sample into the final edge position. This is
    // best-effort only: EXIT carries the same snapshot on the reliable stream.
    #[cfg(any(windows, test))]
    pub(crate) fn send_edge_move(&mut self) {
        if !self.dirty
            || self.dragging
            || self.held != 0
            || self.relative.active()
            || !self.control.can_send()
            || self.control.peer_drag.load(Ordering::Acquire)
        {
            return;
        }
        // Do not let an unavailable datagram lane suppress the reliable EXIT.
        self.trace.edge_sent = self.send_motion(Instant::now()).is_ok();
        self.redundant = None;
    }

    pub(crate) fn begin(&mut self, (x, y): (i32, i32)) -> Result<bool> {
        self.next = Instant::now();
        self.redundant = None;
        self.auto_game_active = false;
        // Keep epochs distinct across pause/resume on a reused datagram channel.
        static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.epoch = EPOCH.fetch_add(1, Ordering::Relaxed);
        self.source = Source::new(self.epoch);
        self.trace = Default::default();
        self.source.sample(x, y).ok_or("invalid entry")?;
        // The previous EXIT is already queued during a crossing. A revoked
        // grant or a full destination queue must not tear down the first link
        // or send an unmatched EXIT to a peer that never received ENTER.
        if !self.control.can_send() || self.out.try_send(self.frame(ENTER, 0)).is_err() {
            self.restore();
            return Ok(false);
        }
        self.remote = true;
        if self.dragging {
            self.control
                .drop_target
                .crossing
                .store(self.epoch, Ordering::Release);
            self.control.drop_changed.notify_one();
        }
        self.control.preempt.store(false, Ordering::Release);
        self.control.engaged.store(true, Ordering::Release);

        Ok(true)
    }

    // Keep the physical hook and its single focus lease on the originating
    // computer. Only the direct QUIC destination changes across remote seams.
    pub(crate) fn absolute(&mut self, dx: i32, dy: i32) -> Result<()> {
        let m = self.source.snapshot().motion;
        let at = (m.x as i32, m.y as i32);
        let delta = self.motion.scale(&self.routes, at, (dx, dy));
        let trace_at = crate::verbose_diagnostics().then(Instant::now);
        let peer_dragging_file = self.control.peer_drag.load(Ordering::Acquire);
        let held = if peer_dragging_file {
            // Remote edge drop target confirmed a real file drag; allow crossing
            // back to the local desktop while the physical mouse button stays held.
            false
        } else {
            self.held != 0 || (self.key_active() && self.captured.held())
        };
        match self.routes.step(at, delta, held) {
            Step::Return { back, edge } => {
                // A fast sample can overshoot the seam, and the previous MOVE
                // may still be rate-limited. Carry the final pixel on EXIT itself.
                if !self.dragging && self.held == 0 && edge != at {
                    self.source
                        .sample(edge.0 - at.0, edge.1 - at.1)
                        .ok_or("motion overflow")?;
                }
                #[cfg(windows)]
                self.send_edge_move();
                self.back = back;
                if peer_dragging_file && self.held != 0 {
                    self.held = 0;
                }
                self.ordered(EXIT, 0)?;
                self.restore();
            }
            Step::Move((x, y)) => {
                self.trace.last_absolute = trace_at;
                if !held
                    && !self.dragging
                    && (x - at.0, y - at.1) != delta
                    && self.control.returning.load(Ordering::Acquire) != self.epoch
                    && let Some(next) =
                        self.control
                            .focus
                            .crossing(&self.control, &self.routes, at, delta)
                    && let Some(out) = next.peer.out.upgrade()
                {
                    self.ordered(EXIT, 0)?;
                    self.held = 0;
                    self.control.engaged.store(false, Ordering::Release);
                    if self.home.is_none() {
                        self.home =
                            Some((self.conn.clone(), self.out.clone(), self.control.clone()));
                    }
                    self.control = next.peer.control.clone();
                    self.control.focus.set_owner(&self.control);
                    self.conn = next.peer.conn.clone();
                    self.out = out;
                    self.routes = next.routes;
                    self.motion = crate::routing::Motion::start(&self.routes, self.back);
                    self.captured = Default::default();
                    self.begin(next.entry)?;
                } else if (x, y) != at {
                    self.source
                        .sample(x - at.0, y - at.1)
                        .ok_or("motion overflow")?;
                    let now = Instant::now();
                    self.dirty = true;
                    self.rest = Some(now + Duration::from_millis(18));
                    self.flush(now)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn reset_target(&mut self) {
        if std::mem::take(&mut self.dragging) {
            self.control.drag_point(None);
        }
        self.dirty = false;
        self.rest = None;
        self.held = 0;
        self.auto_game_active = false;
        if let Some((conn, out, control)) = self.home.take() {
            self.conn = conn;
            self.out = out;
            self.control = control;
        }
        self.lease = None;
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // A failing hook must not leave another session holding keys.
        if self.remote && self.ordered(EXIT, 0).is_err() {
            self.control.stop();
        }
        #[cfg(target_os = "macos")]
        self.restore_on_shutdown();
        #[cfg(not(target_os = "macos"))]
        self.restore();
    }
}

#[cfg(test)]
mod pacing_tests {
    use super::*;

    #[test]
    fn matched_polling_preserves_phase_with_jitter() {
        for micros in [2000, 125] {
            let period = Duration::from_micros(micros);
            let start = Instant::now();
            let mut due = start;
            for i in 0..8000 {
                let tick = start + period * i;
                let now = if i % 2 == 0 { tick + period / 5 } else { tick };
                assert!(now >= due);
                due = motion_deadline(due, now, period);
                assert_eq!(due, tick + period);
            }
        }
    }

    #[test]
    fn high_rate_input_respects_cap_even_after_stalls() {
        for micros in [2000, 125] {
            let period = Duration::from_micros(micros);
            let start = Instant::now();
            let mut due = start;
            for gap in [0, 1, 90, 1_000_000] {
                let now = due + Duration::from_micros(gap);
                let next = motion_deadline(due, now, period);
                assert!(next >= due + period);
                assert!(next >= now + period - period / 4);
                assert!(next <= now + period);
                due = next;
            }
            let mut count = 0;
            let origin = due;
            for i in 0..16000 {
                let now = origin + period * i / 16;
                if now >= due {
                    count += 1;
                    due = motion_deadline(due, now, period);
                }
            }
            assert_eq!(count, 1000);
        }
    }

    #[test]
    fn live_mode_and_modifier_changes_discard_partial_gestures() {
        let mut gate = EdgeGate::default();
        let control = StopHandle::new();
        let panel = rikka_core::topology::Rect::new(0, 0, 200, 200);
        let routes = Routes {
            local: vec![panel],
            remote: vec![panel],
            offset: (200, 0),
            ..Default::default()
        };
        let hit =
            |g: &mut EdgeGate, held| g.allows(&control, &routes, (193, 90), (2, 90), |_| held);
        assert!(hit(&mut gate, false));
        control
            .edge_delay_ms
            .store(StopHandle::DOUBLE_BUMP, Ordering::Relaxed);
        assert!(!hit(&mut gate, true));
        gate.leave((160, 90), false);
        control
            .edge_modifier
            .store(crate::EdgeModifier::Ctrl.to_u8(), Ordering::Relaxed);
        assert!(!hit(&mut gate, false));
        assert!(!hit(&mut gate, true));
        gate.leave((160, 90), false);
        assert!(hit(&mut gate, true));
        control.edge_delay_ms.store(200, Ordering::Relaxed);
        assert!(!hit(&mut gate, true));
        control.edge_delay_ms.store(0, Ordering::Relaxed);
        assert!(hit(&mut gate, true));
        assert!(!hit(&mut gate, false));
    }

    #[test]
    fn edge_gate_enforces_dwell_delay() {
        let t0 = Instant::now();
        let mut dwell = None;
        // 200 ms dwell delay requires sustained edge contact.
        assert!(!dwell_elapsed(&mut dwell, t0, 200));
        assert!(!dwell_elapsed(
            &mut dwell,
            t0 + Duration::from_millis(120),
            200
        ));
        assert!(dwell_elapsed(
            &mut dwell,
            t0 + Duration::from_millis(210),
            200
        ));
        assert!(dwell.is_none());

        // Long gap (>350 ms) resets the dwell timer.
        assert!(!dwell_elapsed(&mut dwell, t0, 200));
        assert!(!dwell_elapsed(
            &mut dwell,
            t0 + Duration::from_millis(500),
            200
        ));
        assert!(dwell_elapsed(
            &mut dwell,
            t0 + Duration::from_millis(710),
            200
        ));
    }
}
