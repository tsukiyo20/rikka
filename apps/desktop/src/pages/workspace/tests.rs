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
    assert!(texts.iter().any(|s| s.starts_with("31.6″")), "{texts:?}");
    assert!(texts.iter().any(|s| s.starts_with("14.9″")), "{texts:?}");
    app.press("当前布局").unwrap();
    app.choose_menu_item("Work").unwrap();
    app.press("屏幕设置").unwrap();
    app.wait_for("Studio Display").unwrap();
    let texts = app.screen().texts();
    assert!(texts.contains(&"系统连接 2 · 参与本机布局 2"));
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
    app.choose_menu_item("另存为新工作空间…").unwrap();
    app.type_text("text:工作空间名称", "桌面").unwrap();
    app.press("保存工作空间").unwrap();
    app.press("当前布局").unwrap();
    app.choose_menu_item("Work").unwrap();
    app.press("当前布局").unwrap();
    app.choose_menu_item(&format!("切源快捷键 > Work > {}", key_label(3)))
        .unwrap();
    app.press("当前布局").unwrap();
    app.choose_menu_item("本机窗口位置 > Work > 记住当前窗口并随布局恢复")
        .unwrap();
    app.press("屏幕设置").unwrap();
    app.press("添加规则").unwrap();
    app.choose_menu_item("Work > 设备连接 > MacBook").unwrap();
    app.press("添加规则").unwrap();
    app.choose_menu_item("Work > 回到当前屏幕排列").unwrap();
    app.press("本机无屏幕时自动切到").unwrap();
    app.choose_menu_item("MacBook").unwrap();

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
