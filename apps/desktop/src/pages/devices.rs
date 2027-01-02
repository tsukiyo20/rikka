use crate::{
    i18n, theme,
    ui::{
        DEVICES, Kind, RADIO, action, caption, dot, glyph, group, heading, line, page_shell,
        pin_code, section_label,
    },
};
use nsh_core::prelude::*;
#[cfg(test)]
use rikka_session::Device;
use rikka_session::{Command, Snapshot, State};
use std::sync::Arc;

pub type Dispatcher = Arc<dyn Fn(Command) + Send + Sync>;

fn device_row(
    d: super::selectors::Peer,
    paused: bool,
    can_wake: bool,
    t: &'static i18n::Strings,
    forget: Signal<Option<(String, String)>>,
    chart_peer: Signal<Option<(String, String)>>,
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
        if can_wake {
            let wake_id = id.clone();
            let wake_dispatch = dispatch.clone();
            row = row.child(action(t.dev_wake, Kind::Quiet, move || {
                wake_dispatch(Command::WakePeer(wake_id.clone()))
            }));
        }
        if let Some(prefs) = use_context::<super::sharing::Preferences>() {
            let peer = id.clone();
            row = row.child(crate::ui::route_button(
                t.ws_preferences,
                crate::ui::SLIDERS,
                move || prefs.peer(peer.clone()),
            ));
        }
        let chart_id = id.clone();
        let chart_name = name.clone();
        row = row.child(crate::ui::icon_button(
            t.net_chart_title,
            crate::ui::ACTIVITY,
            move || chart_peer.set(Some((chart_id.clone(), chart_name.clone()))),
        ));
        let trigger_id = id;
        let trigger_name = name;
        row = row.child(crate::ui::icon_button(
            t.dev_unpair,
            crate::ui::MORE_HORIZONTAL,
            move || {
                use nsh_core::element::desktop::MenuItem;
                let id = trigger_id.clone();
                let dev_name = trigger_name.clone();
                crate::ui::open_popup_menu(vec![
                    MenuItem::new(t.dev_unpair)
                        .on_select(move || forget.set(Some((id.clone(), dev_name.clone())))),
                ]);
            },
        ));
    }

    view().flex_col().child(row)
}

fn device_lists(
    s: super::selectors::Devices,
    t: &'static i18n::Strings,
    forget: Signal<Option<(String, String)>>,
    chart_peer: Signal<Option<(String, String)>>,
    dispatch: Dispatcher,
) -> View {
    let mut content = view().w_full().flex_col().gap(px(18.));
    if let Some(notice) = s.notice {
        content =
            content.child(group().child(view().py(px(14.)).child(caption((t.notice)(notice)))));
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
    let adding = use_context::<super::sharing::Preferences>().is_some_and(|p| p.adding.get());
    // Offer to connect every pair of online trusted computers that this one has
    // not yet introduced to each other. N computers need N-1 pairings, not N(N-1)/2.
    let online: Vec<&super::selectors::Peer> = s
        .devices
        .iter()
        .filter(|d| !adding && d.trusted && d.state == State::Connected)
        .collect();
    let mut links = group();
    let mut offered = 0;
    for (i, a) in online.iter().enumerate() {
        for b in &online[i + 1..] {
            let done = s
                .introductions
                .get(&a.id)
                .is_some_and(|set| set.contains(&b.id));
            if done {
                continue;
            }
            if offered > 0 {
                links = links.child(line());
            }
            offered += 1;
            let (ida, idb) = (a.id.clone(), b.id.clone());
            let dispatch = dispatch.clone();
            links = links.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .py(px(14.))
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                text(format!("{} ↔ {}", a.name, b.name))
                                    .truncate()
                                    .text_color(theme::ink())
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(caption(t.dev_link_hint)),
                    )
                    .child(action(t.dev_link_action, Kind::Primary, move || {
                        dispatch(Command::Introduce(ida.clone(), idb.clone()))
                    })),
            );
        }
    }
    if offered > 0 {
        content = content.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.dev_link_title))
                .child(links),
        );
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
            let can_wake =
                matches!(d.state, State::Offline) && !s.all_paused && s.wake_macs.contains(&d.id);
            paired = paired.child(device_row(
                d,
                s.all_paused,
                can_wake,
                t,
                forget,
                chart_peer,
                dispatch.clone(),
            ));
        } else {
            if found > 0 {
                nearby = nearby.child(line())
            }
            found += 1;
            nearby = nearby.child(device_row(
                d,
                s.all_paused,
                false,
                t,
                forget,
                chart_peer,
                dispatch.clone(),
            ));
        }
    }
    let paired_section = view()
        .flex_col()
        .gap(px(8.))
        .child(section_label(t.dev_paired))
        .child(paired);
    let mut paired_section = (known > 0).then_some(paired_section);
    if (!adding || s.network_denied)
        && let Some(v) = paired_section.take()
    {
        content = content.child(v)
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
    content = content.child(
        view()
            .flex_col()
            .gap(px(8.))
            .child(section_label(t.dev_nearby))
            .child(nearby),
    );
    if let Some(v) = paired_section {
        content = content.child(v)
    }
    content.child(caption(t.dev_footer))
}

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let forget: Signal<Option<(String, String)>> = signal(None);
    let chart_peer: Signal<Option<(String, String)>> = signal(None);
    let manual_ip = signal(String::new());
    let manual_open = signal(false);
    let list_dispatch = dispatch.clone();
    let auto_scanned = signal(false);
    let scan_dispatch = dispatch.clone();
    effect(move || {
        if !auto_scanned.get_untracked() && state.with(|s| s.ready && !s.network_denied) {
            auto_scanned.set(true);
            scan_dispatch(Command::Scan);
        }
    });

    let stable_state = computed(move || state.with(super::selectors::devices));
    let lang_key = computed(move || state.with(|s| i18n::current(s.language)));
    let prefs = use_context::<super::sharing::Preferences>();
    let can_try = computed(move || {
        stable_state.with(|s| {
            !s.all_paused
                && s.devices
                    .iter()
                    .any(|d| d.trusted && d.state == State::Connected)
        })
    });
    let header_dispatch = dispatch.clone();
    let header = dynamic(move || {
        let t = i18n::strings(lang_key.get());
        let rescan = header_dispatch.clone();
        let mut actions = view().flex_row().items_center().gap(px(8.));
        if let Some(prefs) = prefs
            && can_try.get()
        {
            actions = actions.child(action(t.guide_try, Kind::Quiet, move || {
                prefs.try_crossing()
            }));
        }
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .child(view().flex_1())
            .child(actions.child(action(t.dev_scan, Kind::Quiet, move || {
                rescan(Command::Scan)
            })))
    });

    let connect_dispatch = dispatch.clone();
    let manual_key = computed(move || {
        state.with(|s| (s.ready, i18n::current(s.language), s.options.all_paused))
    });

    let manual_connect_card = dynamic(move || {
        let (ready, lang, paused) = manual_key.get();
        if !ready {
            return view();
        }
        let t = i18n::strings(lang);
        let send = connect_dispatch.clone();
        view()
            .w_full()
            .flex_col()
            .gap(px(8.))
            .child(crate::ui::ghost_button(
                t.dev_connect_ip_title,
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(section_label(t.dev_connect_ip_title))
                    .child(crate::ui::glyph(
                        if manual_open.get() {
                            crate::ui::CHEVRON_UP
                        } else {
                            crate::ui::CHEVRON_DOWN
                        },
                        13.,
                        crate::theme::muted(),
                    )),
                move || manual_open.set(!manual_open.get_untracked()),
            ))
            .child(if !manual_open.get() {
                view()
            } else {
                group().child(
                    view()
                        .flex_col()
                        .gap(px(10.))
                        .py(px(14.))
                        .child(caption(t.dev_connect_ip_hint))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(view().flex_1().child(crate::ui::text_input(
                                    move || manual_ip.get(),
                                    move |v| manual_ip.set(v.to_owned()),
                                    t.dev_connect_ip_placeholder,
                                )))
                                .child(view().opacity(if paused { 0.45 } else { 1.0 }).child(
                                    action(t.dev_connect_ip_btn, Kind::Primary, move || {
                                        let raw = manual_ip.get_untracked();
                                        if !raw.trim().is_empty() && !paused {
                                            send(Command::ConnectAddress(raw));
                                        }
                                    }),
                                )),
                        ),
                )
            })
    });

    let lists = dynamic(move || {
        let s = stable_state.get();
        let t = i18n::strings(i18n::current(s.language));
        device_lists(s, t, forget, chart_peer, list_dispatch.clone())
    });
    let inner = view().child(header);
    let inner = if prefs.is_some_and(|p| p.adding.get_untracked()) {
        inner.child(manual_connect_card).child(lists)
    } else {
        inner.child(lists).child(manual_connect_card)
    };
    view()
        .relative()
        .flex_1()
        .child(page_shell(inner))
        .child(dynamic({
            let chart_dispatch = dispatch.clone();
            move || {
                let Some((target, dev_name)) = chart_peer.get() else {
                    return view().into_element();
                };
                let t = i18n::strings(lang_key.get());
                super::net_chart::modal(
                    state,
                    target,
                    dev_name,
                    t,
                    chart_dispatch.clone(),
                    move || chart_peer.set(None),
                )
            }
        }))
        .child(dynamic(move || {
            let Some((target, dev_name)) = forget.get() else {
                return view().into_element();
            };
            let t = i18n::strings(lang_key.get());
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
                move || forget.set(None),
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

    #[component]
    fn NoticeFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            ready: true,
            language: LanguagePref::En,
            notice: Some(rikka_session::SessionNotice::PairingEnded),
            ..Default::default()
        });
        view()
            .flex_col()
            .child(action("next", Kind::Quiet, move || {
                state.update(|s| {
                    s.language = match s.language {
                        LanguagePref::En => LanguagePref::Ja,
                        LanguagePref::Ja => LanguagePref::Ko,
                        LanguagePref::Ko => LanguagePref::ZhHant,
                        _ => LanguagePref::ZhHans,
                    }
                })
            }))
            .child(page(state, Arc::new(|_| {})))
    }

    #[test]
    fn visible_notice_follows_language_changes_without_a_new_session_event() {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<NoticeFixture>())).unwrap();
        use i18n::Lang::*;
        let mut previous = None;
        for language in [En, Ja, Ko, ZhHant, ZhHans] {
            if previous.is_some() {
                app.press("next").unwrap();
            }
            let message =
                (i18n::strings(language).notice)(rikka_session::SessionNotice::PairingEnded);
            app.wait_for(message).unwrap();
            if let Some(old) = previous {
                assert!(!app.screen().texts().contains(&old));
            }
            previous = Some(message);
        }
    }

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
    fn denied_lan_offers_settings_when_blocked() {
        let mut app = Headless::start(EngineConfig::new(windowed_root::<DeniedFixture>())).unwrap();
        app.wait_for("打开系统设置").unwrap();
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
        app.wait_for("配对后会自动重连。默认允许双方控制键鼠，可在「设备偏好」中调整。")
            .unwrap();
        let texts = app.screen().texts();
        for digit in ["1", "5", "6", "3", "8", "2"] {
            assert!(texts.contains(&digit));
        }
        app.press("验证码一致").unwrap();
        app.press("解除配对").unwrap();
        app.choose_menu_item("解除配对").unwrap();
        app.wait_for("确认解除").unwrap();
        app.press("确认解除").unwrap();
        app.wait_for("解除配对").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [Command::Scan, Command::Allow(id1, 7), Command::Forget(id2)]
                if id1 == "abcdef0123" && id2 == "0123456789"
        ));
    }

    #[component]
    fn IntroductionFixture() -> impl IntoElement {
        let device = |id: &str, name: &str| Device {
            jitter_ms: 0,
            effective_hz: 0,
            rtt_ms: None,
            sharing: false,
            controlling: false,
            id: id.into(),
            name: name.into(),
            os: "macos".into(),
            app_version: None,
            edge: rikka_session::Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![],
            trusted: true,
            state: State::Connected,
        };
        let state = signal(Snapshot {
            name: "Studio".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            devices: vec![
                device("laptop-id", "Laptop"),
                device("windows-id", "Windows"),
            ],
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(|cmd| {
            INTRODUCED
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .push(cmd);
        });
        let prefs = crate::pages::sharing::Preferences::new(signal(crate::Tab::Workspace));
        provide_context(prefs);
        app_window().id("main").content(move || {
            view()
                .flex_1()
                .flex_col()
                .child(action("Add device", Kind::Quiet, move || prefs.add()))
                .child(page(state, dispatch.clone()))
        })
    }
    static INTRODUCED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[test]
    fn connected_peers_can_be_introduced_to_each_other_with_one_click() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<IntroductionFixture>())).unwrap();
        app.wait_for("让你的电脑互相连接").unwrap();
        app.wait_for("Laptop ↔ Windows").unwrap();
        app.press("互相连接").unwrap();
        app.press("Add device").unwrap();
        app.wait_for("附近设备").unwrap();
        let texts = app.screen().texts();
        assert!(!texts.contains(&"Laptop ↔ Windows"));
        assert!(
            texts.iter().position(|t| *t == "附近设备").unwrap()
                < texts.iter().position(|t| *t == "已配对").unwrap()
        );
        let commands = INTRODUCED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.last(),
            Some(Command::Introduce(a, b)) if a == "laptop-id" && b == "windows-id"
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
        app.wait_for("版本不匹配 · 请更新本机 rikka · Windows · v2.0.0")
            .unwrap();
        assert!(!app.screen().texts().contains(&"配对"));
    }

    static WOKEN: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn OfflineWakeFixture() -> impl IntoElement {
        let mut s = Snapshot {
            name: "Win".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            devices: vec![Device {
                jitter_ms: 0,
                effective_hz: 0,
                rtt_ms: None,
                sharing: false,
                controlling: false,
                id: "mac-studio-id".into(),
                name: "Mac Studio".into(),
                os: "macos".into(),
                app_version: None,
                edge: rikka_session::Edge::Left,
                pos: None,
                hidden: false,
                displays: vec![],
                trusted: true,
                state: State::Offline,
            }],
            ..Snapshot::default()
        };
        s.options
            .wake_macs
            .insert("mac-studio-id".into(), "10:22:33:44:55:66".into());
        let state = signal(s);
        let dispatch: Dispatcher = Arc::new(|cmd| {
            WOKEN
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .push(cmd);
        });
        app_window()
            .id("main")
            .content(move || page(state, dispatch.clone()))
    }

    #[test]
    fn offline_paired_device_with_cached_mac_shows_wake_button() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<OfflineWakeFixture>())).unwrap();
        app.wait_for("唤醒").unwrap();
        app.press("唤醒").unwrap();
        let commands = WOKEN.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.last(),
            Some(Command::WakePeer(id)) if id == "mac-studio-id"
        ));
    }
}
