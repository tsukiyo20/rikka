use nsh_app_rikka::App;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[test]
fn empty_workspace_shows_local_only_and_navigates_tabs() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    use nsh_core::prelude::{px, size};
    app.set_viewport(size(px(740.), px(520.))).unwrap();
    // Headless locale defaults to en-US, so verify English adaptive localization.
    app.wait_for("Pair Devices").unwrap();
    let texts = app.screen().texts();
    assert!(!texts.contains(&"Workspace name"));
    assert!(!texts.contains(&"Reset Layout"));
    app.wait_for("Settings").unwrap();
    app.press("Display settings").unwrap();
    app.wait_for("Reset Layout").unwrap();
    app.press("Done").unwrap();
    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();

    app.press("Done").unwrap();
    app.press("Settings").unwrap();
    app.wait_for("About rikka").unwrap();
    app.type_text("text:Search settings", "cli").unwrap();
    app.press("Command Line & Automation >> nth=0").unwrap();
    app.wait_for("Edge crossing").unwrap();
    app.press("Keyboard & Mouse").unwrap();
    app.wait_for("Top").unwrap();
    assert!(app.screen().texts().contains(&"Bottom"));
    app.press("Files & Island").unwrap();
    app.wait_for("Enable rikka Island").unwrap();
    app.type_text("text:Search settings", "monitor").unwrap();
    app.press("Display settings").unwrap();
    app.wait_for("Reset Layout").unwrap();
    app.press("Done").unwrap();
    app.press("Settings").unwrap();
    app.wait_for("Appearance").unwrap();
    app.press("Light").unwrap();
    app.press("Dark").unwrap();
    app.press("Advanced").unwrap();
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
    app.wait_for("Connect a paired device running a compatible version of rikka.")
        .unwrap();
    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();
}

#[test]
fn file_preferences_return_to_transfers_and_device_sheet_preserves_origin() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    app.wait_for("File transfer").unwrap();
    app.press("File transfer").unwrap();
    app.press("Files & Island").unwrap();
    app.wait_for("Cross-screen file drag & drop").unwrap();
    assert!(!app.screen().texts().contains(&"Per device"));
    app.press("Back").unwrap();
    app.press("Pair Devices").unwrap();
    app.wait_for("Preparing local identity and LAN discovery…")
        .unwrap();
    app.press("Done").unwrap();
    app.wait_for("Connect a paired device running a compatible version of rikka.")
        .unwrap();
}

#[test]
fn search_reopens_collapsed_diagnostics_without_toggling_a_setting() {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<App>())).unwrap();
    app.wait_for("Settings").unwrap();
    app.press("Settings").unwrap();
    app.wait_for("Advanced & Diagnostics").unwrap();
    app.press("Advanced & Diagnostics").unwrap();
    app.type_text("text:Search settings", "verbose").unwrap();
    app.press("Verbose debug logs >> nth=0").unwrap();
    app.wait_for("Local network discovery").unwrap();
    app.wait_for("Verbose debug logs").unwrap();
}
