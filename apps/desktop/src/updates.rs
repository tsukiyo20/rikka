#[cfg(feature = "release-updates")]
mod feed;
#[cfg(feature = "release-updates")]
pub(crate) mod schedule;
#[cfg(feature = "release-updates")]
pub(crate) use schedule::notice;
#[cfg(not(feature = "release-updates"))]
pub(crate) fn notice() -> Option<String> {
    None
}

#[cfg(feature = "release-updates")]
mod installer;
#[cfg(all(windows, feature = "release-updates"))]
mod msi;
#[cfg(feature = "release-updates")]
mod notes;
#[cfg(feature = "release-updates")]
mod package;
#[cfg(feature = "release-updates")]
pub(crate) mod progress;
#[cfg(feature = "release-updates")]
pub(crate) mod recovery;
#[cfg(feature = "release-updates")]
mod rollback;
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
pub(crate) fn check(quiet: bool, beta: bool, lang: crate::i18n::Lang) {
    if available() && !(quiet && recovery::interrupted()) {
        progress::check(quiet, beta && channels(), lang);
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

#[cfg(feature = "release-updates")]
fn feedback_labels(
    result: Option<progress::Outcome>,
    label: &'static str,
    t: &'static crate::i18n::Strings,
) -> (Option<&'static str>, &'static str) {
    match result {
        Some(progress::Outcome::Current) => (Some(t.update_current), label),
        Some(progress::Outcome::Failed) => (Some(t.update_check_failed), t.update_retry),
        None => (None, label),
    }
}

#[cfg(feature = "release-updates")]
fn manual_row(
    feedback: Option<progress::Outcome>,
    label: &'static str,
    t: &'static crate::i18n::Strings,
    check: impl Fn() + 'static,
) -> nsh_core::prelude::View {
    use crate::ui::{Kind, action, setting_row};
    let (hint, label) = feedback_labels(feedback, label, t);
    let version = version_label(env!("CARGO_PKG_VERSION"));
    let subtitle = match (feedback, hint) {
        (Some(progress::Outcome::Current), Some(message)) => format!("{version} · ✓ {message}"),
        (_, Some(message)) => format!("{version} · {message}"),
        _ => version,
    };
    setting_row("Rikka", subtitle, action(label, Kind::Quiet, check))
}

pub(crate) fn version_row(
    lang: crate::i18n::Lang,
    beta: bool,
    dispatch: crate::pages::devices::Dispatcher,
) -> nsh_core::prelude::View {
    use crate::ui::*;
    let t = crate::i18n::strings(lang);
    #[cfg(feature = "release-updates")]
    if available() {
        use nsh_core::prelude::*;
        let (auto, failed, offer) = schedule::preferences();
        let version = if let Some(phase) = progress::busy() {
            version_setting(env!("CARGO_PKG_VERSION"), pill(phase))
        } else {
            let label = if channels() && rollback::eligible(false, beta, env!("CARGO_PKG_VERSION"))
            {
                t.return_stable.0
            } else {
                t.updates
            };
            manual_row(
                progress::feedback(beta && channels()),
                label,
                t,
                move || check(false, beta, lang),
            )
        };
        let version = if let Some(v) = offer {
            view()
                .flex_col()
                .child(version)
                .child(pill(format!("{} · {v}", t.new_release)))
        } else {
            version
        };
        let version = view()
            .flex_col()
            .child(setting_row(
                t.auto_updates,
                if failed {
                    t.auto_save_error
                } else {
                    t.auto_update_hint
                },
                toggle_switch(t.auto_updates, auto, schedule::toggle),
            ))
            .child(line())
            .child(version);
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
    fn manual_feedback_and_retry_follow_the_live_app_language() {
        use super::{feedback_labels, progress::Outcome};
        use crate::i18n::{Lang, strings};
        for (lang, current, failed, retry) in [
            (
                Lang::En,
                "Up to date",
                "Couldn’t check for updates",
                "Check Again",
            ),
            (Lang::ZhHans, "已是最新版本", "检查更新失败", "重新检查"),
            (Lang::ZhHant, "已是最新版本", "檢查更新失敗", "重新檢查"),
            (
                Lang::Ja,
                "最新バージョンです",
                "更新を確認できませんでした",
                "再確認",
            ),
            (
                Lang::Ko,
                "최신 버전입니다",
                "업데이트를 확인하지 못했습니다",
                "다시 확인",
            ),
        ] {
            let t = strings(lang);
            assert_eq!(feedback_labels(None, t.updates, t), (None, t.updates));
            assert_eq!(
                feedback_labels(Some(Outcome::Current), t.updates, t),
                (Some(current), t.updates)
            );
            assert_eq!(
                feedback_labels(Some(Outcome::Failed), t.updates, t),
                (Some(failed), retry)
            );
        }
    }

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

#[cfg(feature = "release-updates")]
fn stop_before_restart() -> installer::Result<()> {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    crate::CLIENT
        .get()
        .ok_or("UI not connected")?
        .stop_before_restart()?;
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    crate::stop_network();
    Ok(())
}
