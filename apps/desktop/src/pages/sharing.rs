use crate::{
    pages::devices::Dispatcher,
    ui::{
        caption, group, line, page_shell, page_title, pill, section_label, segmented, setting_row,
        toggle_switch,
    },
};
use nsh_core::prelude::*;
use orvyn_session::{Command, Edge, ShareConfig, ShareState, Snapshot};

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    page_shell(
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title("协同"))
                    .child(caption("键鼠路由与桌面资源编排")),
            )
            .child(dynamic(move || {
                let s = state.get();
                let cfg = s.share_config;
                let status_text = match &s.share_state {
                    ShareState::Active(_) => "已连接并正在双向共享 · 按 Esc 可随时暂停".to_owned(),
                    ShareState::Idle => "已开启自动共享 · 配对设备上线后自动生效".to_owned(),
                    ShareState::Paused => "已暂停共享 · 设备连接保持不断开".to_owned(),
                    ShareState::Unavailable(msg) => msg.clone(),
                };

                let toggle_dispatch = dispatch.clone();
                let edge_dispatch = dispatch.clone();
                let hz_dispatch = dispatch.clone();

                view()
                    .flex_col()
                    .gap(px(18.))
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("鼠标与输入"))
                            .child(
                                group()
                                    .child(setting_row(
                                        "双向鼠标共享",
                                        status_text,
                                        toggle_switch(
                                            "双向鼠标共享",
                                            s.share_enabled,
                                            move |enabled| {
                                                toggle_dispatch(Command::SetShareEnabled(enabled))
                                            },
                                        ),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "默认穿越边缘",
                                        "未单独指定方位的新设备默认使用的穿越边缘",
                                        segmented(
                                            &[
                                                ("左侧", Edge::Left),
                                                ("右侧", Edge::Right),
                                                ("上方", Edge::Top),
                                                ("下方", Edge::Bottom),
                                            ],
                                            cfg.edge,
                                            move |edge| {
                                                edge_dispatch(Command::SetShareConfig(
                                                    ShareConfig { edge, hz: cfg.hz },
                                                ))
                                            },
                                        ),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "发送频率",
                                        "500 Hz 兼顾无线稳定性与跟手度，支持按需调整",
                                        segmented(
                                            &[("250 Hz", 250), ("500 Hz", 500), ("1000 Hz", 1000)],
                                            cfg.hz,
                                            move |hz| {
                                                hz_dispatch(Command::SetShareConfig(ShareConfig {
                                                    edge: cfg.edge,
                                                    hz,
                                                }))
                                            },
                                        ),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "本地紧急返回",
                                        "任一端按下快捷键立即释放按键并暂停共享",
                                        pill("Esc"),
                                    )),
                            ),
                    )
                    .child(
                        view()
                            .flex_col()
                            .gap(px(8.))
                            .child(section_label("扩展协同能力（规划中）"))
                            .child(
                                group()
                                    .child(setting_row(
                                        "键盘与剪贴板共享",
                                        "可靠有序按键同步与跨机剪贴板（游戏场景自动独立）",
                                        pill("即将支持"),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "音频与文件传输",
                                        "按场景编排耳机音频路由与局域网文件快传",
                                        pill("即将支持"),
                                    ))
                                    .child(line())
                                    .child(setting_row(
                                        "物理显示器切源 (DDC/CI)",
                                        "切换场景时自动切换显示器输入源并支持失败回滚",
                                        pill("即将支持"),
                                    )),
                            ),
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
    fn SharingFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            share_enabled: true,
            share_config: ShareConfig {
                edge: Edge::Right,
                hz: 500,
            },
            share_state: ShareState::Active("0123456789".into()),
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(|cmd| {
            if let Some(log) = RECORDED.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        app_window()
            .id("main")
            .content(move || page(state, dispatch.clone()))
    }

    #[test]
    fn sharing_controls_dispatch_commands() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<SharingFixture>())).unwrap();
        app.wait_for("双向鼠标共享").unwrap();
        app.press("双向鼠标共享").unwrap();
        app.press("左侧").unwrap();
        app.press("1000 Hz").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetShareEnabled(false),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Left,
                    hz: 500
                }),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Right,
                    hz: 1000
                }),
            ]
        ));
    }
}
