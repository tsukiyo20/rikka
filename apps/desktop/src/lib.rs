mod preview;
mod theme;
mod ui;
use nsh_core::{element::desktop::window as app_window, prelude::*};
use orvyn_session::{Client, Command, Device, Snapshot, State};
use std::sync::OnceLock;
use ui::*;

static CLIENT: OnceLock<Client> = OnceLock::new();
pub fn start_network() {
    CLIENT.get_or_init(Client::start);
}
pub fn stop_network() {
    if let Some(c) = CLIENT.get() {
        c.stop()
    }
}
fn send(command: Command) {
    if let Some(c) = CLIENT.get() {
        c.send(command)
    }
}
#[native_module("orvyn/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

fn device(d: Device, forget: Signal<String>) -> View {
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
        .child(
            view()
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
                ),
        );
    let key = id.clone();
    let mut block = view().flex_col();
    match d.state {
        State::Confirm(n, code) => {
            let cancel = id.clone();
            return block.child(row).child(
                view()
                    .flex_row()
                    .pb(px(16.))
                    .gap(px(8.))
                    .items_center()
                    .child(
                        text(format!("{}  {}", &code[..3], &code[3..]))
                            .text_size(px(26.))
                            .text_color(theme::accent())
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(view().flex_1())
                    .child(action("取消", Kind::Quiet, move || {
                        send(Command::Cancel(cancel.clone(), n))
                    }))
                    .child(action("验证码一致", Kind::Primary, move || {
                        send(Command::Allow(key.clone(), n))
                    })),
            );
        }
        State::Waiting(n) => {
            return block.child(row.child(action("取消", Kind::Quiet, move || {
                send(Command::Cancel(key.clone(), n))
            })));
        }
        State::Nearby if !d.trusted => {
            return block.child(row.child(action("配对", Kind::Primary, move || {
                send(Command::Pair(key.clone()))
            })));
        }
        _ => {}
    }
    if d.trusted {
        if forget.get() == id {
            block = block.child(row).child(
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
                        send(Command::Forget(key.clone()))
                    })),
            );
            return block;
        }
        row = row.child(action("解除配对", Kind::Quiet, move || {
            forget.set(key.clone())
        }));
    }
    block.child(row)
}
fn devices(s: Snapshot, forget: Signal<String>, scanning: Signal<bool>) -> View {
    let mut body = view().w_full().p(px(28.)).flex_col().gap(px(20.));
    let mut header = view().flex_row().items_center().justify_between().child(
        text("设备")
            .text_color(theme::ink())
            .text_size(px(28.))
            .font_weight(FontWeight::BOLD),
    );
    if s.ready {
        header = header.child(if scanning.get() {
            caption("正在搜索…").into_element()
        } else {
            action("重新搜索", Kind::Quiet, move || {
                send(Command::Scan);
                scanning.set(true);
                set_timeout(std::time::Duration::from_secs(2), move || {
                    scanning.set(false)
                });
            })
            .into_element()
        });
    }
    body = body.child(header);
    if !s.notice.is_empty() {
        body = body.child(group().child(view().py(px(14.)).child(caption(s.notice))));
        if !s.ready {
            return body;
        }
    }
    if !s.ready {
        return body.child(caption("正在准备本机身份与局域网发现…"));
    }
    let mut paired = group();
    let mut nearby = group();
    let (mut known, mut found) = (0, 0);
    for d in s.devices {
        if d.trusted {
            if known > 0 {
                paired = paired.child(line())
            }
            known += 1;
            paired = paired.child(device(d, forget));
        } else {
            if found > 0 {
                nearby = nearby.child(line())
            }
            found += 1;
            nearby = nearby.child(device(d, forget));
        }
    }
    if known > 0 {
        body = body.child(
            view()
                .flex_col()
                .gap(px(10.))
                .child(heading("已配对"))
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
    body.child(
        view()
            .flex_col()
            .gap(px(10.))
            .child(heading("附近设备"))
            .child(nearby),
    )
    .child(caption(
        "已配对的设备上线后会自动连接。当前版本仅建立连接，不共享输入。",
    ))
}
#[component]
pub fn App() -> impl IntoElement {
    let previewing = signal(false);
    let scanning = signal(false);
    let forget = signal(String::new());
    let state = signal(CLIENT.get().map(Client::snapshot).unwrap_or_default());
    if let Some(mut client) = CLIENT.get().cloned() {
        spawn(async move {
            while let Some(value) = client.changed().await {
                if value
                    .devices
                    .iter()
                    .any(|d| matches!(d.state, State::Confirm(..)))
                {
                    previewing.set(false);
                }
                state.set(value)
            }
        });
    }
    app_window().id("main").content(move || {
        view()
            .flex_1()
            .flex_row()
            .bg(theme::window_bg())
            .child(
                view()
                    .w(px(194.))
                    .flex_none()
                    .flex_col()
                    .p(px(14.))
                    .gap(px(5.))
                    .bg(theme::sidebar_bg())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(9.))
                            .px(px(9.))
                            .py(px(18.))
                            .child(glyph(RADIO, 25., theme::accent()))
                            .child(
                                text("Orvyn")
                                    .text_size(px(21.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::ink()),
                            ),
                    )
                    .child(dynamic(move || {
                        let active = previewing.get();
                        view()
                            .flex_col()
                            .gap(px(4.))
                            .child(nav("设备", DEVICES, !active, move || {
                                previewing.set(false)
                            }))
                            .child(nav("屏幕布局", LAYOUT, active, move || {
                                previewing.set(true)
                            }))
                    }))
                    .child(view().flex_1())
                    .child(line())
                    .child(dynamic(move || {
                        let s = state.get();
                        view()
                            .flex_col()
                            .gap(px(5.))
                            .p(px(8.))
                            .child(caption("本机"))
                            .child(text(s.name).text_color(theme::ink()).text_size(px(13.)))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.))
                                    .items_center()
                                    .child(dot(s.ready))
                                    .child(caption(if s.ready {
                                        "局域网发现已开启"
                                    } else {
                                        "未就绪"
                                    })),
                            )
                    })),
            )
            .child(view().w(px(0.5)).bg(theme::sidebar_divider()))
            .child(dynamic(move || {
                if previewing.get() {
                    preview::preview().into_element()
                } else {
                    scroll()
                        .flex_1()
                        .child(dynamic(move || devices(state.get(), forget, scanning)))
                        .into_element()
                }
            }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};

    #[component]
    fn DeviceFixture() -> impl IntoElement {
        let forget = signal(String::new());
        let scan = signal(false);
        app_window().id("main").content(move || {
            dynamic(move || {
                devices(
                    Snapshot {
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
                    },
                    forget,
                    scan,
                )
            })
        })
    }
    #[test]
    fn pairing_and_forget_confirmation() {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<DeviceFixture>())).unwrap();
        app.wait_for("验证码一致").unwrap();
        assert!(app.screen().texts().contains(&"156  382"));
        app.press("解除配对").unwrap();
        app.wait_for("确认解除").unwrap();
        app.press("确认解除").unwrap();
        app.wait_for("解除配对").unwrap();
    }
}
