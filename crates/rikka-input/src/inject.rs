//! Shared input receive path. Platform sinks implement only OS event delivery
//! and release held input on Drop. Static dispatch keeps the hot path allocation free.
use crate::{Result, StopHandle, protocol::*};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) trait KeySink {
    fn apply(&mut self, f: Frame) -> Result<()>;
    fn release(&mut self) -> Result<()>;
}
pub(crate) trait MouseSink {
    fn inject(&mut self, f: Frame) -> Result<()>;
    #[cfg(target_os = "macos")]
    fn dragging(&self) -> bool {
        false
    }
    #[cfg(target_os = "macos")]
    fn finish_exit(&mut self, _frame: Frame, _received: Option<Instant>) {}
    fn release_buttons(&mut self);
}

// A transport error or a cancelled future can bypass the ordered EXIT frame.
struct Reset<'a>(&'a AtomicBool, &'a StopHandle);
impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.1.focus.forget(self.1);
        if self.0.swap(false, Ordering::SeqCst) {
            self.1.wake.signal();
        }
        if self.1.incoming.swap(0, Ordering::AcqRel) != 0 {
            self.1.reclaim.store(0, Ordering::Release);
            self.1.in_game.store(false, Ordering::Release);
            self.1.engaged.store(false, Ordering::Release);
        }
    }
}

const SMOOTH_GAP_MIN: Duration = Duration::from_millis(12);
const SMOOTH_GAP_MAX: Duration = Duration::from_millis(80);
const SMOOTH_STEP_INTERVAL: Duration = Duration::from_millis(2);
const SMOOTH_MIN_JUMP_PX: i32 = 12;
const SMOOTH_MAX_JUMP_PX: i32 = 600;

/// Zero-overshoot receive-side micro de-jitter smoother for absolute `MOVE` frames.
///
/// - Clean / wired links (inter-arrival < 12 ms): **0 ms bypass** (zero overhead).
/// - Wi-Fi stall recovery (12..=80 ms gap with a 12..=600 px jump): splits the
///   jump into 3 linear micro-steps (step 1 immediately at 0 ms, +2 ms, +4 ms)
///   so 120/144 Hz displays glide smoothly instead of visually teleporting.
/// - Non-move events (clicks, wheel, keys, REST, EXIT): **immediate 0 ms flush**
///   to the exact target coordinate before the action executes.
#[derive(Default)]
struct MicroSmoother {
    last_arrival: Option<Instant>,
    last_pos: Option<(i32, i32)>,
    pending: Option<PendingGlide>,
}

struct PendingGlide {
    start: (i32, i32),
    target_frame: Frame,
    step: u8,
    next_due: Instant,
}

impl MicroSmoother {
    fn reset(&mut self) {
        self.last_arrival = None;
        self.last_pos = None;
        self.pending = None;
    }

    fn next_due(&self) -> Option<Instant> {
        self.pending.as_ref().map(|p| p.next_due)
    }

    fn flush(&mut self) -> Option<Frame> {
        let glide = self.pending.take()?;
        let pos = (
            glide.target_frame.at.motion.x as i32,
            glide.target_frame.at.motion.y as i32,
        );
        self.last_pos = Some(pos);
        Some(glide.target_frame)
    }

    fn on_tick(&mut self, now: Instant) -> Option<Frame> {
        let due = self.pending.as_ref()?.next_due;
        if now < due {
            return None;
        }
        let glide = self.pending.as_mut()?;
        glide.step += 1;
        if glide.step >= 3 {
            let done = self.pending.take().unwrap();
            let pos = (
                done.target_frame.at.motion.x as i32,
                done.target_frame.at.motion.y as i32,
            );
            self.last_pos = Some(pos);
            return Some(done.target_frame);
        }
        let tx = glide.target_frame.at.motion.x as i32;
        let ty = glide.target_frame.at.motion.y as i32;
        let (sx, sy) = glide.start;
        let frac_num = i32::from(glide.step);
        let nx = sx + (tx - sx) * frac_num / 3;
        let ny = sy + (ty - sy) * frac_num / 3;
        glide.next_due = now + SMOOTH_STEP_INTERVAL;
        self.last_pos = Some((nx, ny));
        let mut out = glide.target_frame;
        out.at.motion.x = nx as i64;
        out.at.motion.y = ny as i64;
        Some(out)
    }

    /// Processes an incoming `MOVE` frame and returns the frame to inject immediately.
    fn on_move(&mut self, frame: Frame, now: Instant) -> Frame {
        let tx = frame.at.motion.x as i32;
        let ty = frame.at.motion.y as i32;
        let prev_arrival = self.last_arrival.replace(now);
        let prev_pos = self.last_pos;
        self.pending = None;

        if let (Some(last_t), Some((sx, sy))) = (prev_arrival, prev_pos) {
            let gap = now.saturating_duration_since(last_t);
            let jump = (tx - sx).abs().max((ty - sy).abs());
            if (SMOOTH_GAP_MIN..=SMOOTH_GAP_MAX).contains(&gap)
                && (SMOOTH_MIN_JUMP_PX..=SMOOTH_MAX_JUMP_PX).contains(&jump)
            {
                let nx = sx + (tx - sx) / 3;
                let ny = sy + (ty - sy) / 3;
                self.last_pos = Some((nx, ny));
                self.pending = Some(PendingGlide {
                    start: (sx, sy),
                    target_frame: frame,
                    step: 1,
                    next_due: now + SMOOTH_STEP_INTERVAL,
                });
                let mut first = frame;
                first.at.motion.x = nx as i64;
                first.at.motion.y = ny as i64;
                return first;
            }
        }
        self.last_pos = Some((tx, ty));
        frame
    }
}

pub(crate) async fn run(
    conn: &quinn::Connection,
    mut rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
    mouse: impl MouseSink,
    keys: impl KeySink,
) -> Result<()> {
    let mut lease = None;
    let _reset = Reset(&receiving, &stop);
    // Drop both native sinks before releasing the focus lease on cancellation.
    let (mut mouse, mut keys) = (mouse, keys);
    let mut gate = Gate::default();
    let mut smoother = MicroSmoother::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let smooth_due = smoother.next_due();
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = async {
                if let Some(due) = smooth_due {
                    tokio::time::sleep_until(tokio::time::Instant::from_std(due)).await;
                } else {
                    std::future::pending::<()>().await;
                }
            }, if smooth_due.is_some() => {
                if lease.is_some()
                    && !stop.block_receive.load(Ordering::Acquire)
                    && stop.reclaim.load(Ordering::Acquire) == 0
                    && let Some(step_frame) = smoother.on_tick(Instant::now())
                {
                    let start = Instant::now();
                    mouse.inject(step_frame)?;
                    stop.inject_us.fetch_max(
                        start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                        Ordering::Relaxed,
                    );
                } else {
                    smoother.reset();
                }
                continue;
            }
            _ = tick.tick(), if lease.is_some() => {
                stop.revoke_if_blocked()?;
                if stop.reclaim.load(Ordering::Acquire) != 0 {
                    smoother.reset();
                    mouse.release_buttons();
                    keys.release()?;
                } else if !stop.keyboard.load(Ordering::Acquire) {
                    keys.release()?;
                }
                continue;
            }
            // read is cancellation safe; keep a partial frame across datagrams.
            n = rx.read(&mut bytes[used..]) => {
                let Some(n) = n? else { return Ok(()) };
                used += n;
                if used < LEN { continue }
                used = 0;
                Frame::parse(&bytes, screen, false)?
            }
            packet = conn.read_datagram() => {
                let bytes = packet?;
                if bytes.first() == Some(&0xA1) {
                    if let Some(cb) = &stop.on_audio_datagram {
                        cb(&bytes);
                    }
                    continue;
                }
                Frame::parse(&bytes, screen, true)?
            }
        };
        #[cfg(any(windows, target_os = "macos"))]
        let exit = (f.kind == EXIT && crate::verbose_diagnostics()).then(Instant::now);
        if f.kind == RECLAIM {
            if stop.handoff {
                stop.returning
                    .fetch_max(f.at.motion.epoch, Ordering::AcqRel);
            }
            continue;
        }
        stop.revoke_if_blocked()?;
        if stop.reclaim.load(Ordering::Acquire) != 0 {
            mouse.release_buttons();
            keys.release()?;
        }
        if f.kind == ENTER {
            if gate.is_active() {
                return Err("unexpected entry".into());
            }
            lease = stop.admit(f.at.motion.epoch).await?;
        }
        gate.apply(f, |event| {
            if lease.is_none()
                || stop.block_receive.load(Ordering::Acquire)
                || stop.reclaim.load(Ordering::Acquire) != 0
            {
                return Ok(());
            }
            if event.kind != REL_MOVE {
                stop.validate_target(&event)?;
            }
            if event.kind == GAME && event.value == 1 && !stop.game.load(Ordering::Acquire) {
                return Err("relative input not enabled".into());
            }
            if event.kind == REL_MOVE && !stop.game.load(Ordering::Acquire) {
                return Ok(());
            }
            if matches!(event.kind, KEY_DOWN | KEY_UP) {
                if stop.keyboard.load(Ordering::Acquire) {
                    keys.apply(event)?;
                }
                return Ok(());
            }
            if event.kind == GAME {
                smoother.reset();
                stop.in_game.store(event.value == 1, Ordering::Release);
            }
            if event.kind != MOVE
                && let Some(flushed) = smoother.flush()
            {
                let start = Instant::now();
                mouse.inject(flushed)?;
                stop.inject_us.fetch_max(
                    start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                    Ordering::Relaxed,
                );
            }
            let to_inject = if event.kind == MOVE {
                smoother.on_move(event, Instant::now())
            } else {
                if matches!(event.kind, ENTER | REST | EXIT) {
                    smoother.reset();
                }
                event
            };
            let start = Instant::now();
            let result = mouse.inject(to_inject);
            stop.inject_us.fetch_max(
                start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                Ordering::Relaxed,
            );
            result
        })?;
        #[cfg(target_os = "macos")]
        let settle = f.kind == EXIT && !mouse.dragging();
        if f.kind == EXIT {
            mouse.release_buttons();
        }
        if !gate.is_active() && lease.is_some() {
            smoother.reset();
            keys.release()?;
            let park = stop.handoff
                && stop.reclaim.load(Ordering::Acquire) == 0
                && !stop.block_receive.load(Ordering::Acquire)
                && !stop.is_stopped();
            if park {
                #[cfg(target_os = "macos")]
                if let Ok(mut slot) = stop.exit_trace.try_lock() {
                    *slot = exit.map(|received| crate::mac::cursor::Exit {
                        epoch: f.at.motion.epoch,
                        received,
                        published: Instant::now(),
                    });
                }
                stop.focus.park(&stop);
            }
            stop.in_game.store(false, Ordering::Release);
            stop.incoming.store(0, Ordering::Release);
            stop.reclaim.store(0, Ordering::Release);
            stop.engaged.store(false, Ordering::Release);
            // Keep the lease through the correction so a different peer
            // cannot enter while CoreGraphics is moving the cursor.
            #[cfg(target_os = "macos")]
            if park && settle && stop.focus.parked_by(&stop) {
                receiving.store(false, Ordering::SeqCst);
                stop.wake.signal();
                mouse.finish_exit(f, exit);
            }
            lease = None;
        }
        if receiving.load(Ordering::Relaxed) != lease.is_some() {
            receiving.store(lease.is_some(), Ordering::SeqCst);
            stop.wake.signal();
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(t) = exit {
            crate::handoff::record(crate::handoff::Event::Received(
                f.at.motion.epoch,
                t,
                Instant::now(),
                stop.focus.parked_by(&stop),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rikka_core::pointer::Source;

    fn move_frame(seq: u64, x: i64, y: i64) -> Frame {
        let mut src = Source::new(1);
        let mut snap = src.sample(x as i32, y as i32).unwrap();
        snap.motion.seq = seq;
        Frame {
            kind: MOVE,
            value: 0,
            at: snap,
        }
    }

    #[test]
    fn clean_low_jitter_moves_bypass_smoother_with_zero_delay() {
        let mut s = MicroSmoother::default();
        let t0 = Instant::now();
        let f1 = s.on_move(move_frame(1, 100, 100), t0);
        assert_eq!((f1.at.motion.x, f1.at.motion.y), (100, 100));
        assert!(s.next_due().is_none());

        // 2 ms later (500 Hz wired/clean Wi-Fi): must bypass completely.
        let f2 = s.on_move(move_frame(2, 130, 100), t0 + Duration::from_millis(2));
        assert_eq!((f2.at.motion.x, f2.at.motion.y), (130, 100));
        assert!(s.next_due().is_none());
    }

    #[test]
    fn wifi_stall_jump_glides_in_three_zero_overshoot_steps() {
        let mut s = MicroSmoother::default();
        let t0 = Instant::now();
        s.on_move(move_frame(1, 100, 200), t0);

        // 20 ms Wi-Fi stall followed by a 60 px jump -> 3 steps of 20 px each.
        let t1 = t0 + Duration::from_millis(20);
        let step1 = s.on_move(move_frame(2, 160, 200), t1);
        assert_eq!((step1.at.motion.x, step1.at.motion.y), (120, 200));
        assert!(s.next_due().is_some());

        let step2 = s.on_tick(t1 + SMOOTH_STEP_INTERVAL).unwrap();
        assert_eq!((step2.at.motion.x, step2.at.motion.y), (140, 200));
        assert!(s.next_due().is_some());

        let step3 = s.on_tick(t1 + SMOOTH_STEP_INTERVAL * 2).unwrap();
        assert_eq!((step3.at.motion.x, step3.at.motion.y), (160, 200));
        assert!(s.next_due().is_none());
    }

    #[test]
    fn flush_immediately_delivers_exact_target_before_click() {
        let mut s = MicroSmoother::default();
        let t0 = Instant::now();
        s.on_move(move_frame(1, 50, 50), t0);
        let t1 = t0 + Duration::from_millis(24);
        let step1 = s.on_move(move_frame(2, 140, 80), t1);
        assert_eq!((step1.at.motion.x, step1.at.motion.y), (80, 60));

        let flushed = s.flush().expect("pending glide must flush on click");
        assert_eq!((flushed.at.motion.x, flushed.at.motion.y), (140, 80));
        assert!(s.next_due().is_none());
    }
}
