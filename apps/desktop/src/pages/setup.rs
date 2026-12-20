use super::devices::Dispatcher;
use crate::{
    i18n::{self, Strings},
    theme,
    ui::*,
};
use nsh_core::prelude::*;
use orvyn_session::{Command, Snapshot};

pub fn first_run(s: &Snapshot) -> bool {
    s.ready && !s.options.setup_done && !s.devices.iter().any(|d| d.trusted)
}

pub fn permission(t: &'static Strings, allowed: Signal<bool>, send: Dispatcher) -> View {
    let ok = allowed.get();
    let mut controls = view().flex_row().items_center().gap(px(8.)).child(dot(ok));
    if !ok && cfg!(target_os = "macos") {
        controls = controls.child(action(t.settings, Kind::Primary, || {
            std::thread::spawn(|| {
                const ACCESSIBILITY: &str =
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg(ACCESSIBILITY)
                    .status();
            });
        }));
    }
    let hint = if cfg!(windows) {
        t.access_win
    } else if ok {
        t.gen_ok
    } else {
        t.access_hint
    };
    setting_row(
        t.access,
        hint,
        controls.child(action(t.retry, Kind::Quiet, move || {
            let granted = orvyn_session::input_access();
            allowed.set(granted);
            if granted {
                send(Command::RetryInput)
            }
        })),
    )
}

pub fn guide(
    state: Signal<Snapshot>,
    send: Dispatcher,
    devices: impl Fn() + Copy + 'static,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let allowed = signal(orvyn_session::input_access());
    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let t = i18n::strings(i18n::current(s.language));
        let dismiss = send.clone();
        let first = first_run(&s);
        let scan = send.clone();
        view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(14.))
                    .child(
                        view()
                            .p(px(12.))
                            .rounded(px(15.))
                            .bg(theme::accent_tint())
                            .child(glyph(BRAND, 36., theme::accent())),
                    )
                    .child(
                        view()
                            .flex_col()
                            .flex_1()
                            .gap(px(4.))
                            .child(page_title(t.welcome))
                            .child(caption(t.intro)),
                    ),
            )
            .child(
                group()
                    .child(setting_row(
                        t.lan,
                        format!(
                            "{}  {} · {}",
                            t.lan_hint,
                            t.found_count,
                            s.devices
                                .iter()
                                .filter(|d| d.state != orvyn_session::State::Offline)
                                .count()
                        ),
                        action(t.dev_rescan, Kind::Quiet, move || scan(Command::Scan)),
                    ))
                    .child(line())
                    .child(permission(t, allowed, send.clone()))
                    .child(line())
                    .child(setting_row(
                        t.connect,
                        t.pair_hint,
                        action(t.dev_pair, Kind::Primary, devices),
                    )),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        view()
                            .flex_1()
                            .child(caption(if s.lan_available == Some(false) {
                                t.no_route.to_owned()
                            } else if s.notice.is_empty() {
                                t.troubleshoot.to_owned()
                            } else {
                                s.notice
                            })),
                    )
                    .child(action(
                        if first { t.skip } else { t.nav_workspace },
                        Kind::Quiet,
                        move || {
                            if first {
                                dismiss(Command::SetupDone(true));
                            }
                            close();
                        },
                    )),
            )
    })))
}

pub fn recovery(t: &'static Strings, send: Dispatcher) -> impl IntoElement {
    page_shell(
        view()
            .child(glyph(BRAND, 48., theme::accent()))
            .child(page_title(t.recover))
            .child(caption(t.recover_hint))
            .child(action(t.resume_start, Kind::Primary, move || {
                send(Command::ResumeStartup)
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::sync::{Arc, Mutex};

    static ACTIONS: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn SetupFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            ready: true,
            language: orvyn_session::LanguagePref::ZhHans,
            ..Default::default()
        });
        app_window().id("main").content(move || {
            guide(
                state,
                Arc::new(|c| ACTIONS.lock().unwrap().push(c)),
                || {},
                || {},
            )
        })
    }

    #[test]
    fn setup_waits_for_startup_and_can_be_skipped() {
        let mut s = Snapshot::default();
        assert!(!first_run(&s));
        s.ready = true;
        assert!(first_run(&s));
        s.options.setup_done = true;
        assert!(!first_run(&s));
        let mut app = Headless::start(EngineConfig::new(windowed_root::<SetupFixture>())).unwrap();
        app.wait_for("欢迎使用 Orvyn").unwrap();
        app.press("重新搜索").unwrap();
        app.press("跳过引导").unwrap();
        assert!(matches!(
            ACTIONS.lock().unwrap().as_slice(),
            [Command::Scan, Command::SetupDone(true)]
        ));
    }
}
