use crate::{
    theme,
    ui::{
        DEVICES, Kind, RADIO, action, caption, dot, glyph, group, heading, line, page_title,
        pin_code, section_label, segmented, setting_row, toggle_switch,
    },
};
use nsh_core::prelude::*;
use orvyn_session::{Command, Device, Edge, ShareConfig, ShareState, Snapshot, State};
use std::sync::Arc;

pub type Dispatcher = Arc<dyn Fn(Command) + Send + Sync>;

fn device_row(d: Device, forget: Signal<String>, dispatch: Dispatcher) -> View {
    let id = d.id;
    let (status, online) = match d.state {
        State::Offline => ("离线", false),
        State::Connecting => ("正在连接…", false),
        State::Connected => ("已连接", true),
        State::Confirm(..) => ("请核对两台设备上的验证码", false),
        State::Waiting(..) => ("等待对方确认…", false),
        State::Nearby if d.trusted => ("等待自动重连", false),
        State::Nearby => ("附近的设备", false),
    };
    let summary = view()
        .flex_1()
        .flex_col()
        .gap(px(4.))
        .child(
            text(d.name)
                .text_color(theme::ink())
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(dot(online))
                .child(caption(format!("{status}  ·  {}", &id[..6]))),
        );
    let mut row = view()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .py(px(16.))
        .child(glyph(
            DEVICES,
            28.,
            if online {
                theme::accent()
            } else {
                theme::muted()
            },
        ))
        .child(summary);

    let key = id.clone();
    match d.state {
        State::Confirm(n, code) => {
            let cancel_id = id.clone();
            let cancel_dispatch = dispatch.clone();
            let allow_dispatch = dispatch;
            return view().flex_col().child(row).child(
                view()
                    .flex_row()
                    .pb(px(16.))
                    .gap(px(10.))
                    .items_center()
                    .child(pin_code(&code))
                    .child(view().flex_1())
                    .child(action("取消", Kind::Quiet, move || {
                        cancel_dispatch(Command::Cancel(cancel_id.clone(), n))
                    }))
                    .child(action("验证码一致", Kind::Primary, move || {
                        allow_dispatch(Command::Allow(key.clone(), n))
                    })),
            );
        }
        State::Waiting(n) => {
            return view()
                .flex_col()
                .child(row.child(action("取消", Kind::Quiet, move || {
                    dispatch(Command::Cancel(key.clone(), n))
                })));
        }
        State::Nearby if !d.trusted => {
            return view().flex_col().child(row.child(action(
                "配对",
                Kind::Primary,
                move || dispatch(Command::Pair(key.clone())),
            )));
        }
        _ => {}
    }

    if d.trusted {
        let trigger_id = id.clone();
        row = row.child(dynamic(move || {
            if forget.get() == trigger_id {
                view().into_element()
            } else {
                let target = trigger_id.clone();
                action("解除配对", Kind::Quiet, move || {
                    forget.set(target.clone())
                })
                .into_element()
            }
        }));
        let confirm_id = id;
        return view().flex_col().child(row).child(dynamic(move || {
            if forget.get() != confirm_id {
                return view().into_element();
            }
            let target = confirm_id.clone();
            let confirm_dispatch = dispatch.clone();
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .pb(px(14.))
                .child(view().flex_1().child(caption("解除后需重新配对。")))
                .child(action("取消", Kind::Quiet, move || {
                    forget.set(String::new())
                }))
                .child(action("确认解除", Kind::Delete, move || {
                    forget.set(String::new());
                    confirm_dispatch(Command::Forget(target.clone()))
                }))
                .into_element()
        }));
    }

    view().flex_col().child(row)
}

fn share_card(s: &Snapshot, dispatch: Dispatcher) -> View {
    let status_text = match &s.share_state {
        ShareState::Active(_) => "已连接并正在双向共享 · 按 Esc 可随时暂停".to_owned(),
        ShareState::Idle => "已开启自动共享 · 等待配对设备连接".to_owned(),
        ShareState::Paused => "已暂停共享 · 设备连接保持不断开".to_owned(),
        ShareState::Unavailable(msg) => msg.clone(),
    };
    let cfg = s.share_config;
    let toggle_dispatch = dispatch.clone();
    let edge_dispatch = dispatch.clone();
    let hz_dispatch = dispatch;

    group()
        .child(setting_row(
            "双向鼠标共享",
            status_text,
            toggle_switch("双向鼠标共享", s.share_enabled, move |enabled| {
                toggle_dispatch(Command::SetShareEnabled(enabled))
            }),
        ))
        .child(line())
        .child(setting_row(
            "共享边缘",
            "鼠标推过该屏幕边缘时自动转移到另一台电脑",
            segmented(
                &[("左侧", Edge::Left), ("右侧", Edge::Right)],
                cfg.edge,
                move |edge| {
                    edge_dispatch(Command::SetShareConfig(ShareConfig { edge, hz: cfg.hz }))
                },
            ),
        ))
        .child(line())
        .child(setting_row(
            "发送频率",
            "更高频率更跟手，500 Hz 兼顾无线稳定性与功耗",
            segmented(
                &[("250 Hz", 250), ("500 Hz", 500), ("1000 Hz", 1000)],
                cfg.hz,
                move |hz| hz_dispatch(Command::SetShareConfig(ShareConfig { edge: cfg.edge, hz })),
            ),
        ))
}

fn device_lists(s: Snapshot, forget: Signal<String>, dispatch: Dispatcher) -> View {
    let mut content = view().w_full().flex_col().gap(px(20.));
    if !s.notice.is_empty() {
        content = content.child(group().child(view().py(px(14.)).child(caption(s.notice.clone()))));
        if !s.ready {
            return content;
        }
    }
    if !s.ready {
        return content.child(caption("正在准备本机身份与局域网发现…"));
    }
    content = content.child(share_card(&s, dispatch.clone()));
    let mut paired = group();
    let mut nearby = group();
    let (mut known, mut found) = (0, 0);
    for d in s.devices {
        if d.trusted {
            if known > 0 {
                paired = paired.child(line())
            }
            known += 1;
            paired = paired.child(device_row(d, forget, dispatch.clone()));
        } else {
            if found > 0 {
                nearby = nearby.child(line())
            }
            found += 1;
            nearby = nearby.child(device_row(d, forget, dispatch.clone()));
        }
    }
    if known > 0 {
        content = content.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label("已配对"))
                .child(paired),
        );
    }
    if found == 0 {
        nearby = nearby.child(
            view()
                .flex_col()
                .py(px(36.))
                .items_center()
                .gap(px(10.))
                .child(
                    view()
                        .w(px(60.))
                        .h(px(60.))
                        .rounded(px(30.))
                        .items_center()
                        .justify_center()
                        .bg(theme::accent_tint())
                        .child(glyph(RADIO, 34., theme::accent())),
                )
                .child(heading("正在寻找附近的设备"))
                .child(caption("在同一局域网的另一台电脑上打开 Orvyn。"))
                .child(caption(
                    "如果没有发现设备，请检查本地网络权限和网络隔离设置。",
                )),
        );
    }
    content
        .child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label("附近设备"))
                .child(nearby),
        )
        .child(caption(
            "已配对的设备上线后会自动连接并开启双向鼠标共享。按 Esc 可随时暂停。",
        ))
}

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let scanning = signal(false);
    let forget = signal(String::new());
    let scan_dispatch = dispatch.clone();

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .child(page_title("设备"))
        .child(dynamic(move || {
            if !state.get().ready {
                return view().into_element();
            }
            if scanning.get() {
                caption("正在搜索…").into_element()
            } else {
                let scan_dispatch = scan_dispatch.clone();
                action("重新搜索", Kind::Quiet, move || {
                    scan_dispatch(Command::Scan);
                    scanning.set(true);
                    set_timeout(std::time::Duration::from_secs(2), move || {
                        scanning.set(false)
                    });
                })
                .into_element()
            }
        }));

    scroll().flex_1().child(
        view()
            .w_full()
            .p(px(28.))
            .flex_col()
            .gap(px(20.))
            .child(header)
            .child(dynamic(move || {
                device_lists(state.get(), forget, dispatch.clone())
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::sync::{Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn DeviceFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            notice: String::new(),
            devices: vec![
                Device {
                    id: "0123456789".into(),
                    name: "Office".into(),
                    trusted: true,
                    state: State::Connected,
                },
                Device {
                    id: "abcdef0123".into(),
                    name: "PC".into(),
                    trusted: false,
                    state: State::Confirm(7, "156382".into()),
                },
            ],
            share_enabled: true,
            share_config: ShareConfig {
                edge: Edge::Right,
                hz: 500,
            },
            share_state: ShareState::Active("0123456789".into()),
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
    fn pairing_and_forget_confirmation() {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<DeviceFixture>())).unwrap();
        app.wait_for("验证码一致").unwrap();
        let texts = app.screen().texts();
        for digit in ["1", "5", "6", "3", "8", "2"] {
            assert!(texts.contains(&digit));
        }
        app.press("验证码一致").unwrap();
        app.press("双向鼠标共享").unwrap();
        app.press("左侧").unwrap();
        app.press("1000 Hz").unwrap();
        app.press("解除配对").unwrap();
        app.wait_for("确认解除").unwrap();
        app.press("确认解除").unwrap();
        app.wait_for("解除配对").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::Allow(id1, 7),
                Command::SetShareEnabled(false),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Left,
                    hz: 500
                }),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Right,
                    hz: 1000
                }),
                Command::Forget(id2)
            ] if id1 == "abcdef0123" && id2 == "0123456789"
        ));
    }
}
