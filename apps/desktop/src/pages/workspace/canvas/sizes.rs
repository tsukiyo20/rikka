//! Project pointer rectangles to physical space for editing. Only pointer
//! coordinates leave the canvas. Computer groups and their panels use the same map.
use rikka_core::topology::{self, Rect, Side};
use rikka_session::DisplayInfo;

#[derive(Clone, Copy, Debug)]
pub(super) struct Pair {
    pub logical: Rect,
    pub visual: Rect,
}

pub(super) fn size(d: &DisplayInfo) -> (i32, i32) {
    if let Some((w, h)) = d.oriented_mm() {
        return (w.into(), h.into());
    }
    // Unknown diagonal: preserve aspect ratio without inventing a measurement label.
    let scale = 600. / (d.width as f64).hypot(d.height as f64).max(1.);
    (
        ((d.width as f64 * scale).round() as i32).max(1),
        ((d.height as f64 * scale).round() as i32).max(1),
    )
}

pub(super) fn label(d: &DisplayInfo, os: &str) -> String {
    if let Some((w, h)) = d.oriented_mm() {
        format!(
            "{:.1}″ · {w}×{h} mm",
            f64::from(w).hypot(f64::from(h)) / 25.4
        )
    } else {
        super::super::format_resolution(d, os)
    }
}

// An offset toward the far end consumes the anchor's span. In the other
// direction it consumes the moving screen's span. Swapping endpoints negates it.
fn offset(delta: i32, a: i32, b: i32, to_a: i32, to_b: i32) -> i32 {
    if delta == 0 {
        return 0;
    }
    if delta == a - b && to_a != to_b {
        return to_a - to_b;
    }
    if (delta * 2 - (a - b)).abs() <= 1 && to_a != to_b {
        return (to_a - to_b) / 2;
    }
    let (span, target) = if delta > 0 { (a, to_a) } else { (b, to_b) };
    let v = (delta as f64 * target as f64 / span.max(1) as f64).round() as i32;
    if delta.abs() < span {
        v.clamp(1 - target, target - 1)
    } else {
        v
    }
}

fn project(anchor: Rect, panel: Rect, dest: Rect, size: Rect) -> Rect {
    let x = dest.x
        + offset(
            panel.x - anchor.x,
            anchor.width,
            panel.width,
            dest.width,
            size.width,
        );
    let y = dest.y
        + offset(
            panel.y - anchor.y,
            anchor.height,
            panel.height,
            dest.height,
            size.height,
        );
    match topology::shared_seam(anchor, panel, 0).map(|s| s.side) {
        Some(Side::Left) => size.translated(dest.x - size.width, y),
        Some(Side::Right) => size.translated(dest.right(), y),
        Some(Side::Top) => size.translated(x, dest.y - size.height),
        Some(Side::Bottom) => size.translated(x, dest.bottom()),
        None => size.translated(x, y),
    }
}

pub(super) fn layout(raw: &[Rect], sizes: &[(i32, i32)]) -> Vec<Rect> {
    let mut result: Vec<_> = sizes.iter().map(|&(w, h)| Rect::new(0, 0, w, h)).collect();
    if raw.is_empty() {
        return result;
    }
    let mut done = vec![0];
    let mut remaining: Vec<_> = (1..raw.len()).collect();
    while !remaining.is_empty() {
        // Follow real seams before placing disconnected groups, independent of peer order.
        let (i, j) = done
            .iter()
            .flat_map(|&i| remaining.iter().map(move |&j| (i, j)))
            .min_by_key(|&(i, j)| {
                let (a, b) = (raw[i], raw[j]);
                let overlap = topology::shared_seam(a, b, 0).map_or(0, |s| s.end - s.start);
                let gap = (a.x - b.right()).max(b.x - a.right()).max(0)
                    + (a.y - b.bottom()).max(b.y - a.bottom()).max(0);
                (gap, -overlap)
            })
            .unwrap();
        let mut next = project(raw[i], raw[j], result[i], result[j]);
        let anchors: Vec<_> = done.iter().map(|&k| result[k]).collect();
        if anchors.iter().any(|a| a.intersects(next)) {
            let (x, y) = topology::snap_position(next, &anchors, 0);
            next = next.translated(x, y);
        }
        result[j] = next;
        done.push(j);
        remaining.retain(|&k| k != j);
    }
    result
}

pub(super) fn commit(visual: Rect, logical: Rect, anchors: &[Pair]) -> Rect {
    let Some(a) = anchors
        .iter()
        .max_by_key(|a| topology::shared_seam(a.visual, visual, 0).map_or(0, |s| s.end - s.start))
    else {
        return logical;
    };
    let projected = project(a.visual, visual, a.logical, logical);
    let targets: Vec<_> = anchors.iter().map(|a| a.logical).collect();
    let (x, y) = topology::snap_position(projected, &targets, 0);
    logical.translated(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portrait_and_landscape_keep_real_size_and_drag_to_all_sides() {
        let mac = Rect::new(0, 0, 1080, 1920);
        let win = Rect::new(1080, 0, 3840, 2160);
        let r = layout(&[mac, win], &[(341, 591), (702, 389)]);
        assert_eq!(r[1], Rect::new(341, 0, 702, 389));
        for (x, y, lx, ly) in [
            (341, 0, 1080, 0),
            (-702, 0, -3840, 0),
            (0, 591, 0, 1920),
            (0, -389, 0, -2160),
            (341, 197, 1080, 640),
        ] {
            let p = commit(
                r[1].translated(x, y),
                win,
                &[Pair {
                    logical: mac,
                    visual: r[0],
                }],
            );
            assert_eq!((p.x, p.y), (lx, ly));
        }
    }
    #[test]
    fn handles_chains_in_reverse_order() {
        let r = layout(
            &[
                Rect::new(0, 0, 100, 100),
                Rect::new(300, 0, 100, 100),
                Rect::new(100, 0, 200, 100),
            ],
            &[(50, 80), (70, 80), (90, 60)],
        );
        assert_eq!(r[1].x, 140);
        assert_eq!(r[2].x, 50);
    }
}
