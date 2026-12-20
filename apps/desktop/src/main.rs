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
    env_logger::init();
    nsh_app_orvyn::start_network();
    let result = platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<nsh_app_orvyn::App>()),
        platform::AppOptions {
            title: "Orvyn".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "dev.orvyn.desktop".to_owned(),
            #[cfg(feature = "release-updates")]
            asset_base: nsh_app_orvyn::updates::assets().map(platform::AssetBase::Directory),
            size: (820, 580),
            ..Default::default()
        },
    );
    nsh_app_orvyn::stop_network();
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run this binary on macOS, Windows or Linux.");
