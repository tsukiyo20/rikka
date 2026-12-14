use nsh_app_orvyn::App;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn switch_both_displays_then_split_and_navigate_tabs() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    app.wait_for("各用一屏").unwrap();
    for (button, expected) in [
        ("Mac 双屏", ["Mac", "Mac"]),
        ("Windows 双屏", ["Windows", "Windows"]),
        ("各用一屏", ["Mac", "Windows"]),
    ] {
        app.press(button).unwrap();
        let hosts: Vec<_> = app
            .screen()
            .texts()
            .into_iter()
            .filter(|t| matches!(*t, "Mac" | "Windows"))
            .collect();
        assert_eq!(hosts, expected);
    }

    app.press("设备").unwrap();
    app.wait_for("正在准备本机身份与局域网发现…").unwrap();

    app.press("协同").unwrap();
    app.wait_for("鼠标与输入").unwrap();

    app.press("通用与诊断").unwrap();
    app.wait_for("登录时自动启动").unwrap();
}
