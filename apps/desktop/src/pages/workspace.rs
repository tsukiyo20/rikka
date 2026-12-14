use crate::{
    pages::devices::Dispatcher,
    theme,
    ui::{
        Kind, action, caption, dot, group, line, page_shell, page_title, section_label, segmented,
        setting_row, toggle_switch,
    },
};
use nsh_core::prelude::*;
use orvyn_core::{Host, Scene};
use orvyn_session::{Command, Edge, ShareConfig, ShareState, Snapshot, State};

fn host_label(host: Host) -> &'static str {
    match host {
        Host::Mac => "Mac",
        Host::Windows => "Windows",
    }
}

fn display_card(slot: &'static str, host: Host, subtitle: String, active: bool) -> View {
    view()
        .flex_1()
        .h(px(124.))
        .rounded(px(12.))
        .bg(theme::pin_bg())
        .border_1()
        .border_color(if active {
            theme::accent()
        } else {
            theme::card_border()
        })
        .p(px(14.))
        .flex_col()
        .justify_between()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(caption(slot))
                .child(dot(active)),
        )
        .child(
            view()
                .flex_col()
                .gap(px(3.))
                .child(
                    text(host_label(host))
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink()),
                )
                .child(caption(subtitle)),
        )
}

pub fn page(
    state: Signal<Snapshot>,
    scene: Signal<Scene>,
    dispatch: Dispatcher,
) -> impl IntoElement {
    page_shell(
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title("工作空间"))
                    .child(caption("双机双屏拓扑与场景编排")),
            )
            .child(dynamic(move || {
                let s = state.get();
                let current = scene.get();
                let displays = current.displays();
                let cfg = s.share_config;
                let peer = s
                    .devices
                    .iter()
                    .find(|d| matches!(d.state, State::Connected));
                let local_name = if s.name.is_empty() {
                    "本机".to_owned()
                } else {
                    s.name.clone()
                };
                let remote_name = peer
                    .map(|p| format!("{} · 已连接", p.name))
                    .unwrap_or_else(|| "等待配对连接".to_owned());
                let sharing_active = matches!(s.share_state, ShareState::Active(_));

                let (left_sub, right_sub) = if cfg.edge.is_left() {
                    (remote_name, local_name)
                } else {
                    (local_name, remote_name)
                };

                let swap_dispatch = dispatch.clone();
                let next_edge = if cfg.edge.is_left() {
                    Edge::Right
                } else {
                    Edge::Left
                };
                let edge_hint = if cfg.edge.is_left() {
                    "从本机左边缘穿入对方屏幕"
                } else {
                    "从本机右边缘穿入对方屏幕"
                };

                let status_text = match &s.share_state {
                    ShareState::Active(_) => "已连接并自动开启双向共享 · 按 Esc 暂停".to_owned(),
                    ShareState::Idle => "已开启自动共享 · 设备连接后立即生效".to_owned(),
                    ShareState::Paused => "已暂停共享 · 底层设备连接保持不断开".to_owned(),
                    ShareState::Unavailable(msg) => msg.clone(),
                };
                let toggle_dispatch = dispatch.clone();

                view()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("显示器拓扑"))
                            .child(
                                group()
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .py(px(12.))
                                            .child(caption(edge_hint))
                                            .child(action(
                                                "交换左右位置",
                                                Kind::Quiet,
                                                move || {
                                                    swap_dispatch(Command::SetShareConfig(
                                                        ShareConfig {
                                                            edge: next_edge,
                                                            hz: cfg.hz,
                                                        },
                                                    ))
                                                },
                                            )),
                                    )
                                    .child(line())
                                    .child(
                                        view()
                                            .py(px(16.))
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.))
                                            .child(display_card(
                                                "显示器 A",
                                                displays[0],
                                                left_sub,
                                                sharing_active,
                                            ))
                                            .child(view().w(px(3.)).h(px(72.)).rounded(px(2.)).bg(
                                                if sharing_active {
                                                    theme::accent()
                                                } else {
                                                    theme::divider()
                                                },
                                            ))
                                            .child(display_card(
                                                "显示器 B",
                                                displays[1],
                                                right_sub,
                                                sharing_active,
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("场景与快捷控制"))
                            .child(
                                group()
                                    .child(setting_row(
                                        "工作场景",
                                        "切换双屏分配预览（后续联动硬件切源与音频策略）",
                                        segmented(
                                            &[
                                                ("各用一屏", Scene::Split),
                                                ("Mac 双屏", Scene::Both(Host::Mac)),
                                                ("Windows 双屏", Scene::Both(Host::Windows)),
                                            ],
                                            current,
                                            move |target| scene.set(target),
                                        ),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "自动双向鼠标共享",
                                        status_text,
                                        toggle_switch(
                                            "自动双向鼠标共享",
                                            s.share_enabled,
                                            move |enabled| {
                                                toggle_dispatch(Command::SetShareEnabled(enabled))
                                            },
                                        ),
                                    )),
                            ),
                    )
            })),
    )
}
