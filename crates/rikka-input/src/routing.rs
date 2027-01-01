//! Desktop coordinates are native locally and relative to the virtual desktop on the wire.
#[cfg(any(windows, target_os = "macos"))]
mod bump;
use crate::{Edge, Screen};
#[cfg(any(windows, target_os = "macos"))]
pub(crate) use bump::Bump;
use rikka_core::topology::{Rect, Side, shared_seam};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default, Clone)]
pub struct Focus {
    busy: Arc<AtomicBool>,
    released: Arc<tokio::sync::Notify>,
    owner: Arc<std::sync::Mutex<Option<crate::StopHandle>>>,
    // The session that last relinquished incoming focus parks its native cursor.
    // Physical input or a new focus anywhere on this desktop cancels parking.
    parked: Arc<std::sync::atomic::AtomicUsize>,
    peers: Arc<std::sync::Mutex<Vec<std::sync::Weak<Endpoint>>>>,
}

pub(crate) struct Endpoint {
    pub control: crate::StopHandle,
    pub conn: quinn::Connection,
    pub out: tokio::sync::mpsc::WeakSender<crate::Frame>,
}

pub(crate) struct Crossing {
    pub peer: Arc<Endpoint>,
    pub routes: Routes,
    pub entry: (i32, i32),
}

pub(crate) struct Lease(Focus);
impl Focus {
    pub(crate) fn register(&self, peer: Endpoint) -> Arc<Endpoint> {
        let peer = Arc::new(peer);
        let mut peers = self.peers.lock().unwrap();
        peers.retain(|p| p.strong_count() != 0);
        peers.push(Arc::downgrade(&peer));
        peer
    }

    // Only consulted at an exposed remote edge. Never wait on the UI or network
    // from a native input callback.
    pub(crate) fn crossing(
        &self,
        current: &crate::StopHandle,
        from: &Routes,
        at: (i32, i32),
        delta: (i32, i32),
    ) -> Option<Crossing> {
        if from.local.is_empty() || !current.can_send() {
            return None;
        }
        self.peers
            .try_lock()
            .ok()?
            .iter()
            .filter_map(|p| p.upgrade())
            .find_map(|peer| {
                let c = &peer.control;
                if Arc::ptr_eq(&current.engaged, &c.engaged)
                    || !c.can_send()
                    || !c.ready.load(Ordering::Acquire)
                {
                    return None;
                }
                let guard = c.routes.try_read().ok()?;
                let to = guard.as_ref()?;
                if to.local != from.local {
                    return None;
                }
                let entry = from.cross_to(to, at, delta)?;
                let routes = to.clone();
                drop(guard);
                Some(Crossing {
                    peer,
                    routes,
                    entry,
                })
            })
    }

    pub(crate) fn any_peer_enters(
        &self,
        current: &crate::StopHandle,
        p: (i32, i32),
        delta: (i32, i32),
    ) -> bool {
        let Ok(peers) = self.peers.try_lock() else {
            return true;
        };
        peers.iter().filter_map(|p| p.upgrade()).any(|peer| {
            let c = &peer.control;
            if Arc::ptr_eq(&current.engaged, &c.engaged)
                || !c.can_send()
                || !c.ready.load(Ordering::Acquire)
            {
                return false;
            }
            let Ok(guard) = c.routes.try_read() else {
                return true;
            };
            let Some(routes) = guard.as_ref() else {
                return false;
            };
            let locked = !routes.local.is_empty()
                && c.fullscreen.load(Ordering::Relaxed)
                && c.locked.load(Ordering::Relaxed);
            !locked && routes.enter(p, delta).is_some()
        })
    }

    pub(crate) fn park(&self, session: &crate::StopHandle) {
        self.parked
            .store(Arc::as_ptr(&session.incoming) as usize, Ordering::Release);
    }
    pub(crate) fn parked_by(&self, session: &crate::StopHandle) -> bool {
        self.parked.load(Ordering::Acquire) == Arc::as_ptr(&session.incoming) as usize
    }
    // A retired session must not unpark a different peer's cursor.
    pub(crate) fn forget(&self, session: &crate::StopHandle) {
        let _ = self.parked.compare_exchange(
            Arc::as_ptr(&session.incoming) as usize,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
    pub(crate) fn unpark(&self) {
        self.parked.store(0, Ordering::Release);
    }
    pub(crate) fn released(&self) -> &tokio::sync::Notify {
        &self.released
    }
    pub(crate) fn set_owner(&self, owner: &crate::StopHandle) {
        if let Ok(mut guard) = self.owner.try_lock() {
            *guard = Some(owner.clone());
        }
    }
    #[cfg(windows)]
    pub(crate) fn any_remote(&self) -> bool {
        self.owner
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().map(|h| h.engaged.load(Ordering::Acquire)))
            .unwrap_or(false)
    }
    /// Release any active outgoing or incoming focus (e.g. before OS sleep/lock)
    /// so held keys are drained, `EXIT` is sent, and the local cursor is restored.
    pub fn release_all(&self) {
        let holder = self.owner.lock().ok().and_then(|g| g.clone());
        let Some(holder) = holder else {
            return;
        };
        if holder.engaged.load(Ordering::Acquire) {
            holder.preempt.store(true, Ordering::Release);
            holder.wake.signal();
        } else if holder.incoming.load(Ordering::Acquire) != 0
            && holder.handoff
            && let Ok(out) = holder.reply()
        {
            let _ = holder.take_back(&out);
        }
    }
    /// Ask whichever other session currently holds local focus to relinquish it
    /// so an incoming peer crossing onto this computer can take over smoothly.
    pub(crate) fn preempt(&self, requester: &crate::StopHandle) -> bool {
        let holder = self.owner.lock().ok().and_then(|g| g.clone());
        let Some(holder) = holder else {
            return false;
        };
        if Arc::ptr_eq(&requester.engaged, &holder.engaged) {
            return false;
        }
        if holder.incoming.load(Ordering::Acquire) != 0 && holder.handoff {
            if let Ok(out) = holder.reply()
                && holder.take_back(&out).is_ok()
            {
                return true;
            }
        } else if holder.engaged.load(Ordering::Acquire) {
            holder.preempt.store(true, Ordering::Release);
            holder.wake.signal();
            return true;
        }
        false
    }
    pub(crate) fn acquire_for(&self, owner: &crate::StopHandle) -> Option<Lease> {
        let lease = self.acquire()?;
        self.set_owner(owner);
        Some(lease)
    }
    pub(crate) fn acquire(&self) -> Option<Lease> {
        self.busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| {
                self.unpark();
                Lease(self.clone())
            })
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.0.owner.lock() {
            *guard = None;
        }
        self.0.busy.store(false, Ordering::Release);
        self.0.released.notify_waiters();
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routes {
    pub corners: bool,
    pub speed: u16,
    pub local_scale: Vec<f64>,
    pub remote_scale: Vec<f64>,
    /// Oriented EDID physical dimensions `(width_mm, height_mm)` per visible display.
    /// When both sides of a crossing seam report valid physical dimensions, seam
    /// mapping aligns by real-world millimeters instead of DPI ratios alone.
    pub local_mm: Vec<Option<(u16, u16)>>,
    pub remote_mm: Vec<Option<(u16, u16)>>,
    pub excluded: Vec<Rect>,
    // With multiple hooks, never let a different peer swallow a seam crossing.
    pub guard: bool,
    pub local: Vec<Rect>,
    pub origin: (i32, i32),
    pub remote: Vec<Rect>,
    // Translate normalized remote coordinates into local desktop space.
    pub offset: (i32, i32),
}
fn scale_at(scales: &[f64], index: usize) -> f64 {
    scales.get(index).copied().unwrap_or(1.).clamp(1., 4.)
}

fn mm_at(dims: &[Option<(u16, u16)>], index: usize) -> Option<(u16, u16)> {
    dims.get(index).copied().flatten()
}

/// Returns the `(local_rate, remote_rate)` coordinate density pair along the
/// seam's perpendicular axis. When both displays have valid EDID physical
/// dimensions (`50..=5000` mm), uses exact coordinate-units-per-millimeter
/// (`len / mm`) so pointers cross at matching physical heights/widths. Falls
/// back to DPI coordinate scales `(local_scale, remote_scale)` otherwise.
fn seam_axis_rates(
    side: Side,
    l: Rect,
    r: Rect,
    local_scale: f64,
    remote_scale: f64,
    local_mm: Option<(u16, u16)>,
    remote_mm: Option<(u16, u16)>,
) -> (f64, f64) {
    if let (Some((lw_mm, lh_mm)), Some((rw_mm, rh_mm))) = (local_mm, remote_mm) {
        let (l_len, r_len, l_mm, r_mm) = match side {
            Side::Left | Side::Right => (l.height, r.height, lh_mm, rh_mm),
            Side::Top | Side::Bottom => (l.width, r.width, lw_mm, rw_mm),
        };
        if (50..=5000).contains(&l_mm) && (50..=5000).contains(&r_mm) && l_len > 0 && r_len > 0 {
            return (
                f64::from(l_len) / f64::from(l_mm),
                f64::from(r_len) / f64::from(r_mm),
            );
        }
    }
    (local_scale, remote_scale)
}

/// Project a remote display's perpendicular span into local coordinate space
/// when local and remote displays use different DPI coordinate scales (e.g.
/// Windows 200% physical pixels vs macOS 1x logical points).
fn scaled_remote_span(
    l_start: i32,
    l_len: i32,
    r_raw_start: i32,
    r_raw_len: i32,
    ls: f64,
    rs: f64,
) -> (i32, i32) {
    if (ls - rs).abs() < 1e-6 {
        return (r_raw_start, r_raw_len);
    }
    let scaled_len = ((f64::from(r_raw_len) * ls / rs).round() as i32).max(1);
    let delta = r_raw_start - l_start;
    let scaled_start = if delta == 0 {
        l_start
    } else if delta == l_len - r_raw_len {
        l_start + l_len - scaled_len
    } else if (delta * 2 - (l_len - r_raw_len)).abs() <= 1 {
        l_start + (l_len - scaled_len) / 2
    } else if delta > 0 {
        l_start + delta
    } else {
        l_start + (f64::from(delta) * ls / rs).round() as i32
    };
    (scaled_start, scaled_len)
}

fn map_to_remote(
    v_local: i32,
    r_orig_start: i32,
    r_orig_len: i32,
    r_scaled_start: i32,
    offset: i32,
    ls: f64,
    rs: f64,
) -> i32 {
    if (ls - rs).abs() < 1e-6 {
        v_local - offset
    } else {
        let mapped = r_orig_start + (f64::from(v_local - r_scaled_start) * rs / ls).round() as i32;
        mapped.clamp(r_orig_start, r_orig_start + r_orig_len - 1)
    }
}

fn map_to_local(
    v_remote: i32,
    r_orig_start: i32,
    r_scaled_start: i32,
    offset: i32,
    ls: f64,
    rs: f64,
) -> i32 {
    if (ls - rs).abs() < 1e-6 {
        v_remote + offset
    } else {
        r_scaled_start + (f64::from(v_remote - r_orig_start) * ls / rs).round() as i32
    }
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
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    Move((i32, i32)),
    Return { back: (i32, i32), edge: (i32, i32) },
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
            ..Default::default()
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
        let sample = p;
        let p = if self.blocked(p) {
            self.visible_point(p)
        } else {
            p
        };
        for (li, &l) in self.local.iter().enumerate() {
            // Never hijack motion that landed inside another visible local display.
            if self
                .local
                .iter()
                .enumerate()
                .any(|(idx, &other)| idx != li && contains(other, p))
            {
                continue;
            }
            let ls = scale_at(&self.local_scale, li);
            let l_mm = mm_at(&self.local_mm, li);
            for (ri, &r) in self.remote.iter().enumerate() {
                let Some(entry) = self.entry_on(ls, l_mm, l, ri, r, p, (dx, dy)) else {
                    continue;
                };
                // Preserve motion past the seam when the OS still drives the
                // other computer's panel. Never extrapolate a clipped sample.
                let projected = (sample.0 - self.offset.0, sample.1 - self.offset.1);
                let entry = if sample != p && contains(r, projected) {
                    match (dx, dy) {
                        (x, _) if sample.0 != p.0 && x > 0 => (entry.0.max(projected.0), entry.1),
                        (x, _) if sample.0 != p.0 && x < 0 => (entry.0.min(projected.0), entry.1),
                        (_, y) if y > 0 => (entry.0, entry.1.max(projected.1)),
                        (_, y) if y < 0 => (entry.0, entry.1.min(projected.1)),
                        _ => entry,
                    }
                } else {
                    entry
                };
                return Some((
                    entry,
                    clamp(Rect::new(l.x + 6, l.y + 6, l.width - 12, l.height - 12), p),
                ));
            }
        }
        None
    }
    fn carry_overshoot(&self, local_scale: f64, ri: usize, over: i32) -> i32 {
        if over <= 0 {
            return 0;
        }
        let remote_scale = scale_at(&self.remote_scale, ri);
        let speed = if self.speed == 0 { 100 } else { self.speed };
        let gain = (f64::from(speed) / 100.) * remote_scale / local_scale;
        (f64::from(over) * gain).round() as i32
    }
    #[allow(clippy::too_many_arguments)]
    fn entry_on(
        &self,
        local_scale: f64,
        local_mm: Option<(u16, u16)>,
        l: Rect,
        ri: usize,
        r: Rect,
        p: (i32, i32),
        (dx, dy): (i32, i32),
    ) -> Option<(i32, i32)> {
        let s = shared_seam(l, move_by(r, self.offset), 0)?;
        let rs = scale_at(&self.remote_scale, ri);
        let r_mm = mm_at(&self.remote_mm, ri);
        let (axis_ls, axis_rs) = seam_axis_rates(s.side, l, r, local_scale, rs, local_mm, r_mm);
        let (r_scaled_start, r_scaled_len, eff_start, eff_end) = match s.side {
            Side::Left | Side::Right => {
                let (rs_start, rs_len) = scaled_remote_span(
                    l.y,
                    l.height,
                    r.y + self.offset.1,
                    r.height,
                    axis_ls,
                    axis_rs,
                );
                (
                    rs_start,
                    rs_len,
                    l.y.max(rs_start),
                    l.bottom().min(rs_start + rs_len),
                )
            }
            Side::Top | Side::Bottom => {
                let (rs_start, rs_len) = scaled_remote_span(
                    l.x,
                    l.width,
                    r.x + self.offset.0,
                    r.width,
                    axis_ls,
                    axis_rs,
                );
                (
                    rs_start,
                    rs_len,
                    l.x.max(rs_start),
                    l.right().min(rs_start + rs_len),
                )
            }
        };
        let _ = r_scaled_len;
        let v = match s.side {
            Side::Left | Side::Right => p.1,
            _ => p.0,
        };
        if !(eff_start..eff_end).contains(&v) {
            return None;
        }
        if self.corners {
            let (start, end) = match s.side {
                Side::Left | Side::Right => (l.y, l.bottom()),
                _ => (l.x, l.right()),
            };
            let scaled_margin = (16. * local_scale).round() as i32;
            let margin = scaled_margin.min((eff_end - eff_start) / 4);
            if v < start + margin || v >= end - margin {
                return None;
            }
        }
        let x = map_to_remote(
            p.0,
            r.x,
            r.width,
            r_scaled_start,
            self.offset.0,
            axis_ls,
            axis_rs,
        );
        let y = map_to_remote(
            p.1,
            r.y,
            r.height,
            r_scaled_start,
            self.offset.1,
            axis_ls,
            axis_rs,
        );
        let entry = match s.side {
            Side::Left if p.0 <= l.x && dx < 0 => {
                let carry = self.carry_overshoot(local_scale, ri, l.x - p.0);
                ((r.right() - 3 - carry).max(r.x + 2), y)
            }
            Side::Right if p.0 >= l.right() - 1 && dx > 0 => {
                let carry = self.carry_overshoot(local_scale, ri, p.0 - (l.right() - 1));
                ((r.x + 2 + carry).min(r.right() - 3), y)
            }
            Side::Top if p.1 <= l.y && dy < 0 => {
                let carry = self.carry_overshoot(local_scale, ri, l.y - p.1);
                (x, (r.bottom() - 3 - carry).max(r.y + 2))
            }
            Side::Bottom if p.1 >= l.bottom() - 1 && dy > 0 => {
                let carry = self.carry_overshoot(local_scale, ri, p.1 - (l.bottom() - 1));
                (x, (r.y + 2 + carry).min(r.bottom() - 3))
            }
            _ => return None,
        };

        Some(entry)
    }
    fn cross_to(&self, to: &Routes, p: (i32, i32), delta: (i32, i32)) -> Option<(i32, i32)> {
        let (src_ri, &r) = self
            .remote
            .iter()
            .enumerate()
            .find(|(_, r)| contains(**r, p))?;
        let src_scale = scale_at(&self.remote_scale, src_ri);
        let src_mm = mm_at(&self.remote_mm, src_ri);
        let end = clamp(
            r,
            (p.0.saturating_add(delta.0), p.1.saturating_add(delta.1)),
        );
        let at = (end.0 + self.offset.0, end.1 + self.offset.1);
        let outward = (delta.0 - (end.0 - p.0), delta.1 - (end.1 - p.1));
        to.remote.iter().enumerate().find_map(|(ri, &tile)| {
            to.entry_on(
                src_scale,
                src_mm,
                move_by(r, self.offset),
                ri,
                tile,
                at,
                outward,
            )
        })
    }
    pub(crate) fn step(&self, p: (i32, i32), delta: (i32, i32), held: bool) -> Step {
        let next = (p.0.saturating_add(delta.0), p.1.saturating_add(delta.1));
        if self.remote.iter().any(|r| contains(*r, next)) {
            return Step::Move(next);
        }
        let Some((ri, &r)) = self
            .remote
            .iter()
            .enumerate()
            .find(|(_, r)| contains(**r, p))
        else {
            return Step::Move(p);
        };
        let end = clamp(r, next);
        if !held {
            let rs = scale_at(&self.remote_scale, ri);
            let r_mm = mm_at(&self.remote_mm, ri);
            for (li, &l) in self.local.iter().enumerate() {
                let Some(s) = shared_seam(l, move_by(r, self.offset), 0) else {
                    continue;
                };
                let ls = scale_at(&self.local_scale, li);
                let l_mm = mm_at(&self.local_mm, li);
                let (axis_ls, axis_rs) = seam_axis_rates(s.side, l, r, ls, rs, l_mm, r_mm);
                let (r_scaled_start, r_scaled_len, eff_start, eff_end) = match s.side {
                    Side::Left | Side::Right => {
                        let (rs_start, rs_len) = scaled_remote_span(
                            l.y,
                            l.height,
                            r.y + self.offset.1,
                            r.height,
                            axis_ls,
                            axis_rs,
                        );
                        (
                            rs_start,
                            rs_len,
                            l.y.max(rs_start),
                            l.bottom().min(rs_start + rs_len),
                        )
                    }
                    Side::Top | Side::Bottom => {
                        let (rs_start, rs_len) = scaled_remote_span(
                            l.x,
                            l.width,
                            r.x + self.offset.0,
                            r.width,
                            axis_ls,
                            axis_rs,
                        );
                        (
                            rs_start,
                            rs_len,
                            l.x.max(rs_start),
                            l.right().min(rs_start + rs_len),
                        )
                    }
                };
                let _ = r_scaled_len;
                let at_x =
                    map_to_local(end.0, r.x, r_scaled_start, self.offset.0, axis_ls, axis_rs);
                let at_y =
                    map_to_local(end.1, r.y, r_scaled_start, self.offset.1, axis_ls, axis_rs);
                let v_local = match s.side {
                    Side::Left | Side::Right => at_y,
                    _ => at_x,
                };
                if !(eff_start..eff_end).contains(&v_local) {
                    continue;
                }
                let landing_x = if (ls - rs).abs() < 1e-6 {
                    next.0.saturating_add(self.offset.0)
                } else if s.side == Side::Left {
                    l.x + (f64::from(next.0 - r.right()) * ls / rs).round() as i32
                } else {
                    l.right() - 1 + (f64::from(next.0 - r.x) * ls / rs).round() as i32
                };
                let landing_y = if (ls - rs).abs() < 1e-6 {
                    next.1.saturating_add(self.offset.1)
                } else if s.side == Side::Top {
                    l.y + (f64::from(next.1 - r.bottom()) * ls / rs).round() as i32
                } else {
                    l.bottom() - 1 + (f64::from(next.1 - r.y) * ls / rs).round() as i32
                };
                let point = match s.side {
                    Side::Left if next.0 >= r.right() => ((l.x + 1).max(landing_x), at_y),
                    Side::Right if next.0 < r.x => ((l.right() - 2).min(landing_x), at_y),
                    Side::Top if next.1 >= r.bottom() => (at_x, (l.y + 1).max(landing_y)),
                    Side::Bottom if next.1 < r.y => (at_x, (l.bottom() - 2).min(landing_y)),
                    _ => continue,
                };
                return Step::Return {
                    back: clamp(l, point),
                    edge: end,
                };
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
            ..Default::default()
        };
        assert!(a.enter((-1, 299), (1, 0)).is_none());
        assert_eq!(a.enter((-1, 300), (1, 0)).unwrap().0, (2, 0));
        assert_eq!(
            a.step((0, 299), (-4, 0), false),
            Step::Return {
                back: (-4, 599),
                edge: (0, 299)
            }
        );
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
            ..Default::default()
        };
        assert_eq!(r.enter((83, 500), (100, 0)).unwrap().0, (2003, 300));
        assert_eq!(r.enter((83, 10), (100, 0)), None);
        assert!(r.blocked((83, 10)));
        assert_eq!(r.visible_point((83, 10)), (-1, 10));
        assert!(!r.accepts(1080, 500));
        assert_eq!(
            r.step((1922, 300), (-30, 0), false),
            Step::Return {
                back: (-28, 500),
                edge: (1920, 300)
            }
        );
    }
    #[test]
    fn parking_is_exclusive_and_cleared_on_new_focus_or_local_motion() {
        let focus = Focus::default();
        let a = crate::StopHandle::new();
        let b = crate::StopHandle::new();
        focus.park(&a);
        assert!(focus.parked_by(&a) && !focus.parked_by(&b));
        let _lease = focus.acquire().unwrap();
        assert!(!focus.parked_by(&a));
        focus.park(&b);
        focus.forget(&a);
        assert!(focus.parked_by(&b));
        focus.unpark();
        assert!(!focus.parked_by(&b));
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

// Windows reports physical pixels, macOS points. Retain fractional motion
// across samples so slow one-pixel movements survive downscaling.
#[derive(Default)]
pub(crate) struct Motion {
    gain: f64,
    remainder: [f64; 2],
}
impl Motion {
    pub fn start(routes: &Routes, back: (i32, i32)) -> Self {
        let scale = routes
            .local
            .iter()
            .position(|r| contains(*r, back))
            .and_then(|i| routes.local_scale.get(i))
            .copied()
            .unwrap_or(1.);
        let speed = if routes.speed == 0 { 100 } else { routes.speed };
        Self {
            gain: f64::from(speed) / 100. / scale.clamp(1., 4.),
            ..Self::default()
        }
    }
    pub fn scale(&mut self, routes: &Routes, p: (i32, i32), d: (i32, i32)) -> (i32, i32) {
        let gain = self.gain
            * routes
                .remote
                .iter()
                .position(|r| contains(*r, p))
                .and_then(|i| routes.remote_scale.get(i))
                .copied()
                .unwrap_or(1.)
                .clamp(1., 4.);
        let mut axis = |i: usize, v: i32| {
            let value = f64::from(v) * gain + self.remainder[i];
            self.remainder[i] = value - value.trunc();
            value.trunc() as i32
        };
        (axis(0, d.0), axis(1, d.1))
    }
}
#[test]
fn corners_and_fractional_motion() {
    let mut r = Routes::single(
        Screen {
            width: 800,
            height: 600,
        },
        Screen {
            width: 800,
            height: 600,
        },
        Edge::Right,
    );
    r.corners = true;
    assert!(r.enter((799, 5), (1, 0)).is_none());
    assert!(r.enter((799, 20), (1, 0)).is_some());
    // At 2.0x DPI, the 16pt corner guard scales to 32 physical pixels.
    r.local_scale = vec![2.];
    assert!(r.enter((799, 20), (1, 0)).is_none());
    assert!(r.enter((799, 36), (1, 0)).is_some());
    r.remote_scale = vec![1.5];
    let mut m = Motion::start(&r, (500, 100));
    let samples: Vec<_> = (0..4).map(|_| m.scale(&r, (50, 50), (1, -1))).collect();
    assert_eq!(samples.iter().map(|p| p.0).sum::<i32>(), 3);
    assert_eq!(samples.iter().map(|p| p.1).sum::<i32>(), -3);
}

#[test]
fn remote_seams_require_visible_contact_and_outward_motion() {
    let screen = Screen {
        width: 800,
        height: 600,
    };
    let b = Routes::single(screen, screen, Edge::Left);
    let mut c = b.clone();
    c.offset = (-600, -600);
    assert_eq!(b.cross_to(&c, (199, 0), (0, -5)), None);
    assert_eq!(b.cross_to(&c, (200, 0), (0, -5)), Some((0, 597)));
    assert_eq!(b.cross_to(&c, (200, 1), (0, -1)), None);
    assert_eq!(c.cross_to(&b, (20, 599), (0, 4)), Some((220, 2)));
    c.offset.1 -= 1;
    assert_eq!(b.cross_to(&c, (200, 0), (0, -5)), None);
    c.offset.1 += 1;
    c.corners = true;
    assert_eq!(b.cross_to(&c, (799, 0), (0, -5)), None);
    c.remote.clear();
    assert_eq!(b.cross_to(&c, (250, 0), (0, -5)), None);
}

impl Routes {
    // A temporary native drop target is offered only near a shared seam.
    // Keep it stationary during the gesture so the OS drag doesn't lose it.
    pub(crate) fn drop_zone(&self, p: (i32, i32)) -> Option<Rect> {
        let p = self.visible_point(p);
        for (index, &l) in self.local.iter().enumerate() {
            if !contains(l, p) {
                continue;
            }
            let scale = self
                .local_scale
                .get(index)
                .copied()
                .unwrap_or(1.)
                .clamp(1., 4.);
            let l_mm = mm_at(&self.local_mm, index);
            let strip = ((36. * scale) as i32).min(l.width).min(l.height);
            let span = ((240. * scale) as i32).min(l.width).min(l.height);
            for (ri, &r) in self.remote.iter().enumerate() {
                let Some(s) = shared_seam(l, move_by(r, self.offset), 0) else {
                    continue;
                };
                let (edge, delta, gap, w, h) = match s.side {
                    Side::Left => ((l.x, p.1), (-1, 0), p.0 - l.x, strip, span),
                    Side::Right => (
                        (l.right() - 1, p.1),
                        (1, 0),
                        l.right() - 1 - p.0,
                        strip,
                        span,
                    ),
                    Side::Top => ((p.0, l.y), (0, -1), p.1 - l.y, span, strip),
                    Side::Bottom => (
                        (p.0, l.bottom() - 1),
                        (0, 1),
                        l.bottom() - 1 - p.1,
                        span,
                        strip,
                    ),
                };
                if gap > (160. * scale) as i32
                    || self.entry_on(scale, l_mm, l, ri, r, edge, delta).is_none()
                {
                    continue;
                }
                let x = (edge.0 - w / 2).clamp(l.x, l.right() - w);
                let y = (edge.1 - h / 2).clamp(l.y, l.bottom() - h);
                return Some(Rect::new(x, y, w, h));
            }
        }
        None
    }
}
#[test]
fn file_drop_target_tracks_only_adjacent_visible_edges() {
    let screen = Screen {
        width: 800,
        height: 600,
    };
    let mut r = Routes::single(screen, screen, Edge::Right);
    r.offset.1 = 200;
    assert!(r.drop_zone((799, 100)).is_none());
    assert!(r.drop_zone((300, 300)).is_none());
    let zone = r.drop_zone((790, 300)).unwrap();
    assert_eq!(zone.right(), 800);
    assert!(contains(zone, (799, 300)));
    r.remote.clear();
    assert!(r.drop_zone((799, 300)).is_none());
}

#[test]
fn fast_flick_resting_push_and_overshoot_carry_over() {
    // Windows 4K at 200% scale on the right, macOS 1440x900 (1x points) on the left.
    let mut r = Routes {
        local: vec![Rect::new(0, 0, 3840, 2160)],
        local_scale: vec![2.0],
        remote: vec![Rect::new(0, 0, 1440, 900)],
        remote_scale: vec![1.0],
        offset: (-1440, 0),
        ..Default::default()
    };

    // Resting at the left edge with zero delta must not cross.
    assert_eq!(r.enter((0, 300), (0, 0)), None);

    // Resting at x = 0 then nudging 1px left (Windows unclipped pt = -1, cur = 0 -> dx = -1).
    // With Windows at 2.0x and macOS at 1.0x, y = 300 physical px maps to y = 150 logical pt.
    let (entry, back) = r.enter((-1, 300), (-1, 0)).expect("resting push crosses");
    assert_eq!(entry, (1440 - 3 - 1, 150));
    assert_eq!(back, (6, 300));

    // Fast flick overshooting 20 physical px past x = 0 carries 10pt (20 / 2.0) into macOS.
    let (entry, _) = r.enter((-20, 300), (-30, 0)).expect("fast flick crosses");
    assert_eq!(entry, (1440 - 3 - 10, 150));

    // Huge flick is clamped safely inside the remote display so it cannot exit immediately.
    let (entry, _) = r
        .enter((-5000, 300), (-5000, 0))
        .expect("huge flick clamped");
    assert_eq!(entry, (2, 150));

    // Right-edge fast flick works symmetrically.
    r.offset = (3840, 0);
    let (entry, _) = r
        .enter((3839 + 20, 300), (30, 0))
        .expect("right fast flick crosses");
    assert_eq!(entry, (2 + 10, 150));
}

#[test]
fn mixed_dpi_4k_windows_and_retina_mac_share_full_seam_without_jumps() {
    // 27" 4K Windows (3840x2160 @ 200%) on the left, 27" 4K macOS (1920x1080 @ 1x logical)
    // auto-placed centered on the right at offset (3840, 540).
    let win_to_mac = Routes {
        local: vec![Rect::new(0, 0, 3840, 2160)],
        local_scale: vec![2.0],
        remote: vec![Rect::new(0, 0, 1920, 1080)],
        remote_scale: vec![1.0],
        offset: (3840, 540),
        ..Default::default()
    };
    // Top quarter (y = 100) and bottom quarter (y = 2000) must cross cleanly, not hit a dead wall.
    assert_eq!(win_to_mac.enter((3839, 100), (2, 0)).unwrap().0, (2, 50));
    assert_eq!(win_to_mac.enter((3839, 540), (2, 0)).unwrap().0, (2, 270));
    assert_eq!(win_to_mac.enter((3839, 2000), (2, 0)).unwrap().0, (2, 1000));
    // Returning from macOS at y = 270 lands back at Windows y = 540 (zero vertical jump).
    assert_eq!(
        win_to_mac.step((1, 270), (-4, 0), false),
        Step::Return {
            back: (3833, 540),
            edge: (0, 270)
        }
    );

    // Reverse direction: macOS local (1920x1080 @ 1x) with Windows remote (3840x2160 @ 2x)
    // auto-placed centered on the right at offset (1920, -540).
    let mac_to_win = Routes {
        local: vec![Rect::new(0, 0, 1920, 1080)],
        local_scale: vec![1.0],
        remote: vec![Rect::new(0, 0, 3840, 2160)],
        remote_scale: vec![2.0],
        offset: (1920, -540),
        ..Default::default()
    };
    assert_eq!(mac_to_win.enter((1919, 0), (1, 0)).unwrap().0, (2, 0));
    assert_eq!(mac_to_win.enter((1919, 540), (1, 0)).unwrap().0, (2, 1080));
    assert_eq!(
        mac_to_win.step((1, 100), (-4, 0), false),
        Step::Return {
            back: (1917, 50),
            edge: (0, 100)
        }
    );
}

#[test]
fn multi_monitor_local_crossing_does_not_hijack_to_remote() {
    // Two side-by-side local monitors: L1 [0..1920) and L2 [1920..3840).
    // Remote sits on the right of L1 only in the upper overhang above L2 (y: 0..400),
    // while L2 starts at y = 400. Moving from L1 into L2 must stay local.
    let r = Routes {
        local: vec![
            Rect::new(0, 0, 1920, 1080),
            Rect::new(1920, 400, 1920, 1080),
        ],
        remote: vec![Rect::new(0, 0, 1440, 400)],
        offset: (1920, 0),
        ..Default::default()
    };

    // Crossing from L1 into L2 at y = 500 stays local.
    assert_eq!(r.enter((1930, 500), (20, 0)), None);
    // Crossing the exposed upper seam above L2 at y = 200 enters the remote display.
    let (entry, _) = r.enter((1930, 200), (20, 0)).expect("exposed seam crosses");
    assert_eq!(entry, (2 + 11, 200));
}

#[test]
fn edid_physical_mm_aligns_mismatched_screen_sizes_round_trip() {
    // 14" MacBook Pro (1512x982 logical, 302x196 mm) on the left, bottom-aligned with
    // a 32" 4K Windows monitor (3840x2160 @ 200%, 708x398 mm) on the right.
    // Bottom-aligned raw offset: y = 982 - 2160 = -1178.
    let mac_to_win = Routes {
        local: vec![Rect::new(0, 0, 1512, 982)],
        local_scale: vec![1.0],
        local_mm: vec![Some((302, 196))],
        remote: vec![Rect::new(0, 0, 3840, 2160)],
        remote_scale: vec![2.0],
        remote_mm: vec![Some((708, 398))],
        offset: (1512, 982 - 2160),
        ..Default::default()
    };

    // Crossing at the very top of the 14" laptop (196 mm above bottom) should land
    // ~196 mm above the bottom of the 32" monitor: 2160 * (1 - 196/398) ≈ 1096 px.
    let (top_entry, _) = mac_to_win.enter((1511, 0), (2, 0)).expect("top crosses");
    assert!((top_entry.1 - 1096).abs() <= 2, "got y={}", top_entry.1);

    // Crossing at the bottom of the 14" laptop lands at the bottom of the 32" monitor.
    let (bot_entry, _) = mac_to_win
        .enter((1511, 981), (2, 0))
        .expect("bottom crosses");
    assert!((bot_entry.1 - 2159).abs() <= 2, "got y={}", bot_entry.1);

    // Round-trip back from the 32" monitor at y = top_entry.1 returns to y ≈ 0 on MacBook.
    match mac_to_win.step((1, top_entry.1), (-4, 0), false) {
        Step::Return { back, .. } => assert!(back.1 <= 2, "got back.y={}", back.1),
        other => panic!("expected Return, got {other:?}"),
    }

    // Upper half of the 32" monitor (y = 200, well above the 14" laptop's physical top)
    // does NOT falsely return onto the laptop.
    assert!(matches!(
        mac_to_win.step((1, 200), (-4, 0), false),
        Step::Move(_)
    ));
}

#[test]
fn edid_physical_mm_aligns_top_bottom_width_and_falls_back_when_missing() {
    // Top-bottom stacked: 27" 4K Mac (1920x1080 logical, 598x336 mm) above
    // a 32" 4K Win (3840x2160 @ 200%, 708x398 mm), left-aligned at offset (0, 1080).
    let stacked = Routes {
        local: vec![Rect::new(0, 0, 1920, 1080)],
        local_scale: vec![1.0],
        local_mm: vec![Some((598, 336))],
        remote: vec![Rect::new(0, 0, 3840, 2160)],
        remote_scale: vec![2.0],
        remote_mm: vec![Some((708, 398))],
        offset: (0, 1080),
        ..Default::default()
    };
    // Crossing at the right edge of the 27" monitor (598 mm from left) lands at
    // 598 / 708 * 3840 ≈ 3243 px on the 32" monitor (NOT 3839 px!).
    let (entry, _) = stacked.enter((1919, 1079), (0, 2)).expect("bottom crosses");
    assert!((entry.0 - 3242).abs() <= 3, "got x={}", entry.0);

    // Invalid/missing EDID falls back cleanly to DPI scaling (1919 * 2 = 3838).
    let fallback = Routes {
        local_mm: vec![Some((0, 0))],
        remote_mm: vec![None],
        ..stacked
    };
    let (fb_entry, _) = fallback
        .enter((1919, 1079), (0, 2))
        .expect("fallback crosses");
    assert_eq!(fb_entry.0, 3838);
}
