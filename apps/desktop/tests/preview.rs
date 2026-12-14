use nsh_app_orvyn::App;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn empty_workspace_shows_local_only_and_navigates_tabs() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    // Headless locale defaults to en-US, so verify English adaptive localization.
    app.wait_for("No Paired Devices Yet").unwrap();
    let texts = app.screen().texts();
    assert!(texts.contains(&"2D Display Topology"));
    assert!(texts.contains(&"Hide Offline"));
    assert!(texts.contains(&"Reset Layout"));
    #[cfg(target_os = "macos")]
    assert!(!texts.contains(&"Windows"));

    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();

    app.press("Sharing").unwrap();
    app.wait_for("Mouse & Input").unwrap();
    assert!(app.screen().texts().contains(&"Top"));
    assert!(app.screen().texts().contains(&"Bottom"));

    app.press("General").unwrap();
    app.wait_for("Appearance").unwrap();
    assert!(app.screen().texts().contains(&"日本語"));
    assert!(app.screen().texts().contains(&"한국어"));
}
