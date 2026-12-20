use super::devices::Dispatcher;
use crate::{
    i18n::{self, Strings},
    theme,
    ui::*,
};
use nsh_core::{element::desktop, prelude::*};
use rikka_session::{Command, Snapshot};

pub fn first_run(s: &Snapshot) -> bool {
    s.ready && !s.options.setup_done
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
            let granted = rikka_session::input_access();
            allowed.set(granted);
            if granted {
                send(Command::RetryInput)
            }
        })),
    )
}

#[derive(Clone, Copy)]
pub(super) struct Login {
    login_enabled: Signal<bool>,
    login_notice: Signal<String>,
}
impl Login {
    pub(super) fn new() -> Self {
        let login_enabled = signal(false);
        let login_notice = signal(String::new());

        spawn(async move {
            login_enabled.set(desktop::launch_at_login().await);
        });

        Self {
            login_enabled,
            login_notice,
        }
    }
    pub(super) fn row(self, t: &'static Strings) -> View {
        let Self {
            login_enabled,
            login_notice,
        } = self;
        let enabled = login_enabled.get();
        let note = login_notice.get();
        let login_subtitle = if note.is_empty() {
            t.gen_login_desc.to_owned()
        } else {
            note
        };
        let unavail_msg = t.gen_login_unavail;

        setting_row(
            t.gen_login_title,
            login_subtitle,
            toggle_switch(t.gen_login_title, enabled, move |next| {
                login_notice.set(String::new());
                spawn(async move {
                    match desktop::set_launch_at_login(next).await {
                        Ok(()) => {
                            login_enabled.set(desktop::launch_at_login().await);
                        }
                        Err(_) => {
                            login_notice.set(unavail_msg.into());
                        }
                    }
                });
            }),
        )
    }
}
fn heading_step(n: u8, title: &'static str) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .child(pill(format!("{n} / 2")))
        .child(heading(title))
}

pub fn guide(
    state: Signal<Snapshot>,
    send: Dispatcher,
    devices: impl Fn() + Copy + 'static,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let allowed = signal(rikka_session::input_access());
    let login = Login::new();
    let pairing = signal(false);
    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let t = i18n::strings(i18n::current(s.language));
        let dismiss = send.clone();
        let first = first_run(&s);
        let scan = send.clone();
        let keys = send.clone();
        let mouse = send.clone();
        let finish = send.clone();
        let header = view().flex_col().gap(px(20.)).child(
            view()
                .flex_row()
                .items_center()
                .gap(px(14.))
                .child(
                    view()
                        .p(px(12.))
                        .rounded(px(15.))
                        .bg(theme::ink())
                        .child(glyph(BRAND, 36., theme::window_bg())),
                )
                .child(
                    view()
                        .flex_col()
                        .flex_1()
                        .gap(px(4.))
                        .child(page_title(t.welcome))
                        .child(caption(t.intro)),
                ),
        );
        if !s.ready {
            return header.child(caption(if s.notice.is_empty() {
                t.dev_preparing.to_owned()
            } else {
                s.notice
            }));
        }
        if !pairing.get() {
            return header
                .child(heading_step(1, t.setup_preferences))
                .child(
                    group()
                        .child(login.row(t))
                        .child(line())
                        .child(setting_row(
                            t.sharing_mouse_title,
                            t.setup_motion,
                            toggle_switch(t.sharing_mouse_title, s.share_enabled, move |v| {
                                mouse(Command::SetShareEnabled(v))
                            }),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.sharing_kb_title,
                            t.keyboard_hint,
                            toggle_switch(t.sharing_kb_title, s.keyboard, move |v| {
                                keys(Command::SetKeyboard(v))
                            }),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(action(
                            if first { t.skip } else { t.nav_workspace },
                            Kind::Quiet,
                            move || {
                                if first {
                                    dismiss(Command::SetupDone(true));
                                }
                                close();
                            },
                        ))
                        .child(action(t.setup_next, Kind::Primary, move || {
                            pairing.set(true)
                        })),
                );
        }
        header
            .child(heading_step(2, t.connect))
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
                                .filter(|d| d.state != rikka_session::State::Offline)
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
                        action(t.dev_pair, Kind::Primary, move || {
                            if first {
                                finish(Command::SetupDone(true));
                            }
                            devices()
                        }),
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
                    .child(action(t.setup_back, Kind::Quiet, move || {
                        pairing.set(false)
                    })),
            )
    })))
}

pub fn recovery(t: &'static Strings, send: Dispatcher) -> impl IntoElement {
    page_shell(
        view()
            .child(glyph(BRAND, 48., theme::ink()))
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
            language: rikka_session::LanguagePref::ZhHans,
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
        app.wait_for("欢迎使用 Rikka").unwrap();
        app.wait_for("登录时自动启动").unwrap();
        app.press("键盘跟随鼠标").unwrap();
        app.press("下一步").unwrap();
        app.press("重新搜索").unwrap();
        app.press("上一步").unwrap();
        app.press("跳过引导").unwrap();
        assert!(matches!(
            ACTIONS.lock().unwrap().as_slice(),
            [
                Command::SetKeyboard(false),
                Command::Scan,
                Command::SetupDone(true)
            ]
        ));
    }
}
