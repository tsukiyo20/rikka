use crate::{
    pages::devices::Dispatcher,
    theme,
    ui::{
        BRAND, Kind, action, caption, dot, glyph, group, heading, line, page_shell, page_title,
        pill, section_label, segmented, setting_row, toggle_switch,
    },
};
use nsh_base::button;
use nsh_core::prelude::*;
use orvyn_session::{Command, Device, Edge, ShareState, Snapshot, State};

fn os_label(os: &str) -> &'static str {
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "局域网设备",
    }
}

fn local_node(name: &str, os: &str, ready: bool) -> View {
    let display_name = if name.is_empty() { "本机" } else { name };
    view()
        .w(px(176.))
        .min_h(px(100.))
        .rounded(px(12.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::accent())
        .p(px(12.))
        .flex_col()
        .justify_between()
        .gap(px(8.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(glyph(BRAND, 16., theme::ink()))
                .child(pill("本机")),
        )
        .child(
            view()
                .flex_col()
                .gap(px(2.))
                .child(
                    text(display_name.to_owned())
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(dot(ready))
                        .child(caption(os_label(os))),
                ),
        )
}

fn peer_node(d: &Device, active: bool) -> View {
    let online = matches!(d.state, State::Connected);
    let status = if active {
        "双向共享中"
    } else if online {
        "已连接"
    } else {
        "离线"
    };
    view()
        .w(px(154.))
        .min_h(px(86.))
        .rounded(px(11.))
        .bg(theme::pin_bg())
        .border_1()
        .border_color(if active {
            theme::accent()
        } else {
            theme::card_border()
        })
        .p(px(11.))
        .flex_col()
        .justify_between()
        .gap(px(6.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(caption(os_label(&d.os)))
                .child(dot(online)),
        )
        .child(
            view()
                .flex_col()
                .gap(px(2.))
                .child(
                    text(d.name.clone())
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink()),
                )
                .child(caption(status)),
        )
}

fn empty_slot(edge: Edge, on_add: impl Fn() + 'static) -> impl IntoElement {
    let label = format!("+ {}", edge.label_zh());
    button()
        .accessibility_label(format!("在{}添加设备", edge.label_zh()))
        .on_press(on_add)
        .w(px(118.))
        .h(px(58.))
        .rounded(px(10.))
        .bg(theme::window_bg())
        .border_1()
        .border_color(theme::card_border())
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(120.)
        .hover(|s| s.opacity(0.82))
        .active(|s| s.opacity(0.68))
        .child(caption(label))
}

fn slot_group(
    edge: Edge,
    peers: &[&Device],
    active_peer: Option<&str>,
    horizontal: bool,
    on_add: impl Fn() + 'static,
) -> View {
    if peers.is_empty() {
        return view()
            .items_center()
            .justify_center()
            .child(empty_slot(edge, on_add));
    }
    let mut box_view = if horizontal {
        view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8.))
    } else {
        view()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
    };
    for d in peers {
        box_view = box_view.child(peer_node(d, active_peer == Some(d.id.as_str())));
    }
    box_view
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    page_shell(
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title("工作空间"))
                    .child(caption("多机四向拓扑排列（上下左右自由组合）")),
            )
            .child(dynamic(move || {
                let s = state.get();
                let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
                let active_peer = match &s.share_state {
                    ShareState::Active(id) => Some(id.as_str()),
                    _ => None,
                };

                let by_edge = |edge: Edge| -> Vec<&Device> {
                    trusted.iter().copied().filter(|d| d.edge == edge).collect()
                };
                let top_peers = by_edge(Edge::Top);
                let left_peers = by_edge(Edge::Left);
                let right_peers = by_edge(Edge::Right);
                let bottom_peers = by_edge(Edge::Bottom);

                let status_text = match &s.share_state {
                    ShareState::Active(_) => "已连接并自动开启双向共享 · 按 Esc 暂停".to_owned(),
                    ShareState::Idle => "已开启自动共享 · 配对设备连接后自动生效".to_owned(),
                    ShareState::Paused => "已暂停共享 · 设备连接保持不断开".to_owned(),
                    ShareState::Unavailable(msg) => msg.clone(),
                };
                let toggle_dispatch = dispatch.clone();

                let topology = group().child(
                    view()
                        .py(px(20.))
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .child(slot_group(
                            Edge::Top,
                            &top_peers,
                            active_peer,
                            true,
                            open_devices.clone(),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap(px(12.))
                                .child(slot_group(
                                    Edge::Left,
                                    &left_peers,
                                    active_peer,
                                    false,
                                    open_devices.clone(),
                                ))
                                .child(local_node(&s.name, &s.os, s.ready))
                                .child(slot_group(
                                    Edge::Right,
                                    &right_peers,
                                    active_peer,
                                    false,
                                    open_devices.clone(),
                                )),
                        )
                        .child(slot_group(
                            Edge::Bottom,
                            &bottom_peers,
                            active_peer,
                            true,
                            open_devices.clone(),
                        )),
                );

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
                                "支持连接任意数量的 Mac、Windows 或 Linux 电脑，并自由排列在上下左右。",
                            ))
                            .child(action("前往配对设备", Kind::Primary, goto_devices)),
                    )
                } else {
                    let mut list = group();
                    for (idx, d) in trusted.iter().enumerate() {
                        if idx > 0 {
                            list = list.child(line());
                        }
                        let id = d.id.clone();
                        let d_dispatch = dispatch.clone();
                        let sub = format!(
                            "{} · 当前位于本机{}",
                            os_label(&d.os),
                            d.edge.label_zh()
                        );
                        list = list.child(
                            view()
                                .w_full()
                                .min_h(px(48.))
                                .py(px(10.))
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
                                    move |edge| d_dispatch(Command::SetPeerEdge(id.clone(), edge)),
                                )),
                        );
                    }
                    list
                };

                view()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("设备拓扑"))
                            .child(topology),
                    )
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("相对位置"))
                            .child(placement_section),
                    )
                    .child(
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
    fn MultiPeerFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "StudioMac".into(),
            os: "macos".into(),
            ready: true,
            devices: vec![
                Device {
                    id: "peer-mac-2".into(),
                    name: "MacBook".into(),
                    os: "macos".into(),
                    edge: Edge::Left,
                    pos: None,
                    hidden: false,
                    displays: vec![],
                    trusted: true,
                    state: State::Connected,
                },
                Device {
                    id: "peer-win-1".into(),
                    name: "Workstation".into(),
                    os: "windows".into(),
                    edge: Edge::Right,
                    pos: None,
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
    fn renders_multi_device_four_way_topology_and_dispatches_peer_edge() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<MultiPeerFixture>())).unwrap();
        app.wait_for("StudioMac").unwrap();
        let texts = app.screen().texts();
        assert!(texts.contains(&"MacBook"));
        assert!(texts.contains(&"Workstation"));
        assert!(texts.contains(&"DevBox"));
        assert!(texts.contains(&"+ 下方"));

        app.press("下 >> nth=0").unwrap();
        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [Command::SetPeerEdge(id, Edge::Bottom)] if id == "peer-mac-2"
        ));
    }
}
