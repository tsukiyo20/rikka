use crate::{Edge, Result};
use orvyn_core::{
    Motion,
    pointer::{Boundary, Button, Receiver, Snapshot},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub width: i32,
    pub height: i32,
}

impl Screen {
    pub fn bytes(self) -> [u8; 8] {
        let mut out = [0; 8];
        out[..4].copy_from_slice(&self.width.to_be_bytes());
        out[4..].copy_from_slice(&self.height.to_be_bytes());
        out
    }

    pub fn decode(bytes: [u8; 8]) -> Result<Self> {
        let width = i32::from_be_bytes(bytes[..4].try_into()?);
        let height = i32::from_be_bytes(bytes[4..].try_into()?);
        if !(32..=65536).contains(&width) || !(32..=65536).contains(&height) {
            return Err("invalid screen".into());
        }
        Ok(Self { width, height })
    }

    pub fn step(
        self,
        at: (i32, i32),
        delta: (i32, i32),
        edge: Edge,
        held: bool,
    ) -> Option<(i32, i32)> {
        let x = at.0.saturating_add(delta.0);
        let y = at.1.saturating_add(delta.1);
        let exited = match edge {
            Edge::Left => x >= self.width,
            Edge::Right => x < 0,
            Edge::Top => y >= self.height,
            Edge::Bottom => y < 0,
        };
        if !held && exited {
            return None;
        }
        Some((x.clamp(0, self.width - 1), y.clamp(0, self.height - 1)))
    }
}

pub const MOVE: u8 = 0;
pub const ENTER: u8 = 1;
pub const EXIT: u8 = 2;
pub const REST: u8 = 3;
pub const DOWN: u8 = 4;
pub const UP: u8 = 5;
pub const WHEEL: u8 = 6;
pub const KEY_DOWN: u8 = 7;
pub const KEY_UP: u8 = 8;
pub const RECLAIM: u8 = 9;
pub const LEN: usize = 37;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub at: Snapshot,
    pub value: i32,
}

impl Frame {
    pub fn reclaim(epoch: u64) -> Self {
        Self {
            kind: RECLAIM,
            value: 0,
            at: Snapshot {
                after: 0,
                motion: Motion {
                    epoch,
                    seq: 1,
                    x: 0,
                    y: 0,
                },
            },
        }
    }
    pub fn bytes(self) -> [u8; LEN] {
        let m = self.at.motion;
        let mut b = [0; LEN];
        b[0] = self.kind;
        b[1..9].copy_from_slice(&m.epoch.to_be_bytes());
        b[9..17].copy_from_slice(&m.seq.to_be_bytes());
        b[17..25].copy_from_slice(&self.at.after.to_be_bytes());
        b[25..29].copy_from_slice(&(m.x as i32).to_be_bytes());
        b[29..33].copy_from_slice(&(m.y as i32).to_be_bytes());
        b[33..].copy_from_slice(&self.value.to_be_bytes());
        b
    }

    pub fn parse(b: &[u8], screen: Screen, datagram: bool) -> Result<Self> {
        if b.len() != LEN || (b[0] == MOVE) != datagram {
            return Err("wrong pointer channel or length".into());
        }
        let kind = b[0];
        let epoch = u64::from_be_bytes(b[1..9].try_into()?);
        let seq = u64::from_be_bytes(b[9..17].try_into()?);
        let after = u64::from_be_bytes(b[17..25].try_into()?);
        let x = i32::from_be_bytes(b[25..29].try_into()?);
        let y = i32::from_be_bytes(b[29..33].try_into()?);
        let value = i32::from_be_bytes(b[33..].try_into()?);
        if epoch == 0
            || seq == 0
            || !(0..screen.width).contains(&x)
            || !(0..screen.height).contains(&y)
            || !match kind {
                RECLAIM => value == 0 && x == 0 && y == 0 && seq == 1 && after == 0,
                MOVE | ENTER | EXIT | REST => value == 0,
                DOWN | UP => (0..=2).contains(&value),
                KEY_DOWN | KEY_UP => crate::keys::supported(value, true),
                WHEEL => (-12000..=12000).contains(&value),
                _ => false,
            }
        {
            return Err("invalid pointer frame".into());
        }
        Ok(Self {
            kind,
            value,
            at: Snapshot {
                motion: Motion {
                    epoch,
                    seq,
                    x: x.into(),
                    y: y.into(),
                },
                after,
            },
        })
    }
}

#[derive(Default)]
pub struct Gate {
    epoch: u64,
    active: bool,
    receiver: Receiver,
}

impl Gate {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn apply(&mut self, f: Frame, mut inject: impl FnMut(Frame) -> Result<()>) -> Result<()> {
        let epoch = f.at.motion.epoch;
        if f.kind == ENTER {
            if self.active || epoch <= self.epoch {
                return Err("unexpected entry".into());
            }
            self.epoch = epoch;
            self.receiver = Receiver::new(epoch);
            self.active = true;
        }
        if f.kind == MOVE {
            if self.active {
                self.receiver.offer(f.at);
            }
        } else {
            if !self.active {
                return Err("no focus".into());
            }
            let button =
                matches!(f.kind, DOWN | UP | WHEEL | KEY_DOWN | KEY_UP).then_some(Button {
                    usage: if f.kind == WHEEL { 3 } else { f.value as u16 },
                    down: matches!(f.kind, DOWN | KEY_DOWN),
                });
            let action = self.receiver.boundary(Boundary { at: f.at, button });
            if action.is_none() {
                if f.kind == REST {
                    return Ok(());
                }
                return Err("invalid ordered event".into());
            }
            if f.kind == EXIT {
                self.active = false;
                return Ok(());
            }
            inject(f)?;
        }
        if self.receiver.drain().is_some() {
            // The pending datagram may predate this call and have been
            // waiting for a button transition.
            inject(Frame {
                kind: MOVE,
                at: self.receiver.current(),
                value: 0,
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orvyn_core::pointer::Source;

    const SCREEN: Screen = Screen {
        width: 1920,
        height: 1080,
    };

    #[test]
    fn edges_and_drag() {
        assert_eq!(Screen::decode(SCREEN.bytes()).unwrap(), SCREEN);
        assert_eq!(SCREEN.step((0, 0), (-1, 0), Edge::Right, false), None);
        assert_eq!(SCREEN.step((1919, 5), (1, 0), Edge::Left, false), None);
        assert_eq!(SCREEN.step((500, 1079), (0, 1), Edge::Top, false), None);
        assert_eq!(SCREEN.step((500, 0), (0, -1), Edge::Bottom, false), None);
        assert_eq!(
            SCREEN.step((0, 0), (-1, 4), Edge::Right, true),
            Some((0, 4))
        );
        assert_eq!(
            SCREEN.step((500, 0), (3, -5), Edge::Bottom, true),
            Some((503, 0))
        );
    }

    #[test]
    fn reordered_drag_and_exit() -> Result<()> {
        let mut src = Source::new(1);
        let enter = Frame {
            at: src.sample(2, 4).unwrap(),
            kind: ENTER,
            value: 0,
        };
        let down = Frame {
            at: src
                .button(Button {
                    usage: 0,
                    down: true,
                })
                .unwrap()
                .at,
            kind: DOWN,
            value: 0,
        };
        let motion = Frame {
            at: src.sample(12, 7).unwrap(),
            kind: MOVE,
            value: 0,
        };
        let up = Frame {
            at: src
                .button(Button {
                    usage: 0,
                    down: false,
                })
                .unwrap()
                .at,
            kind: UP,
            value: 0,
        };
        let exit = Frame {
            at: src.snapshot(),
            kind: EXIT,
            value: 0,
        };
        let mut gate = Gate::default();
        let mut seen = vec![];
        for f in [enter, motion, down, motion, up, exit, motion] {
            let frame = Frame::parse(&f.bytes(), SCREEN, f.kind == MOVE)?;
            gate.apply(frame, |e| {
                seen.push((e.kind, e.at.motion.x));
                Ok(())
            })?;
        }
        assert_eq!(seen, [(ENTER, 2), (DOWN, 2), (MOVE, 14), (UP, 14)]);
        assert!(!gate.is_active());
        assert!(Frame::parse(&down.bytes(), SCREEN, true).is_err());
        assert!(Frame::parse(&[], SCREEN, false).is_err());
        Ok(())
    }
}
