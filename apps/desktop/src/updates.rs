#[cfg(all(feature = "release-updates", any(windows, test)))]
mod installer;
#[cfg(all(windows, feature = "release-updates"))]
mod msi;
// Keep the update origin and signing key pinned in the executable.
#[cfg(feature = "release-updates")]
fn expected() -> Option<serde_json::Value> {
    let key = option_env!("RIKKA_UPDATE_PUBLIC_KEY").filter(|k| !k.is_empty())?;
    let mut config = serde_json::json!({"id":"dev.rikka.desktop","name":"Rikka",
        "version":env!("CARGO_PKG_VERSION"),"publicKey":key});
    if let Some(repo) = option_env!("RIKKA_UPDATE_REPO").filter(|s| !s.is_empty()) {
        let base = format!("https://raw.githubusercontent.com/{repo}/rikka-updates");
        config["url"] = format!("{base}/stable/latest.json").into();
        config["channels"] = serde_json::json!({"beta":format!("{base}/beta/latest.json")});
    } else {
        config["url"] = option_env!("RIKKA_UPDATE_URL")
            .filter(|u| u.starts_with("https://"))?
            .into();
    }
    Some(config)
}

#[cfg(feature = "release-updates")]
pub fn assets() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    if msi::installed() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?;
    #[cfg(target_os = "macos")]
    let root = root.parent()?.join("Resources");
    let dir = root.join("nsh/assets");
    let actual: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("nsh-updater.json")).ok()?).ok()?;
    (actual == expected()?).then_some(dir)
}

#[cfg(feature = "release-updates")]
fn channels() -> bool {
    option_env!("RIKKA_UPDATE_REPO").is_some_and(|s| !s.is_empty())
}

#[cfg(feature = "release-updates")]
pub(crate) fn check(quiet: bool, beta: bool, _t: &'static crate::i18n::Strings) {
    #[cfg(windows)]
    if msi::installed() {
        msi::check(quiet, beta && channels(), _t);
        return;
    }
    use nsh_core::runtime::{UpdatePromptOptions, prompt_for_update};
    if assets().is_some() {
        let mut options = UpdatePromptOptions::default().quiet(quiet);
        if beta && channels() {
            options = options.channel("beta");
        }
        nsh_core::prelude::spawn(prompt_for_update(options));
    }
}

#[cfg(feature = "release-updates")]
fn available() -> bool {
    #[cfg(windows)]
    if msi::installed() {
        return true;
    }
    assets().is_some()
}

pub(crate) fn version_row(
    t: &'static crate::i18n::Strings,
    beta: bool,
    dispatch: crate::pages::devices::Dispatcher,
) -> nsh_core::prelude::View {
    use crate::ui::*;
    #[cfg(feature = "release-updates")]
    if available() {
        use nsh_core::prelude::*;
        #[cfg(windows)]
        if msi::installed()
            && let Some(label) = msi::status()
        {
            return setting_row("Rikka", env!("CARGO_PKG_VERSION"), pill(label));
        }
        let version = setting_row(
            "Rikka",
            env!("CARGO_PKG_VERSION"),
            action(t.updates, Kind::Quiet, move || check(false, beta, t)),
        );
        if channels() {
            let (title, stable, hint) = t.update_channel;
            return view()
                .flex_col()
                .child(setting_row(
                    title,
                    hint,
                    segmented(&[(stable, false), ("Beta", true)], beta, move |enabled| {
                        dispatch(rikka_session::Command::SetBetaUpdates(enabled))
                    }),
                ))
                .child(line())
                .child(version);
        }
        return version;
    }
    let _ = (t.updates, beta, dispatch);
    setting_row(
        "Rikka",
        env!("CARGO_PKG_VERSION"),
        pill(std::env::consts::ARCH),
    )
}
