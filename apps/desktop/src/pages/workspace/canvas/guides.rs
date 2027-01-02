//! A seam marks a crossing zone, independent of focus.
use super::*;
use topology::{Seam, Side};

fn overlay(x: f32, y: f32, w: f32, h: f32) -> View {
    view()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .pointer_events(nsh_core::PointerEvents::None)
}
pub(super) fn seam_view(r: Rect, seam: Seam, tf: CanvasTransform) -> View {
    let len = (seam.end - seam.start) as f32 * tf.scale;
    let (x, y, vertical) = match seam.side {
        Side::Left => (r.x, seam.start, true),
        Side::Right => (r.right(), seam.start, true),
        Side::Top => (seam.start, r.y, false),
        Side::Bottom => (seam.start, r.bottom(), false),
    };
    let (cx, cy, _, _) = tf.to_canvas(Rect::new(x, y, 1, 1));
    let (dx, dy) = if vertical { (0., len) } else { (len, 0.) };
    overlay(
        cx - if vertical { 1.5 } else { 0. },
        cy - if vertical { 0. } else { 1.5 },
        dx.max(3.),
        dy.max(3.),
    )
    .rounded(px(2.))
    .bg(theme::seam_glow())
}
pub(super) fn landing(r: Rect, start: Rect, anchors: &[Rect], tf: CanvasTransform) -> View {
    let (x, y, w, h) = tf.to_canvas(r);
    let mut layer = view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            overlay(x, y, w, h)
                .rounded(px(10.))
                .bg(theme::accent_tint())
                .border_2()
                .border_color(theme::accent()),
        );
    for &a in anchors {
        if a != start
            && let Some(seam) = topology::shared_seam(a, r, 0)
        {
            layer = layer.child(seam_view(a, seam, tf));
            let (ax, ay, aw, ah) = tf.to_canvas(a);
            let vertical = matches!(seam.side, Side::Left | Side::Right);
            for f in [0., 1., 0.5] {
                let gap = if vertical {
                    (ay + ah * f) - (y + h * f)
                } else {
                    (ax + aw * f) - (x + w * f)
                };
                if gap.abs() < 0.5 {
                    let guide = if vertical {
                        overlay(ax.min(x) - 5., ay + ah * f - 0.5, w + aw + 10., 1.)
                    } else {
                        overlay(ax + aw * f - 0.5, ay.min(y) - 5., 1., h + ah + 10.)
                    };
                    layer = layer.child(guide.bg(theme::accent()).opacity(0.78));
                    if f == 0.
                        && (if vertical {
                            (ah - h).abs()
                        } else {
                            (aw - w).abs()
                        }) < 0.5
                    {
                        continue;
                    }
                    break;
                }
            }
        }
    }
    layer
}
