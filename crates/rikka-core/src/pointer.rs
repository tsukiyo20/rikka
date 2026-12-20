//! Cumulative pointer motion and ordered click barriers. One pair per focus epoch.
use crate::{InputState, Motion};

/// A snapshot can only be applied after all preceding button transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub motion: Motion,
    pub after: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    pub usage: u16,
    pub down: bool,
}

/// Deliver on the reliable ordered lane. A missing button means settle at rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Boundary {
    pub at: Snapshot,
    pub button: Option<Button>,
}

#[derive(Default)]
pub struct Source {
    motion: Motion,
    buttons: u64,
}

impl Source {
    pub fn new(epoch: u64) -> Self {
        Self {
            motion: Motion {
                epoch,
                ..Motion::default()
            },
            buttons: 0,
        }
    }

    pub fn sample(&mut self, dx: i32, dy: i32) -> Option<Snapshot> {
        self.motion = Motion {
            seq: self.motion.seq.checked_add(1)?,
            x: self.motion.x.checked_add(i64::from(dx))?,
            y: self.motion.y.checked_add(i64::from(dy))?,
            ..self.motion
        };
        Some(self.snapshot())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            motion: self.motion,
            after: self.buttons,
        }
    }

    pub fn button(&mut self, button: Button) -> Option<Boundary> {
        let at = self.snapshot();
        self.buttons = self.buttons.checked_add(1)?;
        Some(Boundary {
            at,
            button: Some(button),
        })
    }

    /// Send once on transition to idle. May be overtaken by newer motion.
    pub fn settle(&self) -> Boundary {
        Boundary {
            at: self.snapshot(),
            button: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub seq: u64,
    pub delta: (i64, i64),
}

/// Apply motion before the button, as one operation on the injection thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub step: Option<Step>,
    pub button: Option<Button>,
}

#[derive(Default)]
pub struct Receiver {
    input: InputState,
    buttons: u64,
    pending: Option<Snapshot>,
}

impl Receiver {
    pub fn new(epoch: u64) -> Self {
        let mut receiver = Self::default();
        receiver.input.advance(epoch);
        receiver
    }

    /// Exactly one replaceable slot. Reliable boundaries own their positions.
    pub fn offer(&mut self, next: Snapshot) -> bool {
        let last = self.input.last;
        if next.motion.epoch != last.epoch
            || next.after < self.buttons
            || next.motion.seq <= last.seq
            || self
                .pending
                .is_some_and(|p| p.motion.seq >= next.motion.seq)
        {
            return false;
        }
        self.pending = Some(next);
        true
    }

    /// Last applied position, excluding any queued future motion.
    pub fn current(&self) -> Snapshot {
        Snapshot {
            motion: self.input.last,
            after: self.buttons,
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn drain(&mut self) -> Option<Step> {
        if self.pending?.after != self.buttons {
            return None;
        }
        let motion = self.pending.take()?.motion;
        self.step(motion)
    }

    fn step(&mut self, motion: Motion) -> Option<Step> {
        self.input.motion(motion).map(|delta| Step {
            seq: motion.seq,
            delta,
        })
    }

    /// Never accept a click at an older or conflicting position. On a missing
    /// boundary the ordered transport must recover the gap before retrying.
    pub fn boundary(&mut self, event: Boundary) -> Option<Action> {
        let next = event.at.motion;
        let last = self.input.last;
        if next.epoch != last.epoch
            || event.at.after != self.buttons
            || next.seq < last.seq
            || (next.seq == last.seq && next != last)
        {
            return None;
        }
        let buttons = self
            .buttons
            .checked_add(u64::from(event.button.is_some()))?;
        let step = if next.seq == last.seq {
            None
        } else {
            Some(self.step(next)?)
        };
        self.buttons = buttons;
        if self
            .pending
            .is_some_and(|p| p.motion.seq <= next.seq || p.after < buttons)
        {
            self.pending = None;
        }
        Some(Action {
            step,
            button: event.button,
        })
    }
}
