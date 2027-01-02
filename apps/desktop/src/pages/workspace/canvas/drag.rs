//! Peer pan gestures. Preview and commit use the same snapping rule.
use super::{
    CanvasState,
    geometry::{PlacedPeer, derive_edge},
    sizes::{self, Pair},
};
use crate::pages::devices::Dispatcher;
use nsh_core::{element::PanEvent, prelude::*};
use rikka_core::topology::{self, CanvasTransform, Rect};
use rikka_session::Command;

fn snapped(start: Rect, dx: i32, dy: i32, targets: &[Rect], tf: CanvasTransform) -> Rect {
    let moved = start.translated(start.x + dx, start.y + dy);
    let (x, y) = topology::snap_position(moved, targets, (10. / tf.scale) as i32);
    let initial = moved.translated(x, y);
    // Prefer the nearest alignment when similar-sized screens put several
    // magnets inside the same 10-point radius. Never overlap another peer.
    let mut best = None;
    for &a in targets {
        let Some(seam) = topology::shared_seam(a, initial, 0) else {
            continue;
        };
        let vertical = matches!(seam.side, topology::Side::Left | topology::Side::Right);
        let (origin, delta, raw) = if vertical {
            (a.y, a.height - moved.height, moved.y)
        } else {
            (a.x, a.width - moved.width, moved.x)
        };
        for pos in [origin, origin + delta / 2, origin + delta] {
            let distance = raw.abs_diff(pos);
            if distance as f32 * tf.scale > 10. || best.is_some_and(|(d, _)| distance >= d) {
                continue;
            }
            let rect = if vertical {
                initial.translated(x, pos)
            } else {
                initial.translated(pos, y)
            };
            if !targets.iter().any(|t| rect.intersects(*t)) {
                best = Some((distance, rect));
            }
        }
    }
    best.map_or(initial, |(_, r)| r)
}
pub(super) fn group(
    p: &PlacedPeer<'_>,
    local_bounds: Pair,
    peers: &[PlacedPeer<'_>],
    tf: CanvasTransform,
    state: CanvasState,
    dispatch: Dispatcher,
) -> View {
    let CanvasState {
        preview,
        drag_token,
        ..
    } = state;
    let dev = p.device;
    let (gx, gy, gw, gh) = tf.to_canvas(p.bounds.visual);
    let drag_x = animated_value(0.);
    let drag_y = animated_value(0.);

    let peer_id_end = dev.id.clone();
    let start_bounds = p.bounds.visual;
    let logical = p.bounds.logical;
    let fallback_edge = dev.edge;
    let pairs: Vec<Pair> = std::iter::once(local_bounds)
        .chain(
            peers
                .iter()
                .filter(|peer| peer.device.id != dev.id)
                .map(|peer| peer.bounds),
        )
        .collect();

    let anchors: Vec<_> = pairs.iter().map(|a| a.visual).collect();
    view()
        .absolute()
        .left(px(gx))
        .top(px(gy))
        .w(px(gw))
        .h(px(gh))
        .pan_enabled(true)
        .pan_values(Some(&drag_x), Some(&drag_y))
        .bind_translate_x(&drag_x)
        .bind_translate_y(&drag_y)
        .on_pan_start({
            let targets = anchors.clone();
            move |_ev: &PanEvent| {
                let token = drag_token.get_untracked() + 1;
                drag_token.set(token);
                let (x, y, targets) = (drag_x, drag_y, targets.clone());
                spawn(async move {
                    let mut last = None;
                    while drag_token.get_untracked() == token {
                        next_frame().await;
                        let (dx, dy) = tf.delta_to_world(x.value().await, y.value().await);
                        if drag_token.get_untracked() != token {
                            break;
                        }
                        if last == Some((dx, dy)) {
                            continue;
                        }
                        last = Some((dx, dy));
                        let hint =
                            Some((start_bounds, snapped(start_bounds, dx, dy, &targets, tf)));
                        if preview.get_untracked() != hint {
                            preview.set(hint);
                        }
                    }
                });
            }
        })
        .on_pan_end(move |ev: &PanEvent| {
            drag_token.set(drag_token.get_untracked() + 1);
            preview.set(None);
            drag_x.set(0.);
            drag_y.set(0.);
            if ev.cancelled {
                return;
            }
            let (wdx, wdy) = tf.delta_to_world(ev.translation.x.0, ev.translation.y.0);
            if wdx == 0 && wdy == 0 {
                return;
            }
            let placed_rect = snapped(start_bounds, wdx, wdy, &anchors, tf);
            if placed_rect == start_bounds {
                return;
            }
            let edge = derive_edge(local_bounds.visual, placed_rect, fallback_edge);
            let placed_rect = sizes::commit(placed_rect, logical, &pairs);
            dispatch(Command::SetPeerPosition(
                peer_id_end.clone(),
                placed_rect.x,
                placed_rect.y,
                edge,
            ));
        })
}

#[test]
fn snap_uses_the_dragged_origin_and_canvas_scale() {
    let local = Rect::new(0, 0, 1920, 1080);
    let start = Rect::new(-1280, 0, 1280, 720);
    let mut tf = CanvasTransform::fit(&[local, start], 640., 300., 0.);
    tf.scale = 0.1;
    let placed = snapped(start, 3205, 65, &[local], tf);
    assert_eq!(placed, Rect::new(1920, 0, 1280, 720));
    assert_eq!(
        derive_edge(local, placed, rikka_session::Edge::Left),
        rikka_session::Edge::Right
    );
    tf.scale = 0.2;
    assert_eq!(snapped(start, 3205, 65, &[local], tf).y, 65);
}

#[test]
fn nearest_magnet_wins_even_when_all_three_fit() {
    let a = Rect::new(0, 0, 100, 100);
    let r = Rect::new(100, 0, 92, 92);
    let tf = CanvasTransform {
        scale: 1.,
        offset_x: 0.,
        offset_y: 0.,
    };
    for (raw, expected) in [(1, 0), (4, 4), (7, 8), (19, 19)] {
        assert_eq!(snapped(r, 0, raw, &[a], tf).y, expected);
        assert_eq!(snapped(r.translated(0, 100), raw, 0, &[a], tf).x, expected);
    }
    let other = Rect::new(100, 95, 100, 100);
    let placed = snapped(r, 0, 7, &[a, other], tf);
    assert!(!placed.intersects(other));
    assert!(!placed.intersects(a));
}
