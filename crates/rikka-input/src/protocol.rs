use crate::{Edge, Result};
use rikka_core::{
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
pub(crate) const GAME: u8 = 10;
pub(crate) const REL_MOVE: u8 = 11;
pub(crate) const REL_REST: u8 = 12;
pub const HWHEEL: u8 = 13;
pub const GESTURE: u8 = 14;
pub const GESTURE_PINCH_IN: i32 = 1;
pub const GESTURE_PINCH_OUT: i32 = 2;
pub const GESTURE_SWIPE_LEFT: i32 = 3;
pub const GESTURE_SWIPE_RIGHT: i32 = 4;
pub const GESTURE_SWIPE_UP: i32 = 5;
pub const GESTURE_SWIPE_DOWN: i32 = 6;
pub const GESTURE_SMART_ZOOM: i32 = 7;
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
        if b.len() != LEN || matches!(b[0], MOVE | REL_MOVE) != datagram {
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
            || (!matches!(kind, REL_MOVE | REL_REST)
                && (!(0..screen.width).contains(&x) || !(0..screen.height).contains(&y)))
            || !match kind {
                RECLAIM => value == 0 && x == 0 && y == 0 && seq == 1 && after == 0,
                GAME => matches!(value, 0 | 1),
                REL_MOVE | REL_REST | MOVE | ENTER | EXIT | REST => value == 0,
                DOWN | UP => (0..=4).contains(&value),
                KEY_DOWN | KEY_UP => crate::keys::supported(value, true),
                WHEEL | HWHEEL => (-12000..=12000).contains(&value),
                GESTURE => (GESTURE_PINCH_IN..=GESTURE_SMART_ZOOM).contains(&value),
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
    // A QUIC datagram can beat the ordered ENTER. Retain only the newest
    // cumulative position, without granting focus or injecting anything.
    early: Option<Snapshot>,
    epoch: u64,
    active: bool,
    receiver: Receiver,
    relative: Option<Motion>,
    barrier: u64,
}

impl Gate {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn apply(&mut self, f: Frame, mut inject: impl FnMut(Frame) -> Result<()>) -> Result<()> {
        let epoch = f.at.motion.epoch;
        // Relative motion has an independent sequence space. The ordered
        // lane sends the cumulative total before each button or mode change.
        if matches!(f.kind, REL_MOVE | REL_REST) {
            let Some(last) = self.relative.as_mut() else {
                return Ok(());
            };
            let m = f.at.motion;
            if !self.active
                || epoch != self.epoch
                || f.at.after != self.barrier
                || m.seq <= last.seq
            {
                return Ok(());
            }
            let (dx, dy) = (m.x - last.x, m.y - last.y);
            if dx.abs() > 65536 || dy.abs() > 65536 {
                return Err("relative motion out of range".into());
            }
            *last = m;
            if dx != 0 || dy != 0 {
                let mut delta = f;
                delta.kind = REL_MOVE;
                delta.at.motion.x = dx;
                delta.at.motion.y = dy;
                inject(delta)?;
            }
            return Ok(());
        }
        if f.kind == MOVE && epoch > self.epoch {
            if self
                .early
                .is_none_or(|s| (epoch, f.at.motion.seq) > (s.motion.epoch, s.motion.seq))
            {
                self.early = Some(f.at);
            }
            return Ok(());
        }
        if f.kind == ENTER {
            if self.active || epoch <= self.epoch {
                return Err("unexpected entry".into());
            }
            self.epoch = epoch;
            self.relative = None;
            self.barrier = 0;
            self.receiver = Receiver::new(epoch);
            self.active = true;
            if self.early.is_some_and(|s| s.motion.epoch <= epoch)
                && let Some(sample) = self.early.take()
            {
                self.receiver.offer(sample);
            }
        }
        if f.kind == MOVE {
            if self.active && self.relative.is_none() {
                self.receiver.offer(f.at);
            }
        } else {
            if !self.active {
                return Err("no focus".into());
            }
            let button = matches!(
                f.kind,
                GAME | DOWN | UP | WHEEL | HWHEEL | GESTURE | KEY_DOWN | KEY_UP
            )
            .then_some(Button {
                usage: match f.kind {
                    WHEEL => 3,
                    HWHEEL => 4,
                    GESTURE => 5,
                    _ => f.value as u16,
                },
                down: matches!(f.kind, DOWN | KEY_DOWN),
            });
            let action = self.receiver.boundary(Boundary { at: f.at, button });
            if action.is_none() {
                if f.kind == REST {
                    return Ok(());
                }
                return Err("invalid ordered event".into());
            }
            if button.is_some() {
                self.barrier += 1;
            }
            if f.kind == GAME {
                if (f.value == 1) == self.relative.is_some() {
                    return Err("invalid game transition".into());
                }
                self.relative = (f.value == 1).then_some(Motion {
                    epoch,
                    ..Default::default()
                });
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
    use rikka_core::pointer::Source;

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
    fn early_moves_wait_for_their_own_focus_and_keep_the_latest_position() -> Result<()> {
        let mut source = Source::new(3);
        let mut frame = |kind, dx| Frame {
            kind,
            value: 0,
            at: source.sample(dx, 0).unwrap(),
        };
        let enter = frame(ENTER, 2);
        let slow = frame(MOVE, 7);
        let fast = frame(MOVE, 11);
        let mut gate = Gate::default();
        for f in [fast, slow] {
            gate.apply(f, |_| panic!("no focus"))?;
        }
        let mut seen = vec![];
        gate.apply(enter, |f| {
            seen.push((f.kind, f.at.motion.x));
            Ok(())
        })?;
        assert_eq!(seen, [(ENTER, 2), (MOVE, 20)]);
        Ok(())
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

    #[test]
    fn side_buttons_and_horizontal_scroll_round_trip() -> Result<()> {
        let mut src = Source::new(2);
        let enter = Frame {
            at: src.sample(10, 20).unwrap(),
            kind: ENTER,
            value: 0,
        };
        let x1_down = Frame {
            at: src
                .button(Button {
                    usage: 3,
                    down: true,
                })
                .unwrap()
                .at,
            kind: DOWN,
            value: 3,
        };
        let x1_up = Frame {
            at: src
                .button(Button {
                    usage: 3,
                    down: false,
                })
                .unwrap()
                .at,
            kind: UP,
            value: 3,
        };
        let hwheel = Frame {
            at: src
                .button(Button {
                    usage: 4,
                    down: false,
                })
                .unwrap()
                .at,
            kind: HWHEEL,
            value: -240,
        };
        let mut gate = Gate::default();
        let mut seen = vec![];
        for f in [enter, x1_down, x1_up, hwheel] {
            let parsed = Frame::parse(&f.bytes(), SCREEN, false)?;
            gate.apply(parsed, |e| {
                seen.push((e.kind, e.value));
                Ok(())
            })?;
        }
        assert_eq!(seen, [(ENTER, 0), (DOWN, 3), (UP, 3), (HWHEEL, -240)]);
        // Button index 5 is rejected.
        let mut bad = x1_down;
        bad.value = 5;
        assert!(Frame::parse(&bad.bytes(), SCREEN, false).is_err());
        Ok(())
    }
}

// The desktop source stays parked at the pre-game position. This independent
// accumulator can cross zero and is never clamped to the desktop dimensions.
#[derive(Default)]
pub(crate) struct Relative(Option<rikka_core::pointer::Source>);
impl Relative {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
    pub fn set(&mut self, enabled: bool, epoch: u64) {
        self.0 = enabled.then(|| rikka_core::pointer::Source::new(epoch));
    }
    pub fn sample(&mut self, dx: i32, dy: i32) -> Result<()> {
        let m = self
            .0
            .as_mut()
            .ok_or("relative mode inactive")?
            .sample(dx, dy)
            .ok_or("relative overflow")?
            .motion;
        i32::try_from(m.x)?;
        i32::try_from(m.y)?;
        Ok(())
    }
    pub fn frame(&self, mut frame: Frame) -> Frame {
        if let Some(source) = &self.0
            && matches!(frame.kind, MOVE | REST)
        {
            frame.at.motion = source.snapshot().motion;
            frame.kind = if frame.kind == MOVE {
                REL_MOVE
            } else {
                REL_REST
            };
        }
        frame
    }
}

#[test]
fn relative_is_unbounded_ordered_and_cannot_leak_into_desktop() -> Result<()> {
    use rikka_core::pointer::Source;
    let screen = Screen {
        width: 800,
        height: 600,
    };
    let mut gate = Gate::default();
    let mut anchor = Source::new(5);
    anchor.sample(17, 10).unwrap();
    let mut game = Relative::default();
    let mut observed = Vec::new();
    let mut apply = |frame: Frame| -> Result<()> {
        let f = Frame::parse(
            &frame.bytes(),
            screen,
            matches!(frame.kind, REL_MOVE | MOVE),
        )?;
        gate.apply(f, |e| {
            observed.push((e.kind, e.at.motion.x, e.at.motion.y));
            Ok(())
        })
    };
    let frame = |s: &Source, kind, value| Frame {
        kind,
        value,
        at: s.snapshot(),
    };
    let advance = |s: &mut Source| {
        s.button(Button {
            usage: 0,
            down: true,
        })
        .unwrap();
    };
    apply(frame(&anchor, ENTER, 0))?;
    apply(frame(&anchor, GAME, 1))?;
    advance(&mut anchor);
    game.set(true, 5);
    game.sample(-1500, 700)?;
    let old = game.frame(frame(&anchor, MOVE, 0));
    assert!(Frame::parse(&old.bytes(), screen, false).is_err());
    game.sample(7, -8)?;
    apply(game.frame(frame(&anchor, MOVE, 0)))?;
    apply(old)?;
    game.sample(-1, 3)?;
    apply(game.frame(frame(&anchor, REST, 0)))?;
    apply(frame(&anchor, DOWN, 0))?;
    advance(&mut anchor);
    game.sample(5, -11)?;
    let later = game.frame(frame(&anchor, MOVE, 0));
    apply(later)?;
    apply(game.frame(frame(&anchor, REST, 0)))?;
    apply(frame(&anchor, UP, 0))?;
    advance(&mut anchor);
    apply(frame(&anchor, GAME, 0))?;
    advance(&mut anchor);
    apply(later)?;
    anchor.sample(1, 1).unwrap();
    apply(frame(&anchor, MOVE, 0))?;
    apply(frame(&anchor, EXIT, 0))?;
    assert_eq!(
        observed,
        vec![
            (ENTER, 17, 10),
            (GAME, 17, 10),
            (REL_MOVE, -1493, 692),
            (REL_MOVE, -1, 3),
            (DOWN, 17, 10),
            (REL_MOVE, 5, -11),
            (UP, 17, 10),
            (GAME, 17, 10),
            (MOVE, 18, 11)
        ]
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn gesture_frames_round_trip_and_validate_bounds() {
    let s = Screen {
        width: 1920,
        height: 1080,
    };
    for g in GESTURE_PINCH_IN..=GESTURE_SMART_ZOOM {
        let f = Frame {
            kind: GESTURE,
            value: g,
            at: Snapshot {
                after: 0,
                motion: Motion {
                    epoch: 1,
                    seq: 2,
                    x: 100,
                    y: 100,
                },
            },
        };
        assert_eq!(Frame::parse(&f.bytes(), s, false).unwrap(), f);
    }
    let bad = Frame {
        kind: GESTURE,
        value: 99,
        at: Snapshot {
            after: 0,
            motion: Motion {
                epoch: 1,
                seq: 3,
                x: 100,
                y: 100,
            },
        },
    };
    assert!(Frame::parse(&bad.bytes(), s, false).is_err());
}
