#[cfg(all(feature = "release-updates", any(windows, test)))]
mod installer;
#[cfg(all(windows, feature = "release-updates"))]
mod msi;
#[cfg(feature = "release-updates")]
pub(crate) mod progress;
#[cfg(feature = "release-updates")]
pub(crate) mod recovery;
// Keep the update origin and signing key pinned in the executable.
#[cfg(feature = "release-updates")]
fn build_expected(
    key: Option<&str>,
    repo: Option<&str>,
    mirror: Option<&str>,
    url: Option<&str>,
) -> Option<serde_json::Value> {
    let key = key.filter(|k| !k.is_empty())?;
    let mut config = serde_json::json!({"id":"com.rikka.app","name":"Rikka",
        "version":env!("CARGO_PKG_VERSION"),"publicKey":key});
    if let Some(repo) = repo.filter(|s| !s.is_empty()) {
        let base = match mirror
            .map(|u| u.trim_end_matches('/'))
            .filter(|u| u.starts_with("https://"))
        {
            Some(m) => m.to_owned(),
            None => format!("https://raw.githubusercontent.com/{repo}/rikka-updates"),
        };
        config["url"] = format!("{base}/stable/latest.json").into();
        config["channels"] = serde_json::json!({"beta":format!("{base}/beta/latest.json")});
    } else {
        config["url"] = url.filter(|u| u.starts_with("https://"))?.into();
    }
    Some(config)
}

#[cfg(feature = "release-updates")]
fn expected() -> Option<serde_json::Value> {
    build_expected(
        option_env!("RIKKA_UPDATE_PUBLIC_KEY"),
        option_env!("RIKKA_UPDATE_REPO"),
        option_env!("RIKKA_MIRROR_URL"),
        option_env!("RIKKA_UPDATE_URL"),
    )
}

#[cfg(feature = "release-updates")]
pub fn assets() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    if msi::installed() {
        return None;
    }
    #[cfg(target_os = "macos")]
    if rikka_session::application_id() != "com.rikka.app" {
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
pub(crate) fn check(quiet: bool, beta: bool, t: &'static crate::i18n::Strings) {
    if available() && !(quiet && recovery::interrupted()) {
        progress::check(quiet, beta && channels(), t);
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

// Display only. Feed comparison and LAN discovery use the unmodified SemVer.
fn version_label(version: &str) -> String {
    format!("{version} (Build {})", env!("RIKKA_BUILD_NUMBER"))
}

fn version_setting(
    version: &str,
    control: impl nsh_core::prelude::IntoElement,
) -> nsh_core::prelude::View {
    crate::ui::setting_row("Rikka", version_label(version), control)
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
        let version = if let Some(phase) = progress::busy() {
            version_setting(env!("CARGO_PKG_VERSION"), pill(phase))
        } else {
            version_setting(
                env!("CARGO_PKG_VERSION"),
                action(t.updates, Kind::Quiet, move || check(false, beta, t)),
            )
        };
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
    version_setting(env!("CARGO_PKG_VERSION"), pill(std::env::consts::ARCH))
}

#[cfg(all(test, feature = "release-updates"))]
mod tests {
    use super::build_expected;

    #[test]
    fn expected_config_honors_mirror_url_and_falls_back_to_github_raw() {
        let mirrored = build_expected(
            Some("test-key"),
            Some("tsukiyolab/rikka"),
            Some("https://dl-rikka.tsukiyooo.com/"),
            None,
        )
        .unwrap();
        assert_eq!(
            mirrored["url"],
            "https://dl-rikka.tsukiyooo.com/stable/latest.json"
        );
        assert_eq!(
            mirrored["channels"]["beta"],
            "https://dl-rikka.tsukiyooo.com/beta/latest.json"
        );

        let fallback =
            build_expected(Some("test-key"), Some("tsukiyolab/rikka"), None, None).unwrap();
        assert_eq!(
            fallback["url"],
            "https://raw.githubusercontent.com/tsukiyolab/rikka/rikka-updates/stable/latest.json"
        );
    }
}

#[cfg(all(test, feature = "release-updates"))]
#[test]
fn build_is_visible_but_not_part_of_the_update_version() {
    let info: serde_json::Value = serde_json::from_str(include_str!("../nsh.json")).unwrap();
    let version = info["version"].as_str().unwrap();
    assert_eq!(
        version_label(env!("CARGO_PKG_VERSION")),
        format!("{version} (Build {})", info["build"])
    );
    let config = build_expected(Some("key"), Some("org/repo"), None, None).unwrap();
    assert_eq!(config["version"], version);
}
