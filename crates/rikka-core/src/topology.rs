//! Pure 2D display topology math: bounding boxes, canvas fit, edge snapping,
//! overlap prevention, and shared crossing-seam derivation.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub const fn translated(self, x: i32, y: i32) -> Self {
        Self {
            x,
            y,
            width: self.width,
            height: self.height,
        }
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }

    pub fn union(self, other: Self) -> Self {
        let min_x = self.x.min(other.x);
        let min_y = self.y.min(other.y);
        let max_x = self.right().max(other.right());
        let max_y = self.bottom().max(other.bottom());
        Self::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Shared crossing segment on `from`'s edge where the cursor transitions into `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seam {
    pub side: Side,
    pub start: i32,
    pub end: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasTransform {
    pub scale: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

impl CanvasTransform {
    /// Fits all visible display rectangles into a canvas while preserving exact aspect ratios.
    pub fn fit(rects: &[Rect], canvas_w: f32, canvas_h: f32, padding: f32) -> Self {
        let Some(first) = rects.first().copied() else {
            return Self {
                scale: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
            };
        };
        let bounds = rects.iter().copied().fold(first, Rect::union);
        let avail_w = (canvas_w - padding * 2.0).max(40.0);
        let avail_h = (canvas_h - padding * 2.0).max(40.0);
        let bw = (bounds.width.max(1)) as f32;
        let bh = (bounds.height.max(1)) as f32;
        let scale = (avail_w / bw).min(avail_h / bh).max(0.0001);
        let drawn_w = bw * scale;
        let drawn_h = bh * scale;
        let offset_x = (canvas_w - drawn_w) * 0.5 - bounds.x as f32 * scale;
        let offset_y = (canvas_h - drawn_h) * 0.5 - bounds.y as f32 * scale;
        Self {
            scale,
            offset_x,
            offset_y,
        }
    }

    pub fn to_canvas(self, rect: Rect) -> (f32, f32, f32, f32) {
        (
            self.offset_x + rect.x as f32 * self.scale,
            self.offset_y + rect.y as f32 * self.scale,
            (rect.width as f32 * self.scale).max(24.0),
            (rect.height as f32 * self.scale).max(18.0),
        )
    }

    pub fn delta_to_world(self, dx: f32, dy: f32) -> (i32, i32) {
        let inv = if self.scale > 0.0001 {
            1.0 / self.scale
        } else {
            1.0
        };
        ((dx * inv).round() as i32, (dy * inv).round() as i32)
    }
}

/// Returns the shared seam between `from` and `to` if they touch within `tolerance`
/// and share a positive overlap on the perpendicular axis.
pub fn shared_seam(from: Rect, to: Rect, tolerance: i32) -> Option<Seam> {
    let y_start = from.y.max(to.y);
    let y_end = from.bottom().min(to.bottom());
    if y_end > y_start {
        if (from.right() - to.x).abs() <= tolerance {
            return Some(Seam {
                side: Side::Right,
                start: y_start,
                end: y_end,
            });
        }
        if (to.right() - from.x).abs() <= tolerance {
            return Some(Seam {
                side: Side::Left,
                start: y_start,
                end: y_end,
            });
        }
    }
    let x_start = from.x.max(to.x);
    let x_end = from.right().min(to.right());
    if x_end > x_start {
        if (from.bottom() - to.y).abs() <= tolerance {
            return Some(Seam {
                side: Side::Bottom,
                start: x_start,
                end: x_end,
            });
        }
        if (to.bottom() - from.y).abs() <= tolerance {
            return Some(Seam {
                side: Side::Top,
                start: x_start,
                end: x_end,
            });
        }
    }
    None
}

fn align_axis(val: i32, len: i32, a_start: i32, a_len: i32, threshold: i32) -> i32 {
    let candidates = [
        a_start,                     // align start-to-start (top or left)
        a_start + a_len - len,       // align end-to-end (bottom or right)
        a_start + (a_len - len) / 2, // align centers
    ];
    for c in candidates {
        if (val - c).abs() <= threshold {
            return c;
        }
    }
    val
}

fn clamp_overlap(val: i32, len: i32, a_start: i32, a_len: i32) -> i32 {
    let min_overlap = (len.min(a_len) / 4).max(1);
    let min_v = a_start - len + min_overlap;
    let max_v = a_start + a_len - min_overlap;
    if min_v <= max_v {
        val.clamp(min_v, max_v)
    } else {
        a_start
    }
}

/// Snaps `moving` cleanly to the nearest non-overlapping edge of `anchors`,
/// allowing free perpendicular alignment with subtle top/center/bottom snapping.
pub fn snap_position(moving: Rect, anchors: &[Rect], align_threshold: i32) -> (i32, i32) {
    if anchors.is_empty() {
        return (moving.x, moving.y);
    }
    let mut best: Option<(i64, i32, i32)> = None;
    for &a in anchors {
        let clamped_y = clamp_overlap(moving.y, moving.height, a.y, a.height);
        let snapped_y = align_axis(clamped_y, moving.height, a.y, a.height, align_threshold);
        let clamped_x = clamp_overlap(moving.x, moving.width, a.x, a.width);
        let snapped_x = align_axis(clamped_x, moving.width, a.x, a.width, align_threshold);

        let candidates = [
            (a.x - moving.width, snapped_y),  // Left of anchor
            (a.right(), snapped_y),           // Right of anchor
            (snapped_x, a.y - moving.height), // Top of anchor
            (snapped_x, a.bottom()),          // Bottom of anchor
        ];
        for (cx, cy) in candidates {
            let placed = moving.translated(cx, cy);
            if anchors.iter().any(|other| placed.intersects(*other)) {
                continue;
            }
            let dx = i64::from(cx - moving.x);
            let dy = i64::from(cy - moving.y);
            let dist_sq = dx * dx + dy * dy;
            if best.is_none_or(|(b_dist, _, _)| dist_sq < b_dist) {
                best = Some((dist_sq, cx, cy));
            }
        }
    }
    best.map(|(_, x, y)| (x, y)).unwrap_or((moving.x, moving.y))
}

/// Computes a clean non-overlapping position adjacent to `anchor` on `side`.
pub fn auto_place(size: (i32, i32), side: Side, anchor: Rect, occupied: &[Rect]) -> (i32, i32) {
    let (w, h) = size;
    let initial = match side {
        Side::Left => (anchor.x - w, anchor.y + (anchor.height - h) / 2),
        Side::Right => (anchor.right(), anchor.y + (anchor.height - h) / 2),
        Side::Top => (anchor.x + (anchor.width - w) / 2, anchor.y - h),
        Side::Bottom => (anchor.x + (anchor.width - w) / 2, anchor.bottom()),
    };
    let mut candidate = Rect::new(initial.0, initial.1, w, h);
    for _ in 0..8 {
        if !occupied.iter().any(|o| candidate.intersects(*o)) {
            return (candidate.x, candidate.y);
        }
        match side {
            Side::Left => candidate.x -= w,
            Side::Right => candidate.x += w,
            Side::Top => candidate.y -= h,
            Side::Bottom => candidate.y += h,
        }
    }
    (candidate.x, candidate.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_right_edge_and_aligns_bottom() {
        let local = Rect::new(0, 0, 2560, 1440);
        // Dragged a 1440x900 laptop near the bottom-right of the 2560x1440 monitor.
        let moving = Rect::new(2520, 520, 1440, 900);
        let (x, y) = snap_position(moving, &[local], 80);
        assert_eq!(x, 2560);
        assert_eq!(y, 540); // 540 + 900 == 1440 (bottom-aligned)
        let seam = shared_seam(local, moving.translated(x, y), 2).unwrap();
        assert_eq!(
            seam,
            Seam {
                side: Side::Right,
                start: 540,
                end: 1440
            }
        );
    }

    #[test]
    fn snaps_to_top_edge_without_overlap() {
        let local = Rect::new(0, 0, 1920, 1080);
        let moving = Rect::new(20, -1040, 1920, 1080);
        let (x, y) = snap_position(moving, &[local], 60);
        assert_eq!((x, y), (0, -1080));
        assert!(!local.intersects(moving.translated(x, y)));
        assert_eq!(
            shared_seam(local, moving.translated(x, y), 2),
            Some(Seam {
                side: Side::Top,
                start: 0,
                end: 1920
            })
        );
    }

    #[test]
    fn avoids_overlapping_third_monitor() {
        let local = Rect::new(0, 0, 1920, 1080);
        let right = Rect::new(1920, 0, 1920, 1080);
        let third = Rect::new(1800, 100, 1920, 1080);
        let (x, y) = snap_position(third, &[local, right], 60);
        let placed = third.translated(x, y);
        assert!(!placed.intersects(local));
        assert!(!placed.intersects(right));
    }

    #[test]
    fn physical_panels_use_available_canvas_width() {
        let a = Rect::new(0, 0, 598, 336);
        let b = Rect::new(598, 0, 598, 336);
        let tf = CanvasTransform::fit(&[a, b], 776., 264., 22.);
        let (x, _, w, _) = tf.to_canvas(a);
        assert!((x - 22.).abs() < 0.01 && (w - 366.).abs() < 0.01);
        assert_eq!(tf.delta_to_world(w, 0.), (598, 0));
    }

    #[test]
    fn canvas_fit_preserves_aspect_and_centers() {
        let a = Rect::new(0, 0, 2560, 1440);
        let b = Rect::new(2560, 540, 1440, 900);
        let tf = CanvasTransform::fit(&[a, b], 560.0, 280.0, 20.0);
        let (ax, ay, aw, ah) = tf.to_canvas(a);
        let (bx, by, bw, bh) = tf.to_canvas(b);
        assert!(ax >= 19.0 && ay >= 19.0);
        assert!((ax + aw - bx).abs() < 1.0);
        assert!((ay + ah - (by + bh)).abs() < 1.0);
        assert!(bw < aw && bh < ah);
    }
}
