use nsh_app_rikka::App;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn empty_workspace_shows_local_only_and_navigates_tabs() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    // Headless locale defaults to en-US, so verify English adaptive localization.
    app.wait_for("Pair Devices").unwrap();
    let texts = app.screen().texts();
    assert!(!texts.contains(&"Workspace name"));
    assert!(!texts.contains(&"Reset Layout"));
    app.wait_for("General").unwrap();
    app.press("Display settings").unwrap();
    app.wait_for("Reset Layout").unwrap();
    app.press("Done").unwrap();
    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();

    app.press("Sharing").unwrap();
    app.wait_for("Mouse & Input").unwrap();
    assert!(!app.screen().texts().contains(&"Top"));
    app.press("Advanced input").unwrap();
    app.wait_for("Top").unwrap();
    assert!(app.screen().texts().contains(&"Bottom"));

    app.press("General").unwrap();
    app.wait_for("Appearance").unwrap();
    app.press("Light").unwrap();
    app.press("Dark").unwrap();
    app.press("Advanced & Diagnostics").unwrap();
    app.wait_for("Command Line & Automation").unwrap();
    app.press("Command Line & Automation").unwrap();
    app.press("Command Line & Automation").unwrap();
    app.wait_for("Auto").unwrap();
}

#[test]
fn empty_transfers_links_to_pairing() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    app.wait_for("File transfer").unwrap();
    app.press("File transfer").unwrap();
    app.wait_for("Connect a paired device running a compatible version of Rikka.")
        .unwrap();
    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();
}
