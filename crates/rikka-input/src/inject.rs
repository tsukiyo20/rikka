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
    // The receiver gets an explicit notification on policy changes and
    // reclaim. Keep a watchdog for direct atomic writes by external callers.
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = stop.receive_changed.notified(), if lease.is_some() => None,
            _ = tick.tick(), if lease.is_some() => {
                #[cfg(test)]
                stop.idle_checks.fetch_add(1, Ordering::Relaxed);
                None
            }
            // read is cancellation safe; keep a partial frame across datagrams.
            n = rx.read(&mut bytes[used..]) => {
                let Some(n) = n? else { return Ok(()) };
                used += n;
                if used < LEN { continue }
                used = 0;
                Some(Frame::parse(&bytes, screen, false)?)
            }
            packet = conn.read_datagram() => Some(Frame::parse(&packet?, screen, true)?)
        };
        let Some(f) = f else {
            stop.revoke_if_blocked()?;
            if stop.reclaim.load(Ordering::Acquire) != 0 {
                mouse.release_buttons();
                keys.release()?;
            } else if !stop.keyboard.load(Ordering::Acquire) {
                keys.release()?;
            }
            continue;
        };
        if f.kind == RECLAIM {
            if stop.handoff {
                stop.returning
                    .fetch_max(f.at.motion.epoch, Ordering::AcqRel);
                stop.wake.signal();
            }
            continue;
        }
        stop.revoke_if_blocked()?;
        if stop.reclaim.load(Ordering::Acquire) != 0 {
            mouse.release_buttons();
            keys.release()?;
        }
        if f.kind == EXIT {
            // Forced return (permission revocation or hook shutdown).
            mouse.release_buttons();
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
                stop.in_game.store(event.value == 1, Ordering::Release);
            }
            let start = Instant::now();
            let result = mouse.inject(event);
            stop.inject_us.fetch_max(
                start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                Ordering::Relaxed,
            );
            result
        })?;
        if !gate.is_active() && lease.is_some() {
            keys.release()?;
            if stop.handoff && stop.reclaim.load(Ordering::Acquire) == 0 && !stop.is_stopped() {
                stop.focus.park(&stop);
            }
            stop.in_game.store(false, Ordering::Release);
            stop.incoming.store(0, Ordering::Release);
            stop.reclaim.store(0, Ordering::Release);
            stop.engaged.store(false, Ordering::Release);
            lease = None;
        }
        if receiving.load(Ordering::Relaxed) != lease.is_some() {
            receiving.store(lease.is_some(), Ordering::SeqCst);
            stop.wake.signal();
        }
    }
}
