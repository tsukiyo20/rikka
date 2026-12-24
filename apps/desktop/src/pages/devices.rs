use crate::{
    i18n, theme,
    ui::{
        DEVICES, Kind, RADIO, action, caption, dot, glyph, group, heading, line, page_shell,
        pin_code, section_label,
    },
};
use nsh_core::prelude::*;
use rikka_session::{Command, Device, Snapshot, State};
use std::sync::Arc;

pub type Dispatcher = Arc<dyn Fn(Command) + Send + Sync>;

fn device_row(
    d: Device,
    paused: bool,
    t: &'static i18n::Strings,
    forget: Signal<Option<(String, String)>>,
    dispatch: Dispatcher,
) -> View {
    let id = d.id;
    let name = d.name.clone();
    let (status, online) = match d.state {
        State::Offline => (t.dev_status_offline, false),
        State::Connecting => (t.dev_status_connecting, false),
        State::Connected => (t.dev_status_connected, true),
        State::Confirm(..) => (t.dev_status_confirm, false),
        State::Waiting(..) => (t.dev_status_waiting, false),
        State::IncompatibleProtocol { local, peer } => (
            if peer > local {
                t.dev_status_update_local
            } else {
                t.dev_status_update_peer
            },
            false,
        ),
        State::Nearby if paused => (t.paused_all, false),
        State::Nearby if d.trusted => (t.dev_status_reconnecting, false),
        State::Nearby => (t.dev_status_nearby, false),
    };
    let os = match d.os.as_str() {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "LAN",
    };
    let mut detail = format!("{status} · {os}");
    if let Some(ver) = d.app_version.as_deref().filter(|s| !s.is_empty()) {
        detail.push_str(&format!(" · v{ver}"));
    }
    let metric = match (d.rtt_ms, d.sharing) {
        (Some(rtt), true) if d.effective_hz > 0 => {
            Some(format!("{rtt} ms · {} Hz", d.effective_hz))
        }
        (Some(rtt), _) => Some(format!("{rtt} ms")),
        (None, true) if d.effective_hz > 0 => Some(format!("{} Hz", d.effective_hz)),
        _ => None,
    };
    if metric.is_none() && d.sharing {
        detail.push_str(&format!(" · {} Hz", d.effective_hz));
    }
    let summary = view()
        .flex_1()
        .flex_col()
        .gap(px(4.))
        .child(
            text(d.name)
                .truncate()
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
                .child(caption(detail)),
        );
    let mut row = view()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .py(px(14.))
        .child(glyph(
            DEVICES,
            22.,
            if online { theme::ink() } else { theme::muted() },
        ))
        .child(summary);
    if let Some(badge) = metric {
        row = row.child(crate::ui::pill(badge));
    }

    let key = id.clone();
    match d.state {
        State::Confirm(n, code) => {
            let cancel_id = id.clone();
            let cancel_dispatch = dispatch.clone();
            let allow_dispatch = dispatch;
            return view()
                .flex_col()
                .child(row)
                .child(view().pb(px(10.)).child(caption(t.grant_hint)))
                .child(
                    view()
                        .flex_row()
                        .pb(px(16.))
                        .gap(px(10.))
                        .items_center()
                        .child(pin_code(&code))
                        .child(view().flex_1())
                        .child(action(t.dev_cancel, Kind::Quiet, move || {
                            cancel_dispatch(Command::Cancel(cancel_id.clone(), n))
                        }))
                        .child(action(t.dev_codes_match, Kind::Primary, move || {
                            allow_dispatch(Command::Allow(key.clone(), n))
                        })),
                );
        }
        State::Waiting(n) => {
            return view().flex_col().child(row.child(action(
                t.dev_cancel,
                Kind::Quiet,
                move || dispatch(Command::Cancel(key.clone(), n)),
            )));
        }
        State::Nearby if !d.trusted && !paused => {
            return view().flex_col().child(row.child(action(
                t.dev_pair,
                Kind::Primary,
                move || dispatch(Command::Pair(key.clone())),
            )));
        }
        _ => {}
    }

    if d.trusted {
        let trigger_id = id;
        let trigger_name = name;
        row = row.child(crate::ui::icon_button(
            t.dev_unpair,
            "•••",
            move || {
                use nsh_core::element::desktop::{MenuItem, popup_menu};
                let id = trigger_id.clone();
                let dev_name = trigger_name.clone();
                drop(popup_menu(vec![MenuItem::new(t.dev_unpair).on_select(
                    move || forget.set(Some((id.clone(), dev_name.clone()))),
                )]));
            },
        ));
    }

    view().flex_col().child(row)
}

fn device_lists(
    s: Snapshot,
    t: &'static i18n::Strings,
    forget: Signal<Option<(String, String)>>,
    dispatch: Dispatcher,
) -> View {
    let mut content = view().w_full().flex_col().gap(px(18.));
    if !s.notice.is_empty() {
        content = content.child(group().child(view().py(px(14.)).child(caption(s.notice))));
        if !s.ready {
            return content;
        }
    }
    if !s.ready {
        return content.child(caption(t.dev_preparing));
    }
    #[cfg(target_os = "macos")]
    if s.network_denied {
        content = content.child(group().child(crate::ui::setting_row(
            t.lan,
            t.network_denied,
            action(
                t.settings,
                Kind::Primary,
                super::setup::open_network_settings,
            ),
        )));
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
            paired = paired.child(device_row(
                d,
                s.options.all_paused,
                t,
                forget,
                dispatch.clone(),
            ));
        } else {
            if found > 0 {
                nearby = nearby.child(line())
            }
            found += 1;
            nearby = nearby.child(device_row(
                d,
                s.options.all_paused,
                t,
                forget,
                dispatch.clone(),
            ));
        }
    }
    if known > 0 {
        content = content.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.dev_paired))
                .child(paired),
        );
    }
    if found == 0 && !s.network_denied {
        nearby = nearby.child(
            view()
                .flex_col()
                .py(px(28.))
                .items_center()
                .gap(px(10.))
                .child(
                    view()
                        .w(px(56.))
                        .h(px(56.))
                        .rounded(px(28.))
                        .items_center()
                        .justify_center()
                        .bg(theme::accent_tint())
                        .child(glyph(RADIO, 30., theme::accent())),
                )
                .child(heading(t.dev_searching_title))
                .child(caption(t.dev_searching_line1))
                .child(caption(t.dev_searching_line2)),
        );
    }
    if found == 0 && s.network_denied {
        return content;
    }
    content
        .child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.dev_nearby))
                .child(nearby),
        )
        .child(caption(t.dev_footer))
}

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let scanning = signal(false);
    let forget: Signal<Option<(String, String)>> = signal(None);
    let scan_dispatch = dispatch.clone();
    let list_dispatch = dispatch.clone();

    let header = dynamic(move || {
        let s = state.get();
        let t = i18n::strings(i18n::current(s.language));
        let mut row = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(crate::ui::page_header(DEVICES, t.nav_devices, ""));
        if s.ready {
            row = row.child(if scanning.get() {
                caption(t.dev_scanning).into_element()
            } else {
                let scan_dispatch = scan_dispatch.clone();
                action(t.dev_rescan, Kind::Quiet, move || {
                    scan_dispatch(Command::Scan);
                    scanning.set(true);
                    set_timeout(std::time::Duration::from_secs(2), move || {
                        scanning.set(false)
                    });
                })
                .into_element()
            });
        }
        row
    });

    view()
        .relative()
        .flex_1()
        .child(page_shell(view().child(header).child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            device_lists(s, t, forget, list_dispatch.clone())
        }))))
        .child(dynamic(move || {
            let Some((target, dev_name)) = forget.get() else {
                return view();
            };
            let t = i18n::strings(i18n::current(state.get().language));
            let confirm_dispatch = dispatch.clone();
            crate::ui::modal(
                t.dev_unpair,
                view().child(caption(format!("{dev_name} · {}", t.dev_unpair_hint))),
                view()
                    .child(action(t.dev_cancel, Kind::Quiet, move || forget.set(None)))
                    .child(action(t.dev_unpair_confirm, Kind::Delete, move || {
                        forget.set(None);
                        confirm_dispatch(Command::Forget(target.clone()));
                    })),
            )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::LanguagePref;
    use std::sync::{Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn DeviceFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            devices: vec![
                Device {
                    jitter_ms: 0,
                    effective_hz: 0,
                    rtt_ms: None,
                    sharing: false,
                    controlling: false,
                    id: "0123456789".into(),
                    name: "Office".into(),
                    os: "macos".into(),
                    app_version: Some("1.0.2".into()),
                    edge: rikka_session::Edge::Right,
                    pos: None,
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
                    id: "abcdef0123".into(),
                    name: "PC".into(),
                    os: "windows".into(),
                    app_version: None,
                    edge: rikka_session::Edge::Left,
                    pos: None,
                    hidden: false,
                    displays: vec![],
                    trusted: false,
                    state: State::Confirm(7, "156382".into()),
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
            .content(move || page(state, dispatch.clone()))
    }

    #[cfg(target_os = "macos")]
    #[component]
    fn DeniedFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            ready: true,
            network_denied: true,
            language: LanguagePref::ZhHans,
            ..Default::default()
        });
        app_window().id("main").content(move || {
            page(
                state,
                Arc::new(move |cmd| {
                    if matches!(cmd, Command::Scan) {
                        state.update(|s| s.network_denied = false);
                    }
                }),
            )
        })
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn denied_lan_offers_settings_and_rescan_restores_search() {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<DeniedFixture>())).unwrap();
        app.wait_for("打开系统设置").unwrap();
        app.press("重新搜索").unwrap();
        app.wait_for(crate::i18n::strings(crate::i18n::Lang::ZhHans).dev_searching_title)
            .unwrap();
        assert!(!app.screen().texts().contains(&"打开系统设置"));
    }

    #[test]
    fn pairing_and_forget_confirmation() {
        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<DeviceFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("验证码一致").unwrap();
        app.wait_for("配对后会自动重连。默认允许双方控制键鼠，可在「共享」中调整。")
            .unwrap();
        let texts = app.screen().texts();
        for digit in ["1", "5", "6", "3", "8", "2"] {
            assert!(texts.contains(&digit));
        }
        app.press("验证码一致").unwrap();
        app.press("•••").unwrap();
        app.choose_menu_item("解除配对").unwrap();
        app.wait_for("确认解除").unwrap();
        app.press("确认解除").unwrap();
        app.wait_for("•••").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [Command::Allow(id1, 7), Command::Forget(id2)]
                if id1 == "abcdef0123" && id2 == "0123456789"
        ));
    }

    #[component]
    fn IncompatibleFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            devices: vec![Device {
                jitter_ms: 0,
                effective_hz: 0,
                rtt_ms: None,
                sharing: false,
                controlling: false,
                id: "peer-v2".into(),
                name: "NewerPC".into(),
                os: "windows".into(),
                app_version: Some("2.0.0".into()),
                edge: rikka_session::Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![],
                trusted: false,
                state: State::IncompatibleProtocol { local: 1, peer: 2 },
            }],
            ..Snapshot::default()
        });
        app_window()
            .id("main")
            .content(move || page(state, Arc::new(|_| {})))
    }

    #[test]
    fn incompatible_protocol_peer_shows_update_hint_without_pair_button() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<IncompatibleFixture>())).unwrap();
        app.wait_for("协议不兼容 · 请更新本机 Rikka · Windows · v2.0.0")
            .unwrap();
        assert!(!app.screen().texts().contains(&"配对"));
    }
}
