use nsh_app_orvyn::App;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn empty_workspace_shows_local_only_and_navigates_tabs() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    app.wait_for("尚未配对其他设备").unwrap();
    let texts = app.screen().texts();
    assert!(texts.contains(&"本机"));
    assert!(texts.contains(&"+ 上方"));
    assert!(texts.contains(&"+ 下方"));
    assert!(texts.contains(&"+ 左侧"));
    assert!(texts.contains(&"+ 右侧"));
    // Never fabricate an unpaired Windows device on a macOS host.
    #[cfg(target_os = "macos")]
    assert!(!texts.contains(&"Windows"));

    app.press("前往配对设备").unwrap();
    app.wait_for("正在准备本机身份与局域网发现…").unwrap();

    app.press("协同").unwrap();
    app.wait_for("鼠标与输入").unwrap();
    assert!(app.screen().texts().contains(&"上方"));
    assert!(app.screen().texts().contains(&"下方"));

    app.press("通用与诊断").unwrap();
    app.wait_for("登录时自动启动").unwrap();
}
