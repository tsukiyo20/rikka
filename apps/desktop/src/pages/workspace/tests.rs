use super::*;
use nsh_core::element::desktop::window as app_window;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use rikka_session::LanguagePref;
use rikka_session::{Edge, State};
use std::sync::{Arc, Mutex, OnceLock};

static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

#[test]
fn physical_4k_resolution_multiplies_logical_points_by_scale() {
    let d = DisplayInfo {
        probe: Default::default(),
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
    assert_eq!(format_resolution(&d, "macos"), "≈3840×2160 · 2.0x");
}

#[component]
fn MultiDisplayFixture() -> impl IntoElement {
    let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
    log.lock().unwrap().clear();
    let state = signal(Snapshot {
        presets: vec!["Work".into()],
        layout_only: ["Work".into()].into(),
        pinned: vec!["Work".into()],
        name: "StudioMac".into(),
        os: "macos".into(),
        ready: true,
        language: LanguagePref::ZhHans,
        local_displays: vec![
            DisplayInfo {
                probe: rikka_session::Probe {
                    mm: Some((702, 389)),
                    rotation: Some(0),
                    ..Default::default()
                },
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
                probe: rikka_session::Probe {
                    mm: Some((320, 200)),
                    ..Default::default()
                },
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
                app_version: None,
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
                app_version: None,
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
    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<MultiDisplayFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config
    })
    .unwrap();
    app.wait_for("当前布局").unwrap();
    assert!(!app.screen().texts().contains(&"工作空间名称"));
    let texts = app.screen().texts();
    assert!(texts.contains(&"macOS"), "{texts:?}");
    assert!(!texts.iter().any(|s| s.starts_with("31.6″")), "{texts:?}");
    app.press("当前布局").unwrap();
    app.press("Work").unwrap();
    app.press("屏幕设置").unwrap();
    app.wait_for("Studio Display").unwrap();
    let texts = app.screen().texts();
    assert!(texts.iter().any(|s| s.contains("31.6″")), "{texts:?}");
    assert!(texts.iter().any(|s| s.contains("14.9″")), "{texts:?}");
    assert!(texts.contains(&"参与本机布局"));
    assert!(texts.contains(&"Built-in Retina"));
    assert!(!texts.contains(&"尺寸对比"));
    assert!(!texts.iter().any(|s| s.contains("(4000, 540)")));
    assert!(texts.contains(&"MacBook"));
    assert!(texts.contains(&"DevBox"));

    app.press("完成").unwrap();
    app.drag(
        "MacBook >> nth=0",
        point(px(-50.), px(20.)),
        Default::default(),
    )
    .unwrap();
    app.press("屏幕设置").unwrap();
    app.press("隐藏离线设备").unwrap();
    app.press("隐藏此屏 >> nth=1").unwrap();
    app.press("下 >> nth=0").unwrap();
    app.press("重置排列").unwrap();
    app.press("完成").unwrap();
    app.press("当前布局").unwrap();
    app.press("另存为新工作空间…").unwrap();
    app.type_text("text:工作空间名称", "桌面").unwrap();
    app.press("保存工作空间").unwrap();
    app.press("当前布局").unwrap();
    app.press("Work").unwrap();
    app.press("当前布局").unwrap();
    app.press("切源快捷键").unwrap();
    app.press("Work >> nth=1").unwrap();
    app.press(&key_label(3)).unwrap();
    app.press("当前布局").unwrap();
    app.press("本机窗口位置").unwrap();
    app.press("Work >> nth=1").unwrap();
    app.press("记住当前窗口并随布局恢复").unwrap();
    app.press("屏幕设置").unwrap();
    app.press("添加规则").unwrap();
    app.choose_menu_item("Work > 设备连接 > MacBook").unwrap();
    app.press("添加规则").unwrap();
    app.choose_menu_item("Work > 回到当前屏幕排列").unwrap();
    app.press("本机无屏幕时自动切到").unwrap();
    app.press("MacBook").unwrap();

    let commands = RECORDED.get().unwrap().lock().unwrap();
    assert!(matches!(
        commands.as_slice(),
        [
            Command::ActivatePreset(_),Command::SetPeerPosition(_,_,_,_),Command::SetHideOffline(true),
            Command::SetDisplayHidden {
                peer_id: None,
                display_id,
                hidden: true
            },
            Command::SetPeerEdge(id, Edge::Bottom),
            Command::ResetLayout,
            Command::SavePreset(name),Command::ActivatePreset(work),Command::BindPreset(bound,3),Command::Windows(_,rikka_session::WindowAction::Remember),
            Command::Automation(rikka_session::AutomationEdit::Add(_,rikka_session::Trigger::Connected(_))),
            Command::Automation(rikka_session::AutomationEdit::Add(_,rikka_session::Trigger::Desktop(_))),
            Command::SetRelay(Some(target)),
        ] if name=="桌面" && work=="Work" && bound=="Work" && target=="peer-mac-2" && display_id == "mac-side" && id == "peer-mac-2"
    ));
}

static SHARED_UNLINKED_RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();
static SHARED_LINKED_RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

#[component]
fn SharedMonitorUnlinkedFixture() -> impl IntoElement {
    let log = SHARED_UNLINKED_RECORDED.get_or_init(|| Mutex::new(Vec::new()));
    log.lock().unwrap().clear();
    let state = signal(Snapshot {
        name: "MacStudio".into(),
        os: "macos".into(),
        ready: true,
        language: LanguagePref::ZhHans,
        local_displays: vec![DisplayInfo {
            probe: rikka_session::Probe {
                mm: Some((702, 389)),
                fingerprint: Some("84122b88".into()),
                input: rikka_session::InputStatus::NoReply,
                ..Default::default()
            },
            id: "mac-tcl".into(),
            name: "TCL R32U81".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 2.0,
            primary: true,
            hidden: false,
        }],
        devices: vec![Device {
            jitter_ms: 0,
            effective_hz: 0,
            rtt_ms: None,
            sharing: false,
            controlling: false,
            id: "peer-win".into(),
            name: "Tsuki".into(),
            os: "windows".into(),
            app_version: None,
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![DisplayInfo {
                probe: rikka_session::Probe {
                    mm: Some((698, 393)),
                    fingerprint: Some("84122b88".into()),
                    input: rikka_session::InputStatus::Source(15),
                    ..Default::default()
                },
                id: "win-tcl".into(),
                name: "TCL R32U81".into(),
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
                scale: 1.5,
                primary: true,
                hidden: false,
            }],
            trusted: true,
            state: State::Connected,
        }],
        ..Snapshot::default()
    });
    let dispatch: Dispatcher = Arc::new(|cmd| {
        if let Some(log) = SHARED_UNLINKED_RECORDED.get() {
            log.lock().unwrap().push(cmd);
        }
    });
    app_window()
        .id("shared-unlinked")
        .content(move || page(state, dispatch.clone(), || {}))
}

#[component]
fn SharedMonitorLinkedFixture() -> impl IntoElement {
    let log = SHARED_LINKED_RECORDED.get_or_init(|| Mutex::new(Vec::new()));
    log.lock().unwrap().clear();
    let mut plan = rikka_session::PanelPlan::default();
    plan.links.push(rikka_session::PanelLink {
        local: "mac-tcl".into(),
        remote: "win-tcl".into(),
        on_peer: false,
        elsewhere: false,
        wiring: rikka_session::Wiring {
            here: Some(17),
            there: Some(15),
        },
        local_fingerprint: None,
        remote_fingerprint: None,
    });
    let mut panels = std::collections::BTreeMap::new();
    panels.insert("peer-win".into(), plan);
    let mut grants = std::collections::BTreeMap::new();
    grants.insert(("peer-win".into(), "mac-tcl".into()), true);
    let mut diagnostics = std::collections::BTreeMap::new();
    diagnostics.insert(
        "peer-win".into(),
        rikka_session::Diagnostics {
            generation: 7,
            ..Default::default()
        },
    );
    let state = signal(Snapshot {
        name: "MacStudio".into(),
        os: "macos".into(),
        ready: true,
        language: LanguagePref::ZhHans,
        local_displays: vec![DisplayInfo {
            probe: rikka_session::Probe {
                mm: Some((702, 389)),
                fingerprint: Some("84122b88".into()),
                input: rikka_session::InputStatus::Source(17),
                ..Default::default()
            },
            id: "mac-tcl".into(),
            name: "TCL R32U81".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 2.0,
            primary: true,
            hidden: false,
        }],
        devices: vec![Device {
            jitter_ms: 0,
            effective_hz: 0,
            rtt_ms: None,
            sharing: false,
            controlling: false,
            id: "peer-win".into(),
            name: "Tsuki".into(),
            os: "windows".into(),
            app_version: None,
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![DisplayInfo {
                probe: rikka_session::Probe {
                    mm: Some((698, 393)),
                    fingerprint: Some("84122b88".into()),
                    input: rikka_session::InputStatus::NoReply,
                    ..Default::default()
                },
                id: "win-tcl".into(),
                name: "TCL R32U81".into(),
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
                scale: 1.5,
                primary: true,
                hidden: false,
            }],
            trusted: true,
            state: State::Connected,
        }],
        panels,
        grants,
        diagnostics,
        ..Snapshot::default()
    });
    let dispatch: Dispatcher = Arc::new(move |cmd| {
        if matches!(cmd, Command::Monitor { grant: None, .. }) {
            state.update(|s| s.switch_status = rikka_session::SwitchStatus::Pending);
        }
        if let Some(log) = SHARED_LINKED_RECORDED.get() {
            log.lock().unwrap().push(cmd);
        }
    });
    app_window().id("shared-linked").content(move || {
        view()
            .flex_1()
            .child(page(state, dispatch.clone(), || {}))
            .child(crate::ui::modal_host())
    })
}

#[test]
fn unlinked_shared_monitor_banner_opens_modal_and_links_recommended_peer() {
    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<SharedMonitorUnlinkedFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config.environment.window = size(px(820.), px(580.));
        config
    })
    .unwrap();
    app.wait_for("去配置").unwrap();
    for selector in ["当前布局", "去配置", "键鼠共享"] {
        let layout = app
            .screen()
            .layout(selector)
            .unwrap()
            .unwrap_or_else(|| panic!("missing layout for {selector}"));
        assert!(
            !layout.hidden && !layout.clipped,
            "element `{selector}` is clipped or hidden at 820×580: {layout:?}"
        );
    }
    let texts = app.screen().texts();
    assert!(
        texts.iter().any(|s| s.contains("检测到共享显示器")),
        "{texts:?}"
    );
    app.press("去配置").unwrap();
    app.wait_for("共享显示器设置").unwrap();
    let modal_title = app.screen().layout("共享显示器设置").unwrap().unwrap();
    assert!(
        !modal_title.hidden && !modal_title.clipped,
        "modal title clipped: {modal_title:?}"
    );
    app.press("对应的对端屏幕").unwrap();
    app.choose_menu_item("推荐匹配 · Tsuki · TCL R32U81 (3840×2160)")
        .unwrap();
    app.press("完成").unwrap();

    let commands = SHARED_UNLINKED_RECORDED.get().unwrap().lock().unwrap();
    assert!(matches!(
        commands.as_slice(),
        [Command::ConfigurePanel {
            peer,
            screen,
            target: Some((remote, false)),
        }] if peer == "peer-win" && screen == "mac-tcl" && remote == "win-tcl"
    ));
}

#[test]
fn linked_monitor_requires_confirmation_and_shows_noreply_hint() {
    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<SharedMonitorLinkedFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config
    })
    .unwrap();
    app.wait_for("共享显示器").unwrap();
    app.wait_for("切换输入源至 Tsuki · DP 1").unwrap();
    app.press("切换输入源至 Tsuki · DP 1").unwrap();
    app.wait_for("切换显示器输入源？").unwrap();
    app.press("取消").unwrap();
    assert!(
        SHARED_LINKED_RECORDED
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .is_empty()
    );
    app.press("切换输入源至 Tsuki · DP 1").unwrap();
    app.press("切换").unwrap();
    app.wait_for("id:monitor-feedback").unwrap();
    assert_eq!(
        app.screen()
            .texts()
            .iter()
            .filter(|v| **v == i18n::strings(i18n::Lang::ZhHans).busy_ddc)
            .count(),
        1
    );
    app.press("输入源设置").unwrap();
    app.wait_for("共享显示器设置").unwrap();
    let texts = app.screen().texts();
    assert!(
        texts.iter().any(|s| s.contains("无响应")),
        "expected NoReply explanation in modal: {texts:?}"
    );
    for sel in ["对应的对端屏幕", "本机 >> nth=1", "Tsuki >> nth=1"] {
        let lay = app.screen().layout(sel).unwrap();
        assert!(
            lay.as_ref().is_some_and(|l| !l.hidden && !l.clipped),
            "modal control `{sel}` hidden or clipped: {lay:?}"
        );
    }
    app.press("解除共享关联").unwrap();

    let commands = SHARED_LINKED_RECORDED.get().unwrap().lock().unwrap();
    assert!(matches!(
        commands.as_slice(),
        [
            Command::Monitor {
                generation: 7,
                peer,
                screen,
                grant: None,
                ..
            },
            Command::ConfigurePanel {
                peer: unlink_peer,
                screen: unlink_screen,
                target: None,
            }
        ] if peer == "peer-win"
            && screen == "mac-tcl"
            && unlink_peer == "peer-win"
            && unlink_screen == "mac-tcl"
    ));
}

static REBIND_RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

#[component]
fn StaleLinkRebindFixture() -> impl IntoElement {
    let log = REBIND_RECORDED.get_or_init(|| Mutex::new(Vec::new()));
    log.lock().unwrap().clear();
    let mut plan = rikka_session::PanelPlan::default();
    // Simulate win-tcl still linked to a stale/other local display ID.
    plan.links.push(rikka_session::PanelLink {
        local: "mac-stale-id".into(),
        remote: "win-tcl".into(),
        on_peer: false,
        elsewhere: false,
        wiring: Default::default(),
        local_fingerprint: None,
        remote_fingerprint: None,
    });
    let mut panels = std::collections::BTreeMap::new();
    panels.insert("peer-win".into(), plan);
    let state = signal(Snapshot {
        name: "MacStudio".into(),
        os: "macos".into(),
        ready: true,
        language: LanguagePref::ZhHans,
        local_displays: vec![DisplayInfo {
            probe: rikka_session::Probe {
                mm: Some((702, 389)),
                fingerprint: Some("84122b88".into()),
                input: rikka_session::InputStatus::Source(16),
                ..Default::default()
            },
            id: "mac-tcl".into(),
            name: "TCL R32U81".into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 2.0,
            primary: true,
            hidden: false,
        }],
        devices: vec![Device {
            jitter_ms: 0,
            effective_hz: 0,
            rtt_ms: None,
            sharing: false,
            controlling: false,
            id: "peer-win".into(),
            name: "Tsuki".into(),
            os: "windows".into(),
            app_version: None,
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![DisplayInfo {
                probe: rikka_session::Probe {
                    mm: Some((698, 393)),
                    fingerprint: Some("84122b88".into()),
                    input: rikka_session::InputStatus::Source(15),
                    ..Default::default()
                },
                id: "win-tcl".into(),
                name: "TCL R32U81".into(),
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
                scale: 1.5,
                primary: true,
                hidden: false,
            }],
            trusted: true,
            state: State::Connected,
        }],
        panels,
        ..Snapshot::default()
    });
    let dispatch: Dispatcher = Arc::new(|cmd| {
        if let Some(log) = REBIND_RECORDED.get() {
            log.lock().unwrap().push(cmd);
        }
    });
    app_window()
        .id("rebind-stale")
        .content(move || page(state, dispatch.clone(), || {}))
}

#[test]
fn stale_or_other_local_link_still_allows_rebinding_peer_display() {
    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<StaleLinkRebindFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config
    })
    .unwrap();
    app.wait_for("去配置").unwrap();
    app.press("去配置").unwrap();
    app.wait_for("共享显示器设置").unwrap();
    app.press("对应的对端屏幕").unwrap();
    app.choose_menu_item("推荐匹配 · Tsuki · TCL R32U81 (3840×2160)")
        .unwrap();

    let commands = REBIND_RECORDED.get().unwrap().lock().unwrap();
    assert!(matches!(
        commands.as_slice(),
        [
            Command::ConfigurePanel {
                peer: old_peer,
                screen: old_screen,
                target: None,
            },
            Command::ConfigurePanel {
                peer,
                screen,
                target: Some((remote, false)),
            }
        ] if old_peer == "peer-win"
            && old_screen == "mac-stale-id"
            && peer == "peer-win"
            && screen == "mac-tcl"
            && remote == "win-tcl"
    ));
}

#[test]
fn popup_menu_callback_survives_mid_menu_snapshot_update() {
    static MID_MENU_COMMANDS: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();
    static TRIGGER_DDC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    TRIGGER_DDC.store(false, std::sync::atomic::Ordering::Release);

    #[component]
    fn MidMenuRedrawFixture() -> impl IntoElement {
        let log = MID_MENU_COMMANDS.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "MacStudio".into(),
            os: "macos".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            local_displays: vec![DisplayInfo {
                probe: rikka_session::Probe {
                    mm: Some((702, 389)),
                    fingerprint: Some("84122b88".into()),
                    input: rikka_session::InputStatus::Source(16),
                    ..Default::default()
                },
                id: "mac-tcl".into(),
                name: "TCL R32U81".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 2.0,
                primary: true,
                hidden: false,
            }],
            devices: vec![Device {
                jitter_ms: 0,
                effective_hz: 0,
                rtt_ms: None,
                sharing: false,
                controlling: false,
                id: "peer-win".into(),
                name: "Tsuki".into(),
                os: "windows".into(),
                app_version: None,
                edge: Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![DisplayInfo {
                    probe: rikka_session::Probe {
                        mm: Some((698, 393)),
                        fingerprint: Some("84122b88".into()),
                        input: rikka_session::InputStatus::Source(15),
                        ..Default::default()
                    },
                    id: "win-tcl".into(),
                    name: "TCL R32U81".into(),
                    x: 0,
                    y: 0,
                    width: 3840,
                    height: 2160,
                    scale: 1.5,
                    primary: true,
                    hidden: false,
                }],
                trusted: true,
                state: State::Connected,
            }],
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(move |cmd| {
            if let Some(log) = MID_MENU_COMMANDS.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        spawn(async move {
            loop {
                next_frame().await;
                if TRIGGER_DDC.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    state.update(|s| {
                        s.local_displays[0].probe.input = rikka_session::InputStatus::Source(17);
                    });
                    break;
                }
            }
        });
        app_window().id("mid-menu").content(move || {
            view()
                .flex_1()
                .relative()
                .child(page(state, dispatch.clone(), || {}))
        })
    }

    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<MidMenuRedrawFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config
    })
    .unwrap();
    app.wait_for("去配置").unwrap();
    app.press("去配置").unwrap();
    app.wait_for("共享显示器设置").unwrap();
    app.press("对应的对端屏幕").unwrap();
    // Force workspace dynamic() to re-run from a background probe while the
    // native modal dialog and popup menu are still open.
    TRIGGER_DDC.store(true, std::sync::atomic::Ordering::Release);
    app.wait_for("共享显示器设置").unwrap();
    app.choose_menu_item("推荐匹配 · Tsuki · TCL R32U81 (3840×2160)")
        .unwrap();
    let commands = MID_MENU_COMMANDS.get().unwrap().lock().unwrap();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::ConfigurePanel {
            peer,
            screen,
            target: Some((remote, false)),
        } if peer == "peer-win" && screen == "mac-tcl" && remote == "win-tcl"
    )));
}

#[test]
fn multi_host_single_monitor_kvm_card_switches_target_and_toggles_auto_relay() {
    static KVM_COMMANDS: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn MultiHostKvmFixture() -> impl IntoElement {
        let log = KVM_COMMANDS.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let mut plan_win = rikka_session::PanelPlan::default();
        plan_win.links.push(rikka_session::PanelLink {
            local: "mac-4k".into(),
            remote: "win-4k".into(),
            on_peer: false,
            elsewhere: false,
            wiring: rikka_session::Wiring {
                here: Some(15),
                there: Some(17),
            },
            local_fingerprint: Some("fp-4k".into()),
            remote_fingerprint: Some("fp-4k".into()),
        });
        let mut panels = std::collections::BTreeMap::new();
        panels.insert("peer-win".into(), plan_win);
        let mut grants = std::collections::BTreeMap::new();
        grants.insert(("peer-win".into(), "mac-4k".into()), true);
        let mut diagnostics = std::collections::BTreeMap::new();
        diagnostics.insert(
            "peer-win".into(),
            rikka_session::Diagnostics {
                generation: 3,
                ..Default::default()
            },
        );
        let options = rikka_session::Options {
            kvm_shortcut: "ctrl+alt+shift+k".into(),
            ..Default::default()
        };
        let state = signal(Snapshot {
            name: "MacStudio".into(),
            os: "macos".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            options,
            local_displays: vec![DisplayInfo {
                id: "mac-4k".into(),
                name: "Dell U2723QE".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 2.0,
                primary: true,
                hidden: false,
                probe: Default::default(),
            }],
            devices: vec![Device {
                id: "peer-win".into(),
                name: "WorkPC".into(),
                os: "windows".into(),
                app_version: None,
                state: State::Connected,
                trusted: true,
                edge: Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![DisplayInfo {
                    id: "win-4k".into(),
                    name: "Dell U2723QE".into(),
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    scale: 2.0,
                    primary: true,
                    hidden: false,
                    probe: Default::default(),
                }],
                sharing: false,
                controlling: false,
                rtt_ms: None,
                jitter_ms: 0,
                effective_hz: 0,
            }],
            panels,
            grants,
            diagnostics,
            kvm: Some(rikka_session::KvmState {
                screen_id: "mac-4k".into(),
                screen_name: "Dell U2723QE".into(),
                single_display: true,
                owner: None,
                hosts: vec![
                    rikka_session::KvmHost {
                        id: "local-mac".into(),
                        name: "MacStudio".into(),
                        is_local: true,
                        active: true,
                        ready: true,
                        port: Some(15),
                    },
                    rikka_session::KvmHost {
                        id: "peer-win".into(),
                        name: "WorkPC".into(),
                        is_local: false,
                        active: false,
                        ready: true,
                        port: Some(17),
                    },
                    rikka_session::KvmHost {
                        id: "peer-laptop".into(),
                        name: "MacBook".into(),
                        is_local: false,
                        active: false,
                        ready: true,
                        port: Some(27),
                    },
                ],
                auto_relay: false,
                ready: true,
            }),
            ..Default::default()
        });
        let dispatch: Dispatcher = Arc::new(|cmd| {
            KVM_COMMANDS.get().unwrap().lock().unwrap().push(cmd);
        });
        page(state, dispatch, || {})
    }

    let mut app = Headless::start({
        let mut config = EngineConfig::new(windowed_root::<MultiHostKvmFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        config
    })
    .unwrap();
    app.wait_for("WorkPC · HDMI 1").unwrap();
    app.wait_for("MacBook · USB-C").unwrap();
    app.press("MacBook · USB-C").unwrap();
    app.press("切屏时自动跟随键鼠").unwrap();

    let commands = KVM_COMMANDS.get().unwrap().lock().unwrap();
    assert!(matches!(
        commands.as_slice(),
        [
            Command::CycleKvm(Some(target)),
            Command::SetKvmAutoRelay(true),
        ] if target == "peer-laptop"
    ));
}
