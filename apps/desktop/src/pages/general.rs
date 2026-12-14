use crate::ui::{
    caption, dot, group, line, page_shell, page_title, pill, section_label, setting_row,
    toggle_switch,
};
use nsh_core::{element::desktop, prelude::*};
use orvyn_session::{ShareState, Snapshot, State};

pub fn page(state: Signal<Snapshot>) -> impl IntoElement {
    let login_enabled = signal(false);
    let login_notice = signal(String::new());

    spawn(async move {
        login_enabled.set(desktop::launch_at_login().await);
    });

    page_shell(
        view()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title("通用与诊断"))
                    .child(caption("后台运行、启动项与局域网链路状态")),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label("托盘与启动"))
                    .child(
                        group()
                            .child(dynamic(move || {
                                let enabled = login_enabled.get();
                                let note = login_notice.get();
                                let subtitle = if note.is_empty() {
                                    "登录后自动在菜单栏启动并恢复局域网连接".to_owned()
                                } else {
                                    note
                                };
                                setting_row(
                                    "登录时自动启动",
                                    subtitle,
                                    toggle_switch("登录时自动启动", enabled, move |next| {
                                        login_notice.set(String::new());
                                        spawn(async move {
                                            match desktop::set_launch_at_login(next).await {
                                                Ok(()) => {
                                                    login_enabled
                                                        .set(desktop::launch_at_login().await);
                                                }
                                                Err(_) => {
                                                    login_notice.set(
                                                        "当前运行方式不支持修改系统登录项（打包版 App 可用）。"
                                                            .into(),
                                                    );
                                                }
                                            }
                                        });
                                    }),
                                )
                            }))
                            .child(line())
                            .child(setting_row(
                                "关闭窗口时最小化到托盘",
                                "点关闭按钮仅隐藏窗口，保持配对重连与鼠标共享运行",
                                pill("已启用"),
                            )),
                    ),
            )
            .child(dynamic(move || {
                let s = state.get();
                let trusted_count = s.devices.iter().filter(|d| d.trusted).count();
                let online_count = s
                    .devices
                    .iter()
                    .filter(|d| matches!(d.state, State::Connected))
                    .count();
                let (perm_label, perm_ok) = match &s.share_state {
                    ShareState::Active(_) => ("正常 · 双向通道运行中".to_owned(), true),
                    ShareState::Idle => ("就绪 · 等待连接后自动激活".to_owned(), true),
                    ShareState::Paused => ("已暂停".to_owned(), true),
                    ShareState::Unavailable(msg) => (msg.clone(), false),
                };
                let local_name = if s.name.is_empty() {
                    "未命名设备".to_owned()
                } else {
                    s.name.clone()
                };

                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label("权限与链路诊断"))
                    .child(
                        group()
                            .child(setting_row(
                                "局域网发现 (mDNS)",
                                format!("本机名称：{local_name} · _orvyn._udp.local."),
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(s.ready))
                                    .child(caption(if s.ready { "运行中" } else { "未就绪" })),
                            ))
                            .child(line())
                            .child(setting_row(
                                "设备连接概览",
                                format!("已配对 {trusted_count} 台 · 当前在线 {online_count} 台"),
                                pill(format!("{online_count} / {trusted_count}")),
                            ))
                            .child(line())
                            .child(setting_row(
                                "输入权限与共享通道",
                                perm_label,
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(perm_ok))
                                    .child(caption(if perm_ok { "正常" } else { "需处理" })),
                            )),
                    )
            })),
    )
}
