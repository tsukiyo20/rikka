//! Runs the Rust application directly on the machine's native backend.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    if let Some(code) = nsh_app_rikka::service::handle_cli_args() {
        std::process::exit(code);
    }
    if let Some(code) = nsh_app_rikka::paste_menu::handle_cli_args() {
        std::process::exit(code);
    }
    if nsh_app_rikka::elevated::deelevate_if_needed() {
        std::process::exit(0);
    }
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    nsh_app_rikka::split::enter();
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    nsh_app_rikka::logging::init();
    nsh_app_rikka::service::ensure_running_if_installed();
    // Clean up any legacy Explorer "Paste as File" registry entry left by earlier versions.
    if nsh_app_rikka::paste_menu::is_installed() {
        let _ = nsh_app_rikka::paste_menu::set_enabled(false, "");
    }
    #[cfg(windows)]
    let _ = rikka_session::input_access();
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    nsh_app_rikka::start_network();
    #[cfg(target_os = "macos")]
    #[cfg(not(feature = "mac-split"))]
    if option_env!("RIKKA_P0").is_some() {
        nsh_app_rikka::probe_idle();
        if std::env::var("P0_MODE").as_deref() == Ok("core") {
            objc2_foundation::NSRunLoop::mainRunLoop().run();
            panic!("main run loop stopped");
        }
    }
    let result = platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<nsh_app_rikka::App>()),
        platform::AppOptions {
            title: "Rikka".to_owned(),
            #[cfg(any(target_os = "macos", windows))]
            login_item: true,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.rikka.app".to_owned(),
            #[cfg(feature = "release-updates")]
            asset_base: nsh_app_rikka::updates::assets().map(platform::AssetBase::Directory),
            size: (820, 580),
            ..Default::default()
        },
    );
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    nsh_app_rikka::stop_network();
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run this binary on macOS, Windows or Linux.");
