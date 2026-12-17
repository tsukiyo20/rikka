//! Desktop coordinates are native locally and relative to the virtual desktop on the wire.
use crate::{Edge, Screen};
use orvyn_core::topology::{Rect, Seam, Side, shared_seam};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone)]
pub struct Focus(Arc<AtomicBool>);
pub(crate) struct Lease(Focus);
impl Focus {
    pub(crate) fn acquire(&self) -> Option<Lease> {
        self.0
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Lease(self.clone()))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.0.store(false, Ordering::Release);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routes {
    pub excluded: Vec<Rect>,
    // With multiple hooks, never let a different peer swallow a seam crossing.
    pub guard: bool,
    pub local: Vec<Rect>,
    pub origin: (i32, i32),
    pub remote: Vec<Rect>,
    // Translate normalized remote coordinates into local desktop space.
    pub offset: (i32, i32),
}
fn contains(r: Rect, (x, y): (i32, i32)) -> bool {
    (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y)
}
fn clamp(r: Rect, (x, y): (i32, i32)) -> (i32, i32) {
    (x.clamp(r.x, r.right() - 1), y.clamp(r.y, r.bottom() - 1))
}
fn move_by(r: Rect, (x, y): (i32, i32)) -> Rect {
    r.translated(r.x + x, r.y + y)
}
fn along(s: Seam, (x, y): (i32, i32)) -> bool {
    (s.start..s.end).contains(&match s.side {
        Side::Left | Side::Right => y,
        _ => x,
    })
}
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Move((i32, i32)),
    Return((i32, i32)),
}

impl Routes {
    pub(crate) fn accepts(&self, x: i64, y: i64) -> bool {
        self.local
            .iter()
            .any(|r| contains(*r, (x as i32 + self.origin.0, y as i32 + self.origin.1)))
    }
    pub(crate) fn single(local: Screen, remote: Screen, edge: Edge) -> Self {
        let offset = match edge {
            Edge::Left => (-remote.width, 0),
            Edge::Right => (local.width, 0),
            Edge::Top => (0, -remote.height),
            Edge::Bottom => (0, local.height),
        };
        Self {
            excluded: vec![],
            guard: false,
            origin: (0, 0),
            local: vec![Rect::new(0, 0, local.width, local.height)],
            remote: vec![Rect::new(0, 0, remote.width, remote.height)],
            offset,
        }
    }
    pub(crate) fn visible_point(&self, p: (i32, i32)) -> (i32, i32) {
        self.local
            .iter()
            .map(|r| clamp(*r, p))
            .min_by_key(|&(x, y)| {
                (i64::from(x) - i64::from(p.0)).pow(2) + (i64::from(y) - i64::from(p.1)).pow(2)
            })
            .unwrap_or(p)
    }
    pub(crate) fn blocked(&self, p: (i32, i32)) -> bool {
        self.excluded.iter().any(|r| contains(*r, p)) && !self.local.iter().any(|r| contains(*r, p))
    }
    pub(crate) fn enter(
        &self,
        p: (i32, i32),
        (dx, dy): (i32, i32),
    ) -> Option<((i32, i32), (i32, i32))> {
        // The session grants a route without local displays only to the
        // locally approved relay target. Wait for real motion before capture.
        if self.local.is_empty() {
            if (dx, dy) == (0, 0) {
                return None;
            }
            let r = self.remote.first()?;
            return Some(((r.x + r.width / 2, r.y + r.height / 2), p));
        }
        // An OS still driving a hidden output lets a fast sample land many pixels
        // beyond the seam. Project it back before testing the visible edge.
        let p = if self.blocked(p) {
            self.visible_point(p)
        } else {
            p
        };
        for &l in &self.local {
            for &r in &self.remote {
                let Some(s) = shared_seam(l, move_by(r, self.offset), 0) else {
                    continue;
                };
                if !along(s, p) {
                    continue;
                }
                let (x, y) = (p.0 - self.offset.0, p.1 - self.offset.1);
                let entry = match s.side {
                    Side::Left if (l.x - 1..=l.x).contains(&p.0) && dx < 0 => (r.right() - 3, y),
                    Side::Right if (l.right() - 1..=l.right()).contains(&p.0) && dx > 0 => {
                        (r.x + 2, y)
                    }
                    Side::Top if (l.y - 1..=l.y).contains(&p.1) && dy < 0 => (x, r.bottom() - 3),
                    Side::Bottom if (l.bottom() - 1..=l.bottom()).contains(&p.1) && dy > 0 => {
                        (x, r.y + 2)
                    }
                    _ => continue,
                };
                return Some((
                    entry,
                    clamp(Rect::new(l.x + 6, l.y + 6, l.width - 12, l.height - 12), p),
                ));
            }
        }
        None
    }
    pub(crate) fn step(&self, p: (i32, i32), delta: (i32, i32), held: bool) -> Step {
        let next = (p.0.saturating_add(delta.0), p.1.saturating_add(delta.1));
        if self.remote.iter().any(|r| contains(*r, next)) {
            return Step::Move(next);
        }
        let Some(&r) = self.remote.iter().find(|r| contains(**r, p)) else {
            return Step::Move(p);
        };
        let end = clamp(r, next);
        if !held {
            let at = (end.0 + self.offset.0, end.1 + self.offset.1);
            for &l in &self.local {
                let Some(s) = shared_seam(l, move_by(r, self.offset), 0) else {
                    continue;
                };
                if !along(s, at) {
                    continue;
                }
                let point = match s.side {
                    Side::Left if next.0 >= r.right() => (l.x + 6, at.1),
                    Side::Right if next.0 < r.x => (l.right() - 7, at.1),
                    Side::Top if next.1 >= r.bottom() => (at.0, l.y + 6),
                    Side::Bottom if next.1 < r.y => (at.0, l.bottom() - 7),
                    _ => continue,
                };
                return Step::Return(point);
            }
        }
        Step::Move(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_seam_and_negative_origin() {
        let a = Routes {
            excluded: vec![],
            guard: false,
            origin: (0, 0),
            local: vec![Rect::new(-800, 0, 800, 600)],
            remote: vec![Rect::new(0, 0, 600, 600), Rect::new(600, 0, 300, 600)],
            offset: (0, 300),
        };
        assert!(a.enter((-1, 299), (1, 0)).is_none());
        assert_eq!(a.enter((-1, 300), (1, 0)).unwrap().0, (2, 0));
        assert_eq!(a.step((0, 299), (-4, 0), false), Step::Return((-7, 599)));
        assert_eq!(a.step((0, 300), (-4, 0), false), Step::Move((0, 300)));
        assert_eq!(a.step((0, 299), (-4, 0), true), Step::Move((0, 299)));
        assert_eq!(a.step((599, 99), (4, 0), false), Step::Move((603, 99)));
    }
    #[test]
    fn overshoot_into_invisible_output_uses_only_the_visible_seam() {
        let r = Routes {
            local: vec![Rect::new(-1080, 0, 1080, 1920)],
            remote: vec![Rect::new(1920, 0, 3840, 2160)],
            offset: (-1920, 200),
            excluded: vec![Rect::new(0, 0, 1920, 1080)],
            guard: true,
            origin: (-1080, 0),
        };
        assert_eq!(r.enter((83, 500), (100, 0)).unwrap().0, (1922, 300));
        assert_eq!(r.enter((83, 10), (100, 0)), None);
        assert!(r.blocked((83, 10)));
        assert_eq!(r.visible_point((83, 10)), (-1, 10));
        assert!(!r.accepts(1080, 500));
        assert_eq!(
            r.step((1922, 300), (-30, 0), false),
            Step::Return((-7, 500))
        );
    }
    #[test]
    fn only_one_pointer_owns_focus() {
        let f = Focus::default();
        let lease = f.acquire().unwrap();
        assert!(f.clone().acquire().is_none());
        drop(lease);
        assert!(f.acquire().is_some());
    }
}

#[cfg(test)]
#[test]
fn relay_waits_for_motion_and_does_not_exit_into_an_unseen_screen() {
    let r = Routes {
        remote: vec![Rect::new(300, 0, 600, 400)],
        ..Default::default()
    };
    assert_eq!(r.enter((2, 1), (0, 0)), None);
    assert_eq!(r.enter((2, 1), (1, 0)), Some(((600, 200), (2, 1))));
    assert_eq!(r.step((300, 50), (-500, 0), false), Step::Move((300, 50)));
    assert!(!r.accepts(300, 1));
}
