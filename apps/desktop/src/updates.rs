//! Only release builds with a pinned signed feed may contact the updater.
#[cfg(feature = "release-updates")]
pub fn assets() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?;
    #[cfg(target_os = "macos")]
    let root = root.parent()?.join("Resources");
    let dir = root.join("nsh/assets");
    let url = option_env!("ORVYN_UPDATE_URL")?;
    let key = option_env!("ORVYN_UPDATE_PUBLIC_KEY")?;
    if !url.starts_with("https://") || key.is_empty() {
        return None;
    }
    let expected = serde_json::json!({"id":"dev.orvyn.desktop","name":"Orvyn","version":env!("CARGO_PKG_VERSION"),"url":url,"publicKey":key});
    let actual: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("nsh-updater.json")).ok()?).ok()?;
    (actual == expected).then_some(dir)
}

#[cfg(feature = "release-updates")]
pub fn check(quiet: bool) {
    use nsh_core::runtime::{UpdatePromptOptions, prompt_for_update};
    if assets().is_some() {
        nsh_core::prelude::spawn(prompt_for_update(
            UpdatePromptOptions::default().quiet(quiet),
        ));
    }
}

pub fn version_row(t: &'static crate::i18n::Strings) -> nsh_core::prelude::View {
    use crate::ui::*;
    #[cfg(feature = "release-updates")]
    if assets().is_some() {
        return setting_row(
            "Orvyn",
            env!("CARGO_PKG_VERSION"),
            action(t.updates, Kind::Quiet, || check(false)),
        );
    }
    let _ = t.updates;
    setting_row(
        "Orvyn",
        env!("CARGO_PKG_VERSION"),
        pill(std::env::consts::ARCH),
    )
}
