//! One update task per app. The status strip stays mounted across tab changes.
use crate::{
    i18n::Strings,
    theme,
    ui::{Kind, caption, confirm_dialog},
};
use nsh_core::{
    element::{Owner, desktop, global},
    prelude::*,
    runtime::{UpdatePromptOptions, prompt_for_update, set_update_presenter},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default)]
struct Status {
    label: Option<String>,
    percent: Option<f32>,
}

#[derive(Clone, Default)]
struct Busy(Option<&'static str>);

pub(super) fn busy() -> Option<&'static str> {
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
    super::schedule::manual(beta);
    super::recovery::dismiss();
    crate::diagnostics::update("checking");
    stage(t.update_checking);
    Owner::detached().run(|| {
        spawn(async move {
            let result = run(quiet, beta, t, locale).await;
            global::<Status>().set(Status::default());
            global::<Busy>().set(Busy::default());
            if let Err(e) = result {
                tracing::warn!(error = %e, quiet, beta, "update flow failed");
                super::recovery::failed();
                prompt(t.update_error.into(), t.update_help.into(), t, false).await;
            }
        })
    });
}

async fn run(
    quiet: bool,
    beta: bool,
    t: &'static Strings,
    locale: &'static str,
) -> Result<(), String> {
    if super::channels()
        && super::rollback::eligible(quiet, beta, env!("CARGO_PKG_VERSION"))
        && super::rollback::try_return(t)
            .await
            .map_err(|e| e.to_string())?
    {
        return Ok(());
    }
    #[cfg(windows)]
    if super::msi::installed() {
        return super::msi::run(quiet, beta, t, locale)
            .await
            .map_err(|e| e.to_string());
    }
    // NSH invokes its presenter synchronously when a verified offer is ready.
    let pending = Rc::new(RefCell::new(None));
    let slot = pending.clone();
    set_update_presenter(move |offer| {
        if !offer.can_install {
            return false;
        }
        *slot.borrow_mut() = Some(offer.clone());
        true
    });
    let mut options = UpdatePromptOptions::default().quiet(quiet).locale(locale);
    if beta {
        options = options.channel("beta");
    }
    prompt_for_update(options).await;
    finish_check(pending.take(), t).await
}

async fn finish_check(
    offer: Option<nsh_core::runtime::UpdatePrompt>,
    t: &'static Strings,
) -> Result<(), String> {
    // NSH handles no update, check errors and fallback alerts. No captured
    // offer does not imply the installed version is current.
    let Some(offer) = offer else {
        return Ok(());
    };
    if !confirm(&offer.version, offer.notes.as_deref(), t).await {
        super::schedule::later(&offer.version);
        return Ok(());
    }
    if !super::schedule::can_restart(t).await {
        return Ok(());
    }
    desktop::main_window().show();
    super::recovery::mark(&offer.version, false).map_err(|e| e.to_string())?;
    download(t, 0, None);
    offer
        .download(move |n, total| download(t, n, total))
        .await?;
    if !super::schedule::can_restart(t).await {
        return Ok(());
    }
    super::recovery::mark(&offer.version, true).map_err(|e| e.to_string())?;
    stage(t.update_install);
    nsh_core::element::timer(std::time::Duration::from_millis(100)).await;
    if !super::schedule::can_restart(t).await {
        return Ok(());
    }
    // Clear session.lock cleanly before the updater terminates and relaunches the app.
    let _ = nsh_core::element::blocking(crate::stop_network).await;
    offer.install_and_restart().await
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
    fn framework_handled_check_finishes_without_a_second_dialog() {
        use std::task::{Context, Poll, Waker};
        // No UI host: opening a second modal would require a window or suspend.
        let mut check = std::pin::pin!(finish_check(None, strings(Lang::ZhHans)));
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(check.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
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
