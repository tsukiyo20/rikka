use super::*;
use nsh_core::element::desktop::window as app_window;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use rikka_session::{Edge, LanguagePref, State};
use rikka_session::{FileAction, FilePhase, Transfer};
use std::sync::{Arc, Mutex};
static LOG: Mutex<Vec<Command>> = Mutex::new(Vec::new());

fn connected() -> Snapshot {
    let mut s = Snapshot {
        ready: true,
        share_enabled: true,
        language: LanguagePref::ZhHans,
        local_id: "mac".into(),
        ..Default::default()
    };
    s.devices.push(Device {
        id: "win".into(),
        name: "Tsuki".into(),
        os: "windows".into(),
        app_version: Some("1.5".into()),
        edge: Edge::Right,
        pos: None,
        hidden: false,
        displays: vec![],
        trusted: true,
        state: State::Connected,
        jitter_ms: 0,
        effective_hz: 500,
        rtt_ms: Some(2),
        sharing: true,
        controlling: false,
    });
    s.diagnostics.insert(
        "win".into(),
        rikka_session::Diagnostics {
            peer_willing: true,
            files: true,
            peer_audio_supported: true,
            peer_audio_allow: true,
            ..Default::default()
        },
    );
    s
}
#[component]
fn Controls() -> impl IntoElement {
    let state = signal(connected());
    app_window()
        .id("controls")
        .content(move || page(state, Arc::new(|c| LOG.lock().unwrap().push(c)), || {}))
}
#[test]
fn open_peer_drop_and_control_are_bound_to_the_target() {
    LOG.lock().unwrap().clear();
    let mut config = EngineConfig::new(windowed_root::<Controls>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    let tile = "id:screen-win-primary";
    a.wait_for(tile).unwrap();
    a.drag(tile, point(px(-45.), px(20.)), Default::default())
        .unwrap();
    assert!(!a.screen().texts().contains(&"发送文件"));
    assert!(matches!(LOG.lock().unwrap().pop(),Some(Command::SetPeerPosition(id,..)) if id=="win"));
    a.drop_files(tile, vec!["file:///tmp/test.txt".into()])
        .unwrap();
    a.press(tile).unwrap();
    a.wait_for("发送文件").unwrap();
    a.press("切换控制到这台电脑").unwrap();
    a.press("设备偏好").unwrap();
    a.wait_for("反转垂直滚轮方向").unwrap();
    a.press_key("escape").unwrap();
    let cmds = LOG.lock().unwrap();
    assert!(
        matches!(&cmds[..],[Command::File(id,FileAction::WorkspaceDrop(paths)),Command::SwitchToPeer(target)] if id=="win"&&target=="win"&&paths==&["file:///tmp/test.txt"])
    );
}
#[test]
fn all_languages_name_the_new_actions_and_distinguish_versions() {
    for language in [
        i18n::Lang::En,
        i18n::Lang::ZhHans,
        i18n::Lang::ZhHant,
        i18n::Lang::Ja,
        i18n::Lang::Ko,
    ] {
        let t = i18n::strings(language);
        for label in [
            t.ws_add,
            t.ws_focus,
            t.ws_return,
            t.ws_waking,
            t.ws_source_note,
            t.ws_connection,
            t.ws_preferences,
            t.ws_undo,
            t.ws_send,
            t.ws_block,
            t.ws_lock_scope,
            t.ws_listen,
            t.ws_subtitle,
        ] {
            assert!(!label.trim().is_empty());
        }
        let mut d = connected().devices.remove(0);
        d.state = State::IncompatibleProtocol { local: 1, peer: 2 };
        assert_eq!(quick::status(&d, t), t.dev_status_update_local);
        d.state = State::IncompatibleProtocol { local: 2, peer: 1 };
        assert_eq!(quick::status(&d, t), t.dev_status_update_peer);
    }
}

#[component]
fn Offline() -> impl IntoElement {
    let mut s = connected();
    s.devices[0].state = State::Offline;
    s.options
        .wake_macs
        .insert("win".into(), "12:34:56:78:90:ab".into());
    let state = signal(s);
    app_window().id("offline").content(move || {
        view()
            .flex_1()
            .child(page(
                state,
                Arc::new(move |c| match c {
                    Command::WakePeer(id) if id == "win" => {
                        state.update(|s| s.devices[0].state = State::Connecting)
                    }
                    Command::SetAllPaused(v) => state.update(|s| s.options.all_paused = v),
                    _ => panic!("unexpected command {c:?}"),
                }),
                || {},
            ))
            .child(crate::ui::modal_host())
    })
}
#[test]
fn wake_and_pause_require_explicit_actions() {
    let mut config = EngineConfig::new(windowed_root::<Offline>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    a.wait_for("唤醒").unwrap();
    a.press("唤醒").unwrap();
    a.wait_for("Tsuki · 正在连接…").unwrap();
    a.press("快捷控制").unwrap();
    a.choose_menu_item("暂停全部共享").unwrap();
    a.wait_for("取消").unwrap();
    a.press("取消").unwrap();
    assert!(!a.screen().texts().contains(&"全部共享已暂停"));
}
#[test]
fn transfer_progress_does_not_change_the_topology() {
    let mut s = connected();
    let expected = crate::pages::selectors::workspace(&s);
    for done in 0..=100 {
        s.transfers.insert(
            "win".into(),
            Transfer {
                phase: FilePhase::Sending,
                total: 100,
                done,
                ..Default::default()
            },
        );
        s.devices[0].rtt_ms = Some(done as u32);
        assert!(crate::pages::selectors::workspace(&s) == expected);
    }
}
#[test]
fn never_offer_drop_to_stale_or_busy_targets() {
    let mut s = connected();
    assert!(transfers::available(&s, "win"));
    assert!(!transfers::available(&s, "other"));
    s.options.all_paused = true;
    assert!(!transfers::available(&s, "win"));
    s.options.all_paused = false;
    s.devices[0].trusted = false;
    assert!(!transfers::available(&s, "win"));
    s.devices[0].trusted = true;
    s.devices[0].state = State::Offline;
    assert!(!transfers::available(&s, "win"));
    s.devices[0].state = State::Connected;
    for phase in [
        FilePhase::Waiting,
        FilePhase::Sending,
        FilePhase::Incoming,
        FilePhase::Failed,
        FilePhase::Done,
    ] {
        s.transfers.insert(
            "win".into(),
            Transfer {
                phase,
                ..Default::default()
            },
        );
        assert_eq!(
            transfers::available(&s, "win"),
            matches!(phase, FilePhase::Failed | FilePhase::Done)
        );
    }
    s.diagnostics.clear();
    assert!(!transfers::available(&s, "win"));
}
#[test]
fn control_and_transfer_permissions_are_independent() {
    let mut s = connected();
    let control = |s: &Snapshot| quick::can_control(s, &s.devices[0]);
    assert!(control(&s));
    s.options.cursor_locked = true;
    assert!(!control(&s));
    s.options.cursor_locked = false;
    s.share_enabled = false;
    assert!(!control(&s));
    assert!(transfers::available(&s, "win"));
    s.share_enabled = true;
    s.options.block_send.insert("win".into());
    assert!(!control(&s));
    s.options.block_send.clear();
    s.diagnostics.get_mut("win").unwrap().peer_willing = false;
    assert!(!control(&s));
    assert!(transfers::available(&s, "win"));
}

#[component]
fn Receiving() -> impl IntoElement {
    let mut s = connected();
    s.transfers.insert(
        "win".into(),
        Transfer {
            number: 42,
            phase: FilePhase::Incoming,
            name: "Design.zip".into(),
            total: 100,
            count: 1,
            ..Default::default()
        },
    );
    let state = signal(s);
    app_window().id("incoming").content(move || {
        page(
            state,
            Arc::new(move |cmd| {
                assert!(matches!(cmd,Command::File(ref id,FileAction::Accept(42)) if id=="win"));
                state.update(|s| {
                    let f = s.transfers.get_mut("win").unwrap();
                    f.phase = FilePhase::Receiving;
                    f.done = 72;
                })
            }),
            || {},
        )
    })
}
#[test]
fn incoming_offer_displays_identity_and_tracks_the_same_transfer() {
    let mut config = EngineConfig::new(windowed_root::<Receiving>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    let t = i18n::strings(i18n::Lang::ZhHans);
    a.wait_for("Design.zip").unwrap();
    a.press(t.file_accept).unwrap();

    a.wait_for(
        format!(
            "Tsuki · {} · 1 {} · 100 B · 72%",
            t.file_receiving, t.file_items
        )
        .as_str(),
    )
    .unwrap();
}

#[component]
fn KeyboardPeer() -> impl IntoElement {
    use nsh_core::element::Accessible;
    app_window().id("keyboard").content(|| {
        crate::ui::peer_popover(
            view()
                .w(px(200.))
                .h(px(100.))
                .focusable(true)
                .role(nsh_core::AccessibilityRole::Button)
                .label("Tsuki")
                .child(text("Tsuki")),
            || view().child(text("Peer actions")),
        )
    })
}

#[test]
fn keyboard_opens_and_dismisses_peer_actions() {
    let mut config = EngineConfig::new(windowed_root::<KeyboardPeer>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    a.wait_for("Tsuki").unwrap();
    a.press_keys(&["tab", "enter"]).unwrap();
    a.wait_for("Peer actions").unwrap();
    a.press_key("escape").unwrap();
    a.wait_for_gone("Peer actions", std::time::Duration::from_secs(1))
        .unwrap();
}

#[component]
fn FailedOffer() -> impl IntoElement {
    let mut s = connected();
    s.transfers.insert(
        "win".into(),
        Transfer {
            number: 73,
            phase: FilePhase::Failed,
            retryable: true,
            ..Default::default()
        },
    );
    let state = signal(s);
    app_window().id("failed").content(move || {
        page(
            state,
            Arc::new(move |cmd| {
                assert!(matches!(cmd,Command::File(ref id,FileAction::Retry(73)) if id=="win"));
                state.update(|s| s.transfers.get_mut("win").unwrap().phase = FilePhase::Preparing);
            }),
            || {},
        )
    })
}

#[test]
fn resend_is_bound_to_the_failed_offer_and_disappears_when_busy() {
    let mut config = EngineConfig::new(windowed_root::<FailedOffer>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    a.wait_for("重新发送").unwrap();
    a.press("重新发送").unwrap();
    assert!(!a.screen().texts().contains(&"重新发送"));
}

#[component]
fn Progress() -> impl IntoElement {
    let mut s = connected();
    s.transfers.insert(
        "win".into(),
        Transfer {
            phase: FilePhase::Sending,
            total: 100,
            done: 72,
            ..Default::default()
        },
    );
    let state = signal(s);
    app_window().id("progress").content(move || {
        view()
            .w(px(300.))
            .h(px(200.))
            .child(transfers::indicator(state, "win".into(), 300., 120.))
    })
}
#[test]
fn transfer_indicator_tracks_its_own_device() {
    let config = EngineConfig::new(windowed_root::<Progress>());
    let mut a = Headless::start(config).unwrap();
    a.wait_for("id:device-progress").unwrap();
}

#[component]
fn SingleRoute() -> impl IntoElement {
    let mut s = connected();
    s.name = "Mac".into();
    s.options.audio_routes.insert("win".into(), "mac".into());
    s.options.audio_volume.insert("win".into(), 72);
    s.diagnostics.get_mut("win").unwrap().audio_receiving = true;
    let state = signal(s);
    app_window().id("audio").content(move || {
        page(
            state,
            Arc::new(move |cmd| {
                let Command::SetAudioMuted(peer, muted) = cmd else {
                    panic!("unexpected audio command")
                };
                assert_eq!(peer, "win");
                state.update(|s| {
                    if muted {
                        s.options.audio_muted.insert(peer);
                    } else {
                        s.options.audio_muted.remove(&peer);
                        s.diagnostics.get_mut(&peer).unwrap().audio_receiving = false;
                    }
                });
            }),
            || {},
        )
    })
}

#[test]
fn compact_audio_keeps_route_and_volume_when_muted_and_expands_on_demand() {
    let mut config = EngineConfig::new(windowed_root::<SingleRoute>());
    config.environment.os = nsh_core::platform::Os::MacOs;
    let mut a = Headless::start(config).unwrap();
    a.wait_for("音频").unwrap();
    assert!(!a.screen().texts().contains(&"共享显示器"));
    a.wait_for("Tsuki → Mac").unwrap();
    a.wait_for("正在本机播放").unwrap();
    a.press("静音").unwrap();
    a.wait_for("已静音").unwrap();
    a.wait_for("72%").unwrap();
    a.press("取消静音").unwrap();
    a.wait_for("等待音频").unwrap();
    a.press("按设备设置").unwrap();
    a.wait_for("全部恢复本机").unwrap();
    a.press("完成").unwrap();
    a.wait_for("Tsuki → Mac").unwrap();
}
