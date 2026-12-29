//! One update task per app. The status strip stays mounted across tab changes.
use super::feed::Check;
use crate::{
    i18n::Strings,
    theme,
    ui::{Kind, caption, confirm_dialog},
};

use nsh_core::{
    element::{Owner, blocking, desktop, global},
    prelude::*,
};

#[derive(Clone, Default)]
struct Status {
    label: Option<String>,
    percent: Option<f32>,
}

#[derive(Clone, Default)]
struct Busy(Option<&'static str>);

pub(crate) fn busy() -> Option<&'static str> {
    global::<Busy>().get().0
}

pub(super) fn stage(label: &'static str) {
    global::<Busy>().set(Busy(Some(label)));
    global::<Status>().set(Status {
        label: Some(label.into()),
        percent: None,
    });
}

fn transfer(t: &Strings, received: u64, total: Option<u64>) -> Status {
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1_000_000.);
    let percent = total
        .filter(|&n| n > 0)
        .map(|n| (received as f64 / n as f64 * 100.).min(99.99) as f32);
    if total.is_some_and(|size| size > 0 && received >= size) {
        return Status {
            label: Some(t.update_verify.into()),
            percent: None,
        };
    }
    let amount = match (total, percent) {
        (Some(size), Some(p)) => format!("{} / {} · {}%", mb(received), mb(size), p.floor()),
        _ => mb(received),
    };
    Status {
        label: Some(format!("{}  {amount}", t.update_downloading)),
        percent,
    }
}

pub(super) fn download(t: &Strings, received: u64, total: Option<u64>) {
    let status = transfer(t, received, total);
    let phase = if total.is_some_and(|size| size > 0 && received >= size) {
        t.update_verify
    } else {
        t.update_downloading
    };
    if global::<Busy>().get_untracked().0 != Some(phase) {
        global::<Busy>().set(Busy(Some(phase)));
    }
    global::<Status>().set(status);
}

pub(crate) fn strip() -> impl IntoElement {
    dynamic(|| {
        let status = global::<Status>().get();
        let Some(label) = status.label else {
            return view();
        };
        view()
            .flex_none()
            .flex_col()
            .gap(px(6.))
            .px(px(22.))
            .py(px(12.))
            .bg(theme::banner_bg())
            .child(caption(label))
            .child(
                nsh_base::progress()
                    .value(status.percent.unwrap_or_default())
                    .indeterminate(status.percent.is_none())
                    .track_style(|s| {
                        s.h(px(5.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(theme::divider())
                    })
                    .indicator_style(|s| s.h_full().rounded_full().bg(theme::accent())),
            )
    })
}

pub(super) fn check(quiet: bool, beta: bool, lang: crate::i18n::Lang) {
    let t = crate::i18n::strings(lang);
    let locale = super::notes::locale(lang);
    if global::<Busy>().get_untracked().0.is_some() {
        return;
    }
    if quiet {
        super::schedule::start(beta);
        return;
    }
    let id = global::<Feedback>().get_untracked().id.wrapping_add(1);
    global::<Feedback>().set(Feedback {
        id,
        beta,
        result: None,
    });
    super::schedule::manual(beta);
    super::recovery::dismiss();
    crate::diagnostics::update("checking");
    stage(t.update_checking);
    Owner::detached().run(|| {
        spawn(async move {
            let checked = blocking(move || super::feed::manual(beta, locale)).await;
            let result = match checked {
                Ok(Ok(Check::Current)) => {
                    super::schedule::current(beta);
                    show_result(id, beta, Outcome::Current);
                    Ok(())
                }
                Ok(Ok(Check::Return(offer))) => super::rollback::try_return(t, offer).await,
                Ok(Ok(Check::Upgrade(offer))) => upgrade(offer, beta, t).await,
                _ => {
                    crate::diagnostics::update("check unavailable");
                    show_result(id, beta, Outcome::Failed);
                    Ok(())
                }
            };
            global::<Status>().set(Status::default());
            global::<Busy>().set(Busy::default());
            if let Err(e) = result {
                tracing::warn!(error = %e, beta, "update flow failed");
                super::recovery::failed();
                prompt(t.update_error.into(), t.update_help.into(), t, false).await;
            }
        })
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Current,
    Failed,
}

#[derive(Clone, Default)]
struct Feedback {
    id: u64,
    beta: bool,
    result: Option<Outcome>,
}

impl Feedback {
    fn visible(&self, beta: bool) -> Option<Outcome> {
        self.result.filter(|_| self.beta == beta)
    }
    fn expire(&mut self, id: u64) {
        if self.id == id && self.result == Some(Outcome::Current) {
            self.result = None;
        }
    }
}

pub(super) fn feedback(beta: bool) -> Option<Outcome> {
    global::<Feedback>().get().visible(beta)
}

fn show_result(id: u64, beta: bool, result: Outcome) {
    global::<Feedback>().set(Feedback {
        id,
        beta,
        result: Some(result),
    });
    if result == Outcome::Current {
        spawn(async move {
            nsh_core::element::timer(std::time::Duration::from_secs(4)).await;
            global::<Feedback>().update(|f| f.expire(id));
        });
    }
}

async fn upgrade(
    offer: super::feed::Offer,
    _beta: bool,
    t: &'static Strings,
) -> super::installer::Result<()> {
    let asset = &offer.asset;
    if !confirm(&asset.version, asset.notes.as_deref(), t).await {
        super::schedule::later(&asset.version);
        return Ok(());
    }
    if !super::schedule::can_restart(t).await {
        return Ok(());
    }
    #[cfg(windows)]
    if offer.msi {
        return super::msi::run(offer, _beta, t).await;
    }
    desktop::main_window().show();
    let version = asset.version.clone();
    super::recovery::mark(&version, false)?;
    let staged = super::package::stage(offer.asset, t).await?;
    stage(t.update_verify);
    if !super::schedule::can_restart(t).await {
        super::recovery::dismiss();
        return Ok(());
    }
    super::recovery::mark(&version, true)?;
    stage(t.update_install);
    super::package::finish(staged).await?;
    blocking(super::stop_before_restart).await??;
    desktop::restart();
    Ok(())
}

pub(super) async fn confirm(version: &str, notes: Option<&str>, t: &'static Strings) -> bool {
    let versions = format!("{} → {version}", env!("CARGO_PKG_VERSION"));
    desktop::main_window().show();
    let notes = notes.unwrap_or_default().to_owned();
    let channel = if version.contains("-beta.") {
        "Beta"
    } else {
        t.update_channel.1
    };
    crate::ui::confirm_body(
        t.update_available.into(),
        move || super::notes::body(&notes, &versions, channel, t),
        t.update_confirm,
        Some(t.update_later),
        Kind::Primary,
    )
    .await
}

pub(super) async fn prompt(title: String, message: String, t: &Strings, install: bool) -> bool {
    // Ensure the main window is visible so the in-app modal host is mounted and reachable.
    desktop::main_window().show();
    confirm_dialog(
        title,
        message,
        if install { t.update_confirm } else { t.ws_done },
        install.then_some(t.dev_cancel),
        Kind::Primary,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, strings};
    #[test]
    fn result_is_channel_scoped_and_old_timers_cannot_clear_new_feedback() {
        let mut f = Feedback {
            id: 2,
            beta: true,
            result: Some(Outcome::Current),
        };
        assert_eq!(f.visible(false), None);
        f.expire(1);
        assert_eq!(f.visible(true), Some(Outcome::Current));
        f.expire(2);
        assert_eq!(f.visible(true), None);
        f.result = Some(Outcome::Failed);
        f.expire(2);
        assert_eq!(f.visible(true), Some(Outcome::Failed));
    }

    #[component]
    fn FeedbackFixture() -> impl IntoElement {
        let t = strings(Lang::ZhHans);
        desktop::window().id("main").content(move || {
            show_result(1, false, Outcome::Failed);
            dynamic(move || {
                crate::updates::manual_row(feedback(false), t.updates, t, move || {
                    show_result(2, false, Outcome::Current)
                })
            })
        })
    }

    #[test]
    fn retry_replaces_inline_failure_with_localized_success() {
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<FeedbackFixture>())).unwrap();
        let version = crate::updates::version_label(env!("CARGO_PKG_VERSION"));
        app.wait_for(&format!("{version} · 检查更新失败")).unwrap();
        app.press("重新检查").unwrap();
        app.wait_for(&format!("{version} · ✓ 已是最新版本"))
            .unwrap();
        app.wait_for(strings(Lang::ZhHans).updates).unwrap();
    }

    #[component]
    fn ProgressFixture() -> impl IntoElement {
        use crate::ui::{Kind, action};
        let t = strings(Lang::ZhHans);
        desktop::window().id("main").content(move || {
            view()
                .flex_col()
                .child(action("开始", Kind::Quiet, move || {
                    download(t, 1_000_000, Some(4_000_000))
                }))
                .child(action("安装", Kind::Quiet, move || {
                    stage(t.update_install)
                }))
                .child(strip())
        })
    }

    #[component]
    fn OfferFixture() -> impl IntoElement {
        let t = strings(Lang::ZhHans);
        desktop::window().id("main").content(move || {
            let result = signal("waiting");
            spawn(async move {
                let answer = confirm("1.2.10-beta.2", Some("## 更新内容\n\n- **改进**"), t).await;
                result.set(if answer { "accepted" } else { "deferred" });
            });
            view()
                .flex_1()
                .child(dynamic(move || text(result.get())))
                .child(crate::ui::modal_host())
        })
    }

    #[test]
    fn update_sheet_waits_for_explicit_consent() {
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        let t = strings(Lang::ZhHans);
        for (button, result) in [(t.update_later, "deferred"), (t.update_confirm, "accepted")] {
            let mut app =
                Headless::start(EngineConfig::new(windowed_root::<OfferFixture>())).unwrap();
            app.wait_for(t.update_available).unwrap();
            app.wait_for("Beta").unwrap();
            app.wait_for("更新内容").unwrap();
            app.press(button).unwrap();
            app.wait_for(result).unwrap();
        }
    }

    #[test]
    fn mounted_strip_tracks_download_and_install() {
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<ProgressFixture>())).unwrap();
        app.wait_for("开始").unwrap();
        app.press("开始").unwrap();
        app.wait_for("正在下载  1.0 MB / 4.0 MB · 25%").unwrap();
        app.press("安装").unwrap();
        app.wait_for(strings(Lang::ZhHans).update_install).unwrap();
    }

    #[test]
    fn reports_real_bytes_until_verification() {
        let t = strings(Lang::ZhHans);
        let partial = transfer(t, 1_000_000, Some(4_000_000));
        assert_eq!(partial.percent, Some(25.));
        assert!(partial.label.unwrap().contains("1.0 MB / 4.0 MB · 25%"));
        for size in [None, Some(0)] {
            let status = transfer(t, 1_000_000, size);
            assert!(status.percent.is_none());
            assert!(status.label.unwrap().contains("1.0 MB"));
        }
        let size = 100_000_000;
        assert!(transfer(t, size - 1, Some(size)).percent.unwrap() < 100.);
        assert_eq!(
            transfer(t, size, Some(size)).label.as_deref(),
            Some(t.update_verify)
        );
    }
}
