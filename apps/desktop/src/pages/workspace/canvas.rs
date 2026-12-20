//! Topology rendering. Keep gesture signals alive across reactive redraws.
use super::{format_resolution, os_label};
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{BRAND, Kind, action, caption, dot, glyph, group, line},
};
use nsh_core::prelude::*;
use rikka_session::{Command, Device, DisplayInfo, Snapshot, State};

mod drag;
mod geometry;
mod sizes;
use geometry::{compute_layout, group_bounds, visible_displays};
use rikka_core::topology::{self, CanvasTransform, Rect, Side};
const CANVAS_W: f32 = 552.0;
const CANVAS_H: f32 = 264.0;
const CANVAS_PAD: f32 = 22.0;

#[derive(Clone, Copy)]
pub(super) struct CanvasState {
    comparing: Signal<bool>,
    canvas_width: Signal<f32>,
    preview: Signal<Option<Rect>>,
    drag_token: Signal<u64>,
}
impl CanvasState {
    pub(super) fn new() -> Self {
        Self {
            comparing: signal(false),
            canvas_width: signal(CANVAS_W),
            preview: signal(None),
            drag_token: signal(0),
        }
    }
    pub(super) fn card(
        self,
        s: &Snapshot,
        trusted: &[&Device],
        lang: i18n::Lang,
        dispatch: Dispatcher,
    ) -> View {
        let Self {
            canvas_width,
            preview,
            ..
        } = self;
        let t = i18n::strings(lang);
        let local_visible = visible_displays(&s.local_displays, t.ws_primary_display);
        let canvas_peers: Vec<&Device> = trusted
            .iter()
            .copied()
            .filter(|d| !d.hidden && (!s.hide_offline || matches!(d.state, State::Connected)))
            .collect();

        let (local_bounds, local_rects, placed_peers, tf) = compute_layout(
            &local_visible,
            &canvas_peers,
            &s.positions(),
            canvas_width.get(),
        );
        let comparison = sizes::panels(&local_visible, &placed_peers, &s.name);
        let compare = self.comparing;
        let showing = compare.get() && comparison.len() >= 2;
        let mut seams = Vec::new();
        let mut reachable_tiles = local_rects.clone();
        let mut canvas = view()
            .relative()
            .w_full()
            .on_layout(move |b: &Bounds<Points>| {
                let w = b.size.width.0;
                if w > 0. && (canvas_width.get_untracked() - w).abs() > 0.5 {
                    canvas_width.set(w);
                }
            })
            .h(px(CANVAS_H))
            .rounded(px(10.))
            .bg(theme::pin_bg())
            .border_1()
            .border_color(theme::card_border())
            .overflow_hidden();

        canvas = local_tiles(canvas, s, t, &local_visible, &local_rects, tf);
        for p in &placed_peers {
            let dev = p.device;
            let is_active = dev.controlling;
            let is_online = matches!(dev.state, State::Connected);
            let raw = group_bounds(&p.displays);
            let mut peer_group =
                drag::group(p, local_bounds, &placed_peers, tf, self, dispatch.clone());
            // Compare only with other computers, never with a sibling panel.
            let previous = reachable_tiles.len();
            let can_send = dev.sharing
                && !s.options.block_send.contains(&dev.id)
                && !s
                    .diagnostics
                    .get(&dev.id)
                    .is_some_and(|d| d.peer_blocks_input);
            for disp in &p.displays {
                let rel = Rect::new(disp.x - raw.x, disp.y - raw.y, disp.width, disp.height);
                let dx = rel.x as f32 * tf.scale;
                let dy = rel.y as f32 * tf.scale;
                let dw = (rel.width as f32 * tf.scale).max(24.0);
                let dh = (rel.height as f32 * tf.scale).max(18.0);
                if can_send && !disp.hidden {
                    let target = rel.translated(p.origin.0 + rel.x, p.origin.1 + rel.y);
                    reachable_tiles.push(target);
                    for &lr in &reachable_tiles[..previous] {
                        if let Some(seam) = topology::shared_seam(lr, target, 0) {
                            seams.push((lr, seam));
                        }
                    }
                }
                let linked = s
                    .panels
                    .get(&dev.id)
                    .and_then(|plan| plan.links.iter().find(|l| l.remote == disp.id))
                    .and_then(|l| s.local_displays.iter().find(|d| d.id == l.local));
                let subtitle = if let Some(panel) = linked {
                    format!("{} · {}", panel.name, format_resolution(disp, &dev.os))
                } else if dev.displays.is_empty() {
                    os_label(&dev.os).to_owned()
                } else {
                    disp.name.clone()
                };
                peer_group = peer_group.child(
                    view()
                        .absolute()
                        .left(px(dx))
                        .top(px(dy))
                        .w(px(dw))
                        .h(px(dh))
                        .rounded(px(8.))
                        .overflow_hidden()
                        .bg_linear_to_br()
                        .gradient_from(if is_online {
                            theme::remote_tint()
                        } else {
                            theme::quiet_bg()
                        })
                        .gradient_to(theme::surface())
                        .border_1()
                        .border_color(if is_active {
                            theme::accent()
                        } else {
                            theme::card_border()
                        })
                        .p(px(8.))
                        .flex_col()
                        .justify_between()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(caption(i18n::edge_label(lang, dev.edge)))
                                .child(dot(is_online)),
                        )
                        .child(
                            view()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    text(dev.name.clone())
                                        .truncate()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::ink()),
                                )
                                .child(caption(subtitle)),
                        ),
                );
            }
            canvas = canvas.child(peer_group);
        }

        for (r, seam) in seams {
            let len = (seam.end - seam.start) as f32 * tf.scale;
            let (x, y, w, h) = match seam.side {
                Side::Left => (r.x, seam.start, 3., len),
                Side::Right => (r.right(), seam.start, 3., len),
                Side::Top => (seam.start, r.y, len, 3.),
                Side::Bottom => (seam.start, r.bottom(), len, 3.),
            };
            let (cx, cy, _, _) = tf.to_canvas(Rect::new(x, y, 1, 1));
            canvas = canvas.child(
                view()
                    .absolute()
                    .left(px(cx - if w == 3. { 1.5 } else { 0. }))
                    .top(px(cy - if h == 3. { 1.5 } else { 0. }))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(2.))
                    .bg(theme::accent()),
            );
        }
        canvas = canvas.child(dynamic(move || {
            let Some(rect) = preview.get() else {
                return view();
            };
            let (x, y, w, h) = tf.to_canvas(rect);
            view()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .rounded(px(8.))
                .border_2()
                .border_color(theme::accent())
        }));
        let hide_offline = s.hide_offline;
        let hide_offline_dispatch = dispatch.clone();
        let reset_dispatch = dispatch.clone();
        let local_count = s.local_displays.len();
        let local_visible_count = s.local_displays.iter().filter(|d| !d.hidden).count();
        let toolbar = view()
            .flex_row()
            .items_center()
            .justify_between()
            .py(px(10.))
            .child(caption(format!(
                "{} {local_count} · {} {local_visible_count}",
                t.ws_attached, t.ws_routed
            )))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(action(
                        if hide_offline {
                            t.ws_show_offline
                        } else {
                            t.ws_hide_offline
                        },
                        if hide_offline {
                            Kind::Primary
                        } else {
                            Kind::Quiet
                        },
                        move || hide_offline_dispatch(Command::SetHideOffline(!hide_offline)),
                    ))
                    .child(action(t.ws_reset_layout, Kind::Quiet, move || {
                        reset_dispatch(Command::ResetLayout)
                    })),
            );

        let mut card = group().child(toolbar).child(line());
        if comparison.len() >= 2 {
            card = card.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(10.))
                    .child(view().flex_1().child(caption(t.ws_units)))
                    .child(action(
                        if showing { t.ws_edit } else { t.ws_sizes },
                        Kind::Quiet,
                        move || compare.set(!showing),
                    )),
            );
        }
        if showing {
            canvas = sizes::render(&comparison, canvas_width);
        }
        card.child(view().py(px(14.)).items_center().child(canvas))
    }
}
fn local_tiles(
    mut canvas: View,
    s: &Snapshot,
    t: &'static i18n::Strings,
    local_visible: &[DisplayInfo],
    local_rects: &[Rect],
    tf: CanvasTransform,
) -> View {
    let local_name = if s.name.is_empty() {
        t.this_device.to_owned()
    } else {
        s.name.clone()
    };

    for (disp, rect) in local_visible.iter().zip(local_rects.iter()) {
        let (cx, cy, cw, ch) = tf.to_canvas(*rect);
        let res = if s.panel(&disp.id).is_some()
            || (local_visible.len() == 1 && !s.local_displays.is_empty())
        {
            disp.name.clone()
        } else if s.local_displays.is_empty() {
            "—".into()
        } else {
            format_resolution(disp, &s.os)
        };
        let title = if local_visible.len() == 1 {
            local_name.clone()
        } else {
            disp.name.clone()
        };
        canvas = canvas.child(
            view()
                .absolute()
                .left(px(cx))
                .top(px(cy))
                .w(px(cw))
                .h(px(ch))
                .rounded(px(8.))
                .overflow_hidden()
                .bg_linear_to_br()
                .gradient_from(theme::accent_tint())
                .gradient_to(theme::surface())
                .border_1()
                .border_color(theme::sidebar_divider())
                .p(px(8.))
                .flex_col()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(glyph(BRAND, 13., theme::ink()))
                        .child(
                            view()
                                .flex_1()
                                .h(px(3.))
                                .mx(px(10.))
                                .rounded(px(2.))
                                .bg(theme::sidebar_divider()),
                        )
                        .child(caption(if disp.primary {
                            t.ws_primary_display
                        } else {
                            t.ws_secondary_display
                        })),
                )
                .child(
                    view()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            text(title)
                                .truncate()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink()),
                        )
                        .child(caption(res)),
                ),
        );
    }

    canvas
}
