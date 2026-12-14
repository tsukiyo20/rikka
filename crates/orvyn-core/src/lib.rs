//! Pure state transitions. No platform, clock or transport dependencies.
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Mac,
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Split,
    Both(Host),
}

impl Scene {
    pub fn displays(self) -> [Host; 2] {
        match self {
            Self::Split => [Host::Mac, Host::Windows],
            Self::Both(host) => [host; 2],
        }
    }
}

/// Cumulative motion from the beginning of one focus epoch.
/// Use only inside a continuous movement segment, never across a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Motion {
    pub epoch: u64,
    pub seq: u64,
    pub x: i64,
    pub y: i64,
}

/// One receiver for one controlling device. Key transitions arrive in order
/// on a reliable channel. Motion can be lost, duplicated or reordered.
#[derive(Debug, Default)]
pub struct InputState {
    last: Motion,
    held: BTreeSet<u16>,
}

impl InputState {
    pub fn motion(&mut self, next: Motion) -> Option<(i64, i64)> {
        if next.epoch != self.last.epoch || next.seq <= self.last.seq {
            return None;
        }
        let delta = (
            next.x.checked_sub(self.last.x)?,
            next.y.checked_sub(self.last.y)?,
        );
        self.last = next;
        Some(delta)
    }

    /// Returns true only if the platform should apply a transition.
    pub fn key(&mut self, epoch: u64, usage: u16, pressed: bool) -> bool {
        if epoch != self.last.epoch {
            return false;
        }
        if pressed {
            self.held.insert(usage)
        } else {
            self.held.remove(&usage)
        }
    }

    /// On handoff or disconnect, release these keys on the old host.
    pub fn advance(&mut self, epoch: u64) -> Option<BTreeSet<u16>> {
        if epoch <= self.last.epoch {
            return None;
        }
        self.last = Motion {
            epoch,
            ..Default::default()
        };
        Some(std::mem::take(&mut self.held))
    }
}
pub mod pointer;
pub mod topology;
