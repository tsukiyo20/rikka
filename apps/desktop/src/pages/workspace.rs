use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{
        BRAND, Kind, action, caption, dot, glyph, group, heading, line, page_shell, page_title,
        pill, section_label, segmented, setting_row, toggle_switch,
    },
};
use nsh_core::{element::PanEvent, prelude::*};
use orvyn_core::topology::{self, CanvasTransform, Rect, Side};
use orvyn_session::{Command, Device, DisplayInfo, Edge, ShareState, Snapshot, State};

const CANVAS_W: f32 = 552.0;
const CANVAS_H: f32 = 264.0;
const CANVAS_PAD: f32 = 22.0;

fn os_label(os: &str) -> &'static str {
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "LAN",
    }
}

fn side_to_edge(side: Side) -> Edge {
    match side {
        Side::Left => Edge::Left,
        Side::Right => Edge::Right,
        Side::Top => Edge::Top,
        Side::Bottom => Edge::Bottom,
    }
}

fn default_displays(label: &str) -> Vec<DisplayInfo> {
    vec![DisplayInfo {
        id: "primary".into(),
        name: label.to_owned(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        scale: 1.0,
        primary: true,
        hidden: false,
    }]
}

fn visible_displays(list: &[DisplayInfo], fallback_label: &str) -> Vec<DisplayInfo> {
    let visible: Vec<DisplayInfo> = list.iter().filter(|d| !d.hidden).cloned().collect();
    if visible.is_empty() {
        default_displays(fallback_label)
    } else {
        visible
    }
}

fn group_bounds(displays: &[DisplayInfo]) -> Rect {
    let mut rects = displays
        .iter()
        .map(|d| Rect::new(d.x, d.y, d.width, d.height));
    let first = rects.next().unwrap_or(Rect::new(0, 0, 1920, 1080));
    rects.fold(first, Rect::union)
}

/// Backing resolution can differ from native panel resolution on scaled displays.
pub(crate) fn format_resolution(d: &DisplayInfo) -> String {
    let scale = if d.scale > 0.1 { d.scale } else { 1.0 };
    let phys_w = (d.width as f32 * scale).round() as i32;
    let phys_h = (d.height as f32 * scale).round() as i32;
    if (scale - 1.0).abs() > 0.05 {
        format!("≈{phys_w}×{phys_h} · {scale:.1}x")
    } else {
        format!("{phys_w}×{phys_h}")
    }
}

fn derive_edge(local: Rect, placed: Rect, fallback: Edge) -> Edge {
    if let Some(seam) = topology::shared_seam(local, placed, 6) {
        return side_to_edge(seam.side);
    }
    let dx = (placed.x + placed.width / 2) - (local.x + local.width / 2);
    let dy = (placed.y + placed.height / 2) - (local.y + local.height / 2);
    if dx == 0 && dy == 0 {
        fallback
    } else if dx.abs() >= dy.abs() {
        if dx < 0 { Edge::Left } else { Edge::Right }
    } else if dy < 0 {
        Edge::Top
    } else {
        Edge::Bottom
    }
}

struct PlacedPeer<'a> {
    device: &'a Device,
    origin: (i32, i32),
    displays: Vec<DisplayInfo>,
    bounds: Rect,
}

fn compute_layout<'a>(
    local_displays: &[DisplayInfo],
    peers: &[&'a Device],
    positions: &std::collections::BTreeMap<String, (i32, i32)>,
    width: f32,
) -> (Rect, Vec<Rect>, Vec<PlacedPeer<'a>>, CanvasTransform) {
    let local_raw = group_bounds(local_displays);
    let local_rects: Vec<Rect> = local_displays
        .iter()
        .map(|d| Rect::new(d.x - local_raw.x, d.y - local_raw.y, d.width, d.height))
        .collect();
    let local_bounds = Rect::new(0, 0, local_raw.width, local_raw.height);

    let mut placed = Vec::with_capacity(peers.len());

    for &dev in peers {
        let displays = visible_displays(&dev.displays, &dev.name);
        let raw = group_bounds(&displays);
        let (ox, oy) = positions[&dev.id];
        let bounds = raw.translated(ox, oy);
        placed.push(PlacedPeer {
            device: dev,
            origin: (ox, oy),
            displays,
            bounds,
        });
    }

    let mut all_rects = local_rects.clone();
    for p in &placed {
        all_rects.push(p.bounds);
    }
    let tf = CanvasTransform::fit(&all_rects, width, CANVAS_H, CANVAS_PAD);
    (local_bounds, local_rects, placed, tf)
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    // Link samples must not recreate the native pan recognizer during a drag.
    let state = computed(move || {
        let mut s = state.get();
        for d in &mut s.devices {
            d.rtt_ms = None;
            d.jitter_ms = 0;
            d.effective_hz = 0;
        }
        s
    });
    let canvas_width = signal(CANVAS_W);
    let preview: Signal<Option<Rect>> = signal(None);
    let drag_token = signal(0u64);

    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let local_visible = visible_displays(&s.local_displays, t.ws_primary_display);
        let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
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
        let mut seams = Vec::new();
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

        let local_name = if s.name.is_empty() {
            t.this_device.to_owned()
        } else {
            s.name.clone()
        };

        for (disp, rect) in local_visible.iter().zip(local_rects.iter()) {
            let (cx, cy, cw, ch) = tf.to_canvas(*rect);
            let res = if s.local_displays.is_empty() {
                "—".into()
            } else {
                format_resolution(disp)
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

        let all_peer_bounds: Vec<(String, Rect)> = placed_peers
            .iter()
            .map(|p| (p.device.id.clone(), p.bounds))
            .collect();

        for p in &placed_peers {
            let dev = p.device;
            let is_active = dev.controlling;
            let is_online = matches!(dev.state, State::Connected);
            let raw = group_bounds(&p.displays);
            let (gx, gy, gw, gh) = tf.to_canvas(p.bounds);
            let drag_x = animated_value(0.);
            let drag_y = animated_value(0.);

            let peer_id_end = dev.id.clone();
            let start_bounds = p.bounds;
            let fallback_edge = dev.edge;
            let anchors: Vec<Rect> = std::iter::once(local_bounds)
                .chain(
                    all_peer_bounds
                        .iter()
                        .filter(|(id, _)| id != &dev.id)
                        .map(|(_, r)| *r),
                )
                .collect();
            let end_dispatch = dispatch.clone();

            let mut peer_group = view()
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
                                let moved = start_bounds
                                    .translated(start_bounds.x + dx, start_bounds.y + dy);
                                let (sx, sy) = topology::snap_position(
                                    moved,
                                    &targets,
                                    (10. / tf.scale) as i32,
                                );
                                let hint = Some(moved.translated(sx, sy));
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
                    let moved = start_bounds.translated(start_bounds.x + wdx, start_bounds.y + wdy);
                    let (sx, sy) =
                        topology::snap_position(moved, &anchors, (10. / tf.scale) as i32);
                    let placed_rect = moved.translated(sx, sy);
                    let edge = derive_edge(local_bounds, placed_rect, fallback_edge);
                    end_dispatch(Command::SetPeerPosition(peer_id_end.clone(), sx, sy, edge));
                });

            for disp in &p.displays {
                let rel = Rect::new(disp.x - raw.x, disp.y - raw.y, disp.width, disp.height);
                let dx = rel.x as f32 * tf.scale;
                let dy = rel.y as f32 * tf.scale;
                let dw = (rel.width as f32 * tf.scale).max(24.0);
                let dh = (rel.height as f32 * tf.scale).max(18.0);
                if dev.sharing {
                    let target = rel.translated(p.origin.0 + rel.x, p.origin.1 + rel.y);
                    for &lr in &local_rects {
                        if let Some(seam) = topology::shared_seam(lr, target, 0) {
                            seams.push((lr, seam));
                        }
                    }
                }
                let subtitle = if dev.displays.is_empty() {
                    os_label(&dev.os).to_owned()
                } else if p.displays.len() == 1 {
                    format!("{} · {}", os_label(&dev.os), format_resolution(disp))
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
        let hide_offline_dispatch = dispatch.clone();
        let reset_dispatch = dispatch.clone();
        let local_count = s.local_displays.len().max(1);
        let toolbar = view()
            .flex_row()
            .items_center()
            .justify_between()
            .py(px(10.))
            .child(caption(format!(
                "{} ({local_count})",
                t.ws_section_local_displays
            )))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(action(
                        if s.hide_offline {
                            t.ws_show_offline
                        } else {
                            t.ws_hide_offline
                        },
                        if s.hide_offline {
                            Kind::Primary
                        } else {
                            Kind::Quiet
                        },
                        move || hide_offline_dispatch(Command::SetHideOffline(!s.hide_offline)),
                    ))
                    .child(action(t.ws_reset_layout, Kind::Quiet, move || {
                        reset_dispatch(Command::ResetLayout)
                    })),
            );

        let topology_card = group()
            .child(toolbar)
            .child(line())
            .child(view().py(px(14.)).items_center().child(canvas));

        let placement_section = if trusted.is_empty() {
            let goto_devices = open_devices.clone();
            group().child(
                view()
                    .py(px(20.))
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(heading(t.ws_no_peers_title))
                    .child(caption(t.ws_no_peers_desc))
                    .child(action(t.ws_go_pair, Kind::Primary, goto_devices)),
            )
        } else {
            let mut list = group();
            for (idx, d) in trusted.iter().enumerate() {
                if idx > 0 {
                    list = list.child(line());
                }
                let id_edge = d.id.clone();
                let id_hide = d.id.clone();
                let edge_dispatch = dispatch.clone();
                let hide_dispatch = dispatch.clone();
                let next_hidden = !d.hidden;
                let pos_text = match d.pos {
                    Some((x, y)) => format!(" · ({x}, {y})"),
                    None => String::new(),
                };
                let sub = format!(
                    "{} · {}{}",
                    os_label(&d.os),
                    if d.hidden {
                        t.ws_hide.to_owned()
                    } else {
                        format!("{}{pos_text}", i18n::edge_label(lang, d.edge))
                    },
                    if !matches!(d.state, State::Connected) {
                        format!(" · {}", t.dev_status_offline)
                    } else {
                        String::new()
                    }
                );
                list = list.child(
                    view()
                        .w_full()
                        .min_h(px(48.))
                        .py(px(10.))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .child(
                            view()
                                .flex_1()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    text(d.name.clone())
                                        .truncate()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::ink()),
                                )
                                .child(caption(sub)),
                        )
                        .child(segmented(
                            &[
                                (i18n::edge_short(lang, Edge::Left), Edge::Left),
                                (i18n::edge_short(lang, Edge::Right), Edge::Right),
                                (i18n::edge_short(lang, Edge::Top), Edge::Top),
                                (i18n::edge_short(lang, Edge::Bottom), Edge::Bottom),
                            ],
                            d.edge,
                            move |edge| edge_dispatch(Command::SetPeerEdge(id_edge.clone(), edge)),
                        ))
                        .child(action(
                            if d.hidden { t.ws_show } else { t.ws_hide },
                            Kind::Quiet,
                            move || {
                                hide_dispatch(Command::SetPeerHidden(id_hide.clone(), next_hidden))
                            },
                        )),
                );
            }
            list
        };

        let status_text = match &s.share_state {
            ShareState::Active(_) => t.share_status_active.to_owned(),
            ShareState::Idle => t.share_status_idle.to_owned(),
            ShareState::Paused => t.share_status_paused.to_owned(),
            ShareState::Unavailable(msg) => msg.clone(),
        };
        let toggle_dispatch = dispatch.clone();

        let mut body = view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(t.nav_workspace))
                    .child(caption(t.ws_subtitle)),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_topology))
                    .child(topology_card),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_devices))
                    .child(placement_section),
            );

        if s.local_displays.len() > 1 {
            let visible_count = s.local_displays.iter().filter(|d| !d.hidden).count();
            let mut disp_group = group();
            for (idx, disp) in s.local_displays.iter().enumerate() {
                if idx > 0 {
                    disp_group = disp_group.child(line());
                }
                let disp_id = disp.id.clone();
                let next_hidden = !disp.hidden;
                let disp_dispatch = dispatch.clone();
                let can_hide = disp.hidden || visible_count > 1;
                let sub = format!(
                    "{}{}",
                    format_resolution(disp),
                    if disp.primary {
                        format!(" · {}", t.ws_primary_display)
                    } else {
                        String::new()
                    }
                );
                disp_group = disp_group.child(
                    view()
                        .w_full()
                        .min_h(px(44.))
                        .py(px(8.))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            view()
                                .flex_1()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    text(disp.name.clone())
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::ink()),
                                )
                                .child(caption(sub)),
                        )
                        .child(if can_hide {
                            action(
                                if disp.hidden {
                                    t.ws_show_display
                                } else {
                                    t.ws_hide_display
                                },
                                Kind::Quiet,
                                move || {
                                    disp_dispatch(Command::SetDisplayHidden {
                                        peer_id: None,
                                        display_id: disp_id.clone(),
                                        hidden: next_hidden,
                                    })
                                },
                            )
                            .into_element()
                        } else {
                            pill(t.ws_keep_primary).into_element()
                        }),
                );
            }
            body = body.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_local_displays))
                    .child(disp_group)
                    .child(caption(t.ws_local_displays_hint)),
            );
        }

        body.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.ws_section_quick))
                .child(group().child(setting_row(
                    t.ws_auto_share,
                    status_text,
                    toggle_switch(t.ws_auto_share, s.share_enabled, move |enabled| {
                        toggle_dispatch(Command::SetShareEnabled(enabled))
                    }),
                ))),
        )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use orvyn_session::LanguagePref;
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[test]
    fn physical_4k_resolution_multiplies_logical_points_by_scale() {
        let d = DisplayInfo {
            id: "4k".into(),
            name: "4K Monitor".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 2.0,
            primary: true,
            hidden: false,
        };
        assert_eq!(format_resolution(&d), "≈3840×2160 · 2.0x");
    }

    #[component]
    fn MultiDisplayFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "StudioMac".into(),
            os: "macos".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            local_displays: vec![
                DisplayInfo {
                    id: "mac-main".into(),
                    name: "Studio Display".into(),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 2.0,
                    primary: true,
                    hidden: false,
                },
                DisplayInfo {
                    id: "mac-side".into(),
                    name: "Built-in Retina".into(),
                    x: -1440,
                    y: 540,
                    width: 1440,
                    height: 900,
                    scale: 2.0,
                    primary: false,
                    hidden: false,
                },
            ],
            devices: vec![
                Device {
                    jitter_ms: 0,
                    effective_hz: 0,
                    rtt_ms: None,
                    sharing: false,
                    controlling: false,
                    id: "peer-mac-2".into(),
                    name: "MacBook".into(),
                    os: "macos".into(),
                    edge: Edge::Right,
                    pos: Some((4000, 540)),
                    hidden: false,
                    displays: vec![],
                    trusted: true,
                    state: State::Connected,
                },
                Device {
                    jitter_ms: 0,
                    effective_hz: 0,
                    rtt_ms: None,
                    sharing: false,
                    controlling: false,
                    id: "peer-lin-1".into(),
                    name: "DevBox".into(),
                    os: "linux".into(),
                    edge: Edge::Top,
                    pos: None,
                    hidden: false,
                    displays: vec![],
                    trusted: true,
                    state: State::Offline,
                },
            ],
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(|cmd| {
            if let Some(log) = RECORDED.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        app_window()
            .id("main")
            .content(move || page(state, dispatch.clone(), || {}))
    }

    #[test]
    fn renders_2d_displays_hide_offline_and_display_visibility_controls() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<MultiDisplayFixture>())).unwrap();
        app.wait_for("Studio Display").unwrap();
        let texts = app.screen().texts();
        assert!(texts.contains(&"Built-in Retina"));
        assert!(texts.contains(&"≈3840×2160 · 2.0x"));
        assert!(texts.contains(&"MacBook"));
        assert!(texts.contains(&"DevBox"));

        app.drag(
            "MacBook >> nth=0",
            point(px(-50.), px(20.)),
            Default::default(),
        )
        .unwrap();
        app.press("隐藏离线设备").unwrap();
        app.press("隐藏此屏 >> nth=1").unwrap();
        app.press("下 >> nth=0").unwrap();
        app.press("重置排列").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetPeerPosition(_,_,_,_),Command::SetHideOffline(true),
                Command::SetDisplayHidden {
                    peer_id: None,
                    display_id,
                    hidden: true
                },
                Command::SetPeerEdge(id, Edge::Bottom),
                Command::ResetLayout,
            ] if display_id == "mac-side" && id == "peer-mac-2"
        ));
    }
}
