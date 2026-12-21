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
    moved.translated(x, y)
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
                    while drag_token.get_untracked() == token {
                        next_frame().await;
                        let (dx, dy) = tf.delta_to_world(x.value().await, y.value().await);
                        if drag_token.get_untracked() != token {
                            break;
                        }
                        let hint = Some(snapped(start_bounds, dx, dy, &targets, tf));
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
