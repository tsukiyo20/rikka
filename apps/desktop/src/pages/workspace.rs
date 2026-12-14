use crate::{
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
        _ => "局域网设备",
    }
}

fn edge_to_side(edge: Edge) -> Side {
    match edge {
        Edge::Left => Side::Left,
        Edge::Right => Side::Right,
        Edge::Top => Side::Top,
        Edge::Bottom => Side::Bottom,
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
        .map(|d| Rect::new(d.x, d.y, d.width.max(320), d.height.max(240)));
    let first = rects.next().unwrap_or(Rect::new(0, 0, 1920, 1080));
    rects.fold(first, Rect::union)
}

fn format_resolution(d: &DisplayInfo) -> String {
    if (d.scale - 1.0).abs() > 0.05 {
        format!("{}×{} · {:.1}x", d.width, d.height, d.scale)
    } else {
        format!("{}×{}", d.width, d.height)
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
    dragging: Option<&(String, f32, f32)>,
) -> (Rect, Vec<Rect>, Vec<PlacedPeer<'a>>, CanvasTransform) {
    let local_raw = group_bounds(local_displays);
    // Normalize local displays so the local group's top-left is at (0, 0).
    let local_rects: Vec<Rect> = local_displays
        .iter()
        .map(|d| {
            Rect::new(
                d.x - local_raw.x,
                d.y - local_raw.y,
                d.width.max(320),
                d.height.max(240),
            )
        })
        .collect();
    let local_bounds = Rect::new(0, 0, local_raw.width, local_raw.height);

    let mut occupied = vec![local_bounds];
    let mut placed = Vec::with_capacity(peers.len());

    for &dev in peers {
        let displays = visible_displays(&dev.displays, &dev.name);
        let raw = group_bounds(&displays);
        let (ox, oy) = match dev.pos {
            Some(pos) => pos,
            None => topology::auto_place(
                (raw.width, raw.height),
                edge_to_side(dev.edge),
                local_bounds,
                &occupied,
            ),
        };
        let bounds = Rect::new(ox, oy, raw.width, raw.height);
        occupied.push(bounds);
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
    let tf = CanvasTransform::fit(&all_rects, CANVAS_W, CANVAS_H, CANVAS_PAD);

    // Apply live drag preview offset without changing the canvas fit scale mid-drag.
    if let Some((drag_id, dx_px, dy_px)) = dragging {
        let (wdx, wdy) = tf.delta_to_world(*dx_px, *dy_px);
        for p in &mut placed {
            if p.device.id == *drag_id {
                p.origin = (p.origin.0 + wdx, p.origin.1 + wdy);
                p.bounds = p.bounds.translated(p.origin.0, p.origin.1);
            }
        }
    }

    (local_bounds, local_rects, placed, tf)
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let dragging: Signal<Option<(String, f32, f32)>> = signal(None);

    page_shell(
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title("工作空间"))
                    .child(caption("显示器级 2D 自由排布 · 支持拖拽贴边对齐")),
            )
            .child(dynamic(move || {
                let s = state.get();
                let drag_snapshot = dragging.get();
                let local_visible = visible_displays(&s.local_displays, "主显示器");
                let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
                let canvas_peers: Vec<&Device> = trusted
                    .iter()
                    .copied()
                    .filter(|d| {
                        !d.hidden && (!s.hide_offline || matches!(d.state, State::Connected))
                    })
                    .collect();

                let active_peer = match &s.share_state {
                    ShareState::Active(id) => Some(id.as_str()),
                    _ => None,
                };

                let (local_bounds, local_rects, placed_peers, tf) =
                    compute_layout(&local_visible, &canvas_peers, drag_snapshot.as_ref());

                let mut canvas = view()
                    .relative()
                    .w(px(CANVAS_W))
                    .h(px(CANVAS_H))
                    .rounded(px(10.))
                    .bg(theme::pin_bg())
                    .border_1()
                    .border_color(theme::card_border())
                    .overflow_hidden();

                let local_name = if s.name.is_empty() {
                    "本机".to_owned()
                } else {
                    s.name.clone()
                };

                // Render local physical displays.
                for (disp, rect) in local_visible.iter().zip(local_rects.iter()) {
                    let (cx, cy, cw, ch) = tf.to_canvas(*rect);
                    let res = format_resolution(disp);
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
                            .bg(theme::surface())
                            .border_1()
                            .border_color(theme::accent())
                            .p(px(8.))
                            .flex_col()
                            .justify_between()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(glyph(BRAND, 13., theme::ink()))
                                    .child(caption(if disp.primary { "本机" } else { "副屏" })),
                            )
                            .child(
                                view()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        text(title)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink()),
                                    )
                                    .child(caption(res)),
                            ),
                    );
                }

                // Collect all placed bounds for snapping when a peer is dragged.
                let all_peer_bounds: Vec<(String, Rect)> = placed_peers
                    .iter()
                    .map(|p| (p.device.id.clone(), p.bounds))
                    .collect();

                // Render remote peer displays (draggable) + seam highlight lines.
                for p in &placed_peers {
                    let dev = p.device;
                    let is_active = active_peer == Some(dev.id.as_str());
                    let is_online = matches!(dev.state, State::Connected);
                    let is_dragging = drag_snapshot
                        .as_ref()
                        .is_some_and(|(id, _, _)| id == &dev.id);

                    // Draw shared crossing seam highlight against local host.
                    if let Some(seam) = topology::shared_seam(local_bounds, p.bounds, 8) {
                        let seam_rect = match seam.side {
                            Side::Left => {
                                Rect::new(local_bounds.x, seam.start, 4, seam.end - seam.start)
                            }
                            Side::Right => {
                                Rect::new(local_bounds.right(), seam.start, 4, seam.end - seam.start)
                            }
                            Side::Top => {
                                Rect::new(seam.start, local_bounds.y, seam.end - seam.start, 4)
                            }
                            Side::Bottom => {
                                Rect::new(seam.start, local_bounds.bottom(), seam.end - seam.start, 4)
                            }
                        };
                        let (sx, sy, sw, sh) = tf.to_canvas(seam_rect);
                        let (w, h) = match seam.side {
                            Side::Left | Side::Right => (3.0, sh.max(12.0)),
                            Side::Top | Side::Bottom => (sw.max(12.0), 3.0),
                        };
                        canvas = canvas.child(
                            view()
                                .absolute()
                                .left(px(sx - 1.0))
                                .top(px(sy - 1.0))
                                .w(px(w))
                                .h(px(h))
                                .rounded(px(2.))
                                .bg(theme::accent()),
                        );
                    }

                    let raw = group_bounds(&p.displays);
                    let (gx, gy, gw, gh) = tf.to_canvas(p.bounds);
                    let peer_id_start = dev.id.clone();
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
                        .on_pan_start(move |_ev: &PanEvent| {
                            dragging.set(Some((peer_id_start.clone(), 0.0, 0.0)));
                        })
                        .on_pan_end(move |ev: &PanEvent| {
                            dragging.set(None);
                            if ev.cancelled {
                                return;
                            }
                            let (wdx, wdy) =
                                tf.delta_to_world(ev.translation.x.0, ev.translation.y.0);
                            if wdx == 0 && wdy == 0 {
                                return;
                            }
                            let moved = start_bounds
                                .translated(start_bounds.x + wdx, start_bounds.y + wdy);
                            let (sx, sy) = topology::snap_position(moved, &anchors, 140);
                            let placed_rect = moved.translated(sx, sy);
                            let edge = derive_edge(local_bounds, placed_rect, fallback_edge);
                            end_dispatch(Command::SetPeerPosition(
                                peer_id_end.clone(),
                                sx,
                                sy,
                                edge,
                            ));
                        });

                    for disp in &p.displays {
                        let rel = Rect::new(
                            disp.x - raw.x,
                            disp.y - raw.y,
                            disp.width.max(320),
                            disp.height.max(240),
                        );
                        let dx = rel.x as f32 * tf.scale;
                        let dy = rel.y as f32 * tf.scale;
                        let dw = (rel.width as f32 * tf.scale).max(24.0);
                        let dh = (rel.height as f32 * tf.scale).max(18.0);
                        let subtitle = if p.displays.len() == 1 {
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
                                .bg(theme::surface())
                                .border_1()
                                .border_color(if is_dragging || is_active {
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
                                        .child(caption(dev.edge.label_zh()))
                                        .child(dot(is_online)),
                                )
                                .child(
                                    view()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            text(dev.name.clone())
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

                let hide_offline_dispatch = dispatch.clone();
                let reset_dispatch = dispatch.clone();
                let local_count = s.local_displays.len().max(1);
                let toolbar = view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py(px(10.))
                    .child(caption(format!(
                        "本机 {local_count} 块显示器 · 拖动远端设备自由对齐"
                    )))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(action(
                                if s.hide_offline {
                                    "显示离线设备"
                                } else {
                                    "隐藏离线设备"
                                },
                                if s.hide_offline {
                                    Kind::Primary
                                } else {
                                    Kind::Quiet
                                },
                                move || {
                                    hide_offline_dispatch(Command::SetHideOffline(!s.hide_offline))
                                },
                            ))
                            .child(action("重置排列", Kind::Quiet, move || {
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
                            .child(heading("尚未配对其他设备"))
                            .child(caption(
                                "支持连接任意数量的 Mac、Windows 或 Linux 电脑，并在 2D 画布中自由拖拽对齐。",
                            ))
                            .child(action("前往配对设备", Kind::Primary, goto_devices)),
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
                                "已在画布中隐藏".to_owned()
                            } else {
                                format!("位于本机{}{pos_text}", d.edge.label_zh())
                            },
                            if !matches!(d.state, State::Connected) {
                                " · 离线"
                            } else {
                                ""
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
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme::ink()),
                                        )
                                        .child(caption(sub)),
                                )
                                .child(segmented(
                                    &[
                                        ("左", Edge::Left),
                                        ("右", Edge::Right),
                                        ("上", Edge::Top),
                                        ("下", Edge::Bottom),
                                    ],
                                    d.edge,
                                    move |edge| {
                                        edge_dispatch(Command::SetPeerEdge(id_edge.clone(), edge))
                                    },
                                ))
                                .child(action(
                                    if d.hidden { "显示" } else { "隐藏" },
                                    Kind::Quiet,
                                    move || {
                                        hide_dispatch(Command::SetPeerHidden(
                                            id_hide.clone(),
                                            next_hidden,
                                        ))
                                    },
                                )),
                        );
                    }
                    list
                };

                let status_text = match &s.share_state {
                    ShareState::Active(_) => "已连接并自动开启双向共享 · 按 Esc 暂停".to_owned(),
                    ShareState::Idle => "已开启自动共享 · 配对设备连接后自动生效".to_owned(),
                    ShareState::Paused => "已暂停共享 · 设备连接保持不断开".to_owned(),
                    ShareState::Unavailable(msg) => msg.clone(),
                };
                let toggle_dispatch = dispatch.clone();

                let mut body = view()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("2D 显示器拓扑"))
                            .child(topology_card),
                    )
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("设备排布与可见性"))
                            .child(placement_section),
                    );

                // When the local host has multiple physical displays, allow hiding specific screens.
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
                            if disp.primary { " · 主显示器" } else { "" }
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
                                            "显示此屏"
                                        } else {
                                            "隐藏此屏"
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
                                    pill("保留主屏").into_element()
                                }),
                        );
                    }
                    body = body.child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("本机物理显示器"))
                            .child(disp_group),
                    );
                }

                body.child(
                    view()
                        .flex_col()
                        .gap(px(8.))
                        .child(section_label("快捷控制"))
                        .child(group().child(setting_row(
                            "自动双向鼠标共享",
                            status_text,
                            toggle_switch("自动双向鼠标共享", s.share_enabled, move |enabled| {
                                toggle_dispatch(Command::SetShareEnabled(enabled))
                            }),
                        ))),
                )
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn MultiDisplayFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "StudioMac".into(),
            os: "macos".into(),
            ready: true,
            local_displays: vec![
                DisplayInfo {
                    id: "mac-main".into(),
                    name: "Studio Display".into(),
                    x: 0,
                    y: 0,
                    width: 2560,
                    height: 1440,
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
        assert!(texts.contains(&"MacBook"));
        assert!(texts.contains(&"DevBox"));

        app.press("隐藏离线设备").unwrap();
        app.press("隐藏此屏 >> nth=1").unwrap();
        app.press("下 >> nth=0").unwrap();
        app.press("重置排列").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetHideOffline(true),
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
