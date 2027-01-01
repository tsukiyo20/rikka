//! A second outward sample is not a second bump. Require a real retreat on
//! the same local panel, measured perpendicular to its shared edge.
use super::{Rect, Routes, Side, contains, move_by, scale_at, shared_seam};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Bump(Option<Contact>);
struct Contact {
    local: Rect,
    remote: Rect,
    side: Side,
    at: Instant,
    threshold: i32,
    retreated: bool,
}

impl Bump {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    #[inline]
    pub fn retreat(&mut self, p: (i32, i32), blocked: bool) {
        let Some(c) = &mut self.0 else { return };
        if blocked || !contains(c.local, p) {
            self.clear();
            return;
        }
        let distance = match c.side {
            Side::Left => p.0 - c.local.x,
            Side::Right => c.local.right() - 1 - p.0,
            Side::Top => p.1 - c.local.y,
            Side::Bottom => c.local.bottom() - 1 - p.1,
        };
        c.retreated |= distance >= c.threshold;
    }

    pub fn hit(
        &mut self,
        routes: &Routes,
        back: (i32, i32),
        entry: (i32, i32),
        now: Instant,
    ) -> bool {
        if routes.local.is_empty() {
            self.clear();
            return true; // Input relay without a visible local panel has no edge.
        }
        let Some((idx, &local)) = routes
            .local
            .iter()
            .enumerate()
            .find(|(_, l)| contains(**l, back))
        else {
            self.clear();
            return false;
        };
        let Some(remote) = routes
            .remote
            .iter()
            .find(|r| contains(**r, entry))
            .map(|r| move_by(*r, routes.offset))
        else {
            self.clear();
            return false;
        };
        let Some(seam) = shared_seam(local, remote, 0) else {
            self.clear();
            return false;
        };
        if let Some(c) = &self.0
            && c.local == local
            && c.remote == remote
            && c.side == seam.side
            && now.saturating_duration_since(c.at) <= Duration::from_millis(500)
        {
            if !c.retreated {
                return false;
            }
            self.clear();
            return true;
        }
        self.0 = Some(Contact {
            local,
            remote,
            side: seam.side,
            at: now,
            threshold: (6. * scale_at(&routes.local_scale, idx)).round() as i32,
            retreated: false,
        });
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn routes(offset: (i32, i32)) -> Routes {
        let screen = Rect::new(0, 0, 200, 200);
        Routes {
            local: vec![screen],
            remote: vec![screen],
            offset,
            ..Default::default()
        }
    }
    #[test]
    fn double_bump_requires_real_retreat_on_each_axis() {
        let t = Instant::now();
        for (offset, edge, delta) in [
            ((200, 0), (199, 90), (1, 0)),
            ((-200, 0), (0, 90), (-1, 0)),
            ((0, 200), (90, 199), (0, 1)),
            ((0, -200), (90, 0), (0, -1)),
        ] {
            let r = routes(offset);
            let (entry, back) = r.enter(edge, delta).unwrap();
            let mut b = Bump::default();
            let inward = |n| (edge.0 - n * delta.0, edge.1 - n * delta.1);
            assert!(!b.hit(&r, back, entry, t));
            b.retreat(inward(5), false);
            assert!(!b.hit(&r, back, entry, t));
            b.retreat(inward(6), false);
            assert!(b.hit(&r, back, entry, t + Duration::from_millis(500)));
            assert!(!b.hit(&r, back, entry, t + Duration::from_millis(501)));
        }
    }
    #[test]
    fn scaled_retreat_expiry_lock_and_changed_seams_cannot_leak() {
        let mut r = routes((200, 0));
        r.local_scale = vec![2.];
        let t = Instant::now();
        let mut b = Bump::default();
        let hit = |b: &mut Bump, r: &Routes, ms| {
            b.hit(r, (193, 90), (2, 90), t + Duration::from_millis(ms))
        };
        assert!(!hit(&mut b, &r, 0));
        b.retreat((188, 90), false);
        assert!(!hit(&mut b, &r, 450));
        b.retreat((187, 90), false);
        assert!(!hit(&mut b, &r, 501));
        b.retreat((187, 90), true);
        assert!(!hit(&mut b, &r, 502));
        b.retreat((187, 90), false);
        assert!(!hit(&mut b, &routes((-200, 0)), 503));
        r.local.clear();
        assert!(hit(&mut b, &r, 504));
    }
}
