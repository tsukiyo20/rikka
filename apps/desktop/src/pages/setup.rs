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

pub(crate) fn access_state(send: Dispatcher) -> Signal<bool> {
    let allowed = signal(rikka_session::input_access());
    #[cfg(target_os = "macos")]
    {
        let focus_send = send.clone();
        desktop::current_window().on_focus_change(move |focused| {
            if focused {
                refresh_access(allowed, &focus_send, false);
            }
        });
        #[cfg(not(test))]
        if !allowed.get_untracked() {
            poll_access(allowed, send);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = send;
    allowed
}

#[cfg(all(target_os = "macos", not(test)))]
fn poll_access(allowed: Signal<bool>, send: Dispatcher) {
    set_timeout(std::time::Duration::from_secs(1), move || {
        refresh_access(allowed, &send, false);
        if !allowed.get_untracked() {
            poll_access(allowed, send);
        }
    });
}

fn refresh_access(allowed: Signal<bool>, send: &Dispatcher, manual: bool) {
    apply_access(allowed, send, manual, rikka_session::input_access());
}

fn apply_access(allowed: Signal<bool>, send: &Dispatcher, manual: bool, granted: bool) {
    let changed = allowed.get_untracked() != granted;
    if changed {
        allowed.set(granted);
    }
    if granted && (changed || manual) {
        send(Command::RetryInput);
    }
}

pub(crate) fn open_access_settings() {
    #[cfg(target_os = "macos")]
    rikka_session::request_input_access();
    std::thread::spawn(|| {
        const ACCESSIBILITY: &str =
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(ACCESSIBILITY)
            .status();
    });
}

#[cfg(target_os = "macos")]
pub(super) fn open_network_settings() {
    std::thread::spawn(|| {
        const NETWORK: &str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_LocalNetwork";
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(NETWORK)
            .status();
    });
}

pub fn permission(t: &'static Strings, allowed: Signal<bool>, _send: Dispatcher) -> View {
    let ok = allowed.get();
    let mut controls = view().flex_row().items_center().gap(px(8.)).child(dot(ok));
    if !ok && cfg!(target_os = "macos") {
        controls = controls.child(action(t.settings, Kind::Primary, open_access_settings));
    } else if ok && cfg!(target_os = "macos") {
        controls = controls.child(caption(t.access_allowed));
    }
    let hint = if cfg!(windows) {
        if crate::elevated::is_elevated() {
            t.access_allowed
        } else {
            t.access_win
        }
    } else if ok {
        t.access_allowed
    } else {
        t.access_hint
    };
    setting_row(t.access, hint, controls)
}

#[derive(Clone, Copy)]
pub(super) struct Login {
    login_enabled: Signal<bool>,
    login_failed: Signal<bool>,
}
impl Login {
    pub(super) fn new() -> Self {
        let login_enabled = signal(false);
        let login_failed = signal(false);

        spawn(async move {
            let reg = desktop::launch_at_login().await;
            #[cfg(windows)]
            let elev = {
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::elevated::autostart_enabled());
                });
                loop {
                    match rx.try_recv() {
                        Ok(v) => break v,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            let _ = next_frame().await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break false,
                    }
                }
            };
            #[cfg(not(windows))]
            let elev = false;
            login_enabled.set(reg || elev);
        });

        Self {
            login_enabled,
            login_failed,
        }
    }
    pub(super) fn row(self, t: &'static Strings) -> View {
        let Self {
            login_enabled,
            login_failed,
        } = self;
        let enabled = login_enabled.get();
        let login_subtitle = if login_failed.get() {
            t.gen_login_unavail
        } else {
            t.gen_login_desc
        };

        setting_row(
            t.gen_login_title,
            login_subtitle,
            toggle_switch(t.gen_login_title, enabled, move |next| {
                login_failed.set(false);
                spawn(async move {
                    #[cfg(windows)]
                    {
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let installed = crate::elevated::task_installed();
                            if installed {
                                let res = crate::elevated::set_enabled(true, next);
                                let auto = crate::elevated::autostart_enabled();
                                let _ = tx.send(Some((res, auto)));
                            } else {
                                let _ = tx.send(None);
                            }
                        });
                        let handled = loop {
                            match rx.try_recv() {
                                Ok(v) => break v,
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    let _ = next_frame().await;
                                }
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => break None,
                            }
                        };
                        if let Some((res, auto)) = handled {
                            match res {
                                Ok(()) => {
                                    // Keep Registry Run disabled so logon never spawns a duplicate instance.
                                    let _ = desktop::set_launch_at_login(false).await;
                                    login_enabled.set(auto);
                                }
                                Err(_) => {
                                    login_enabled.set(auto);
                                    login_failed.set(true);
                                }
                            }
                            return;
                        }
                    }
                    match desktop::set_launch_at_login(next).await {
                        Ok(()) => {
                            login_enabled.set(desktop::launch_at_login().await);
                        }
                        Err(_) => {
                            login_failed.set(true);
                        }
                    }
                });
            }),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct InputServiceToggle {
    owner: Owner,
    installed: Signal<bool>,
    running: Signal<bool>,
    busy: Signal<bool>,
    failed: Signal<bool>,
}
impl InputServiceToggle {
    pub(super) fn new() -> Self {
        let owner = Owner::current();
        let installed = signal(false);
        let running = signal(false);
        let busy = signal(false);
        let failed = signal(false);
        #[cfg(windows)]
        spawn(async move {
            if let Ok((inst, run)) = nsh_core::element::blocking(crate::service::status).await {
                installed.set(inst);
                running.set(run);
            }
        });
        Self {
            owner,
            installed,
            running,
            busy,
            failed,
        }
    }
    pub(super) fn row(self, t: &'static Strings) -> Option<View> {
        if !cfg!(windows) {
            return None;
        }
        let Self {
            owner,
            installed,
            running,
            busy,
            failed,
        } = self;
        let is_on = installed.get();
        let is_running = running.get();
        let is_busy = busy.get();
        let subtitle = if failed.get() {
            t.gen_service_failed
        } else {
            t.gen_service_desc
        };
        let mut controls = view().flex_row().items_center().gap(px(8.));
        if is_on && is_running {
            controls = controls.child(dot(true)).child(caption(t.gen_running));
        }
        controls = controls.child(view().opacity(if is_busy { 0.45 } else { 1.0 }).child(
            toggle_switch(t.gen_service_title, is_on, move |next| {
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                failed.set(false);
                tracing::info!(
                    next,
                    elevated = crate::elevated::is_elevated(),
                    "user toggled Windows Lock Screen & UAC input service switch"
                );
                owner.run(|| {
                    spawn(async move {
                        let out = nsh_core::element::blocking(move || {
                            let res = crate::service::set_enabled(next);
                            if res.is_ok() && next {
                                // Give the Session 0 service a brief moment to spawn the active-session worker pipe.
                                std::thread::sleep(std::time::Duration::from_millis(400));
                            }
                            let st = crate::service::status();
                            (res, st)
                        })
                        .await;
                        if let Ok((res, (inst, run))) = out {
                            installed.set(inst);
                            running.set(run);
                            match res {
                                Ok(()) => {
                                    tracing::info!(
                                        next,
                                        installed = inst,
                                        running = run,
                                        "Windows input service toggle completed"
                                    );
                                }
                                Err(err) => {
                                    tracing::warn!(
                                        next,
                                        installed = inst,
                                        running = run,
                                        error = %err,
                                        "Windows input service toggle failed"
                                    );
                                    failed.set(true);
                                }
                            }
                        }
                        busy.set(false);
                    });
                });
            }),
        ));
        Some(setting_row(t.gen_service_title, subtitle, controls))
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
    allowed: Signal<bool>,
    send: Dispatcher,
    devices: impl Fn() + Copy + 'static,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let login = Login::new();
    let input_service = InputServiceToggle::new();
    let pairing = signal(false);
    let stable_state = computed(move || state.with(Snapshot::without_live_telemetry));
    page_shell(view().child(dynamic(move || {
        let s = stable_state.get();
        let t = i18n::strings(i18n::current(s.language));
        let dismiss = send.clone();
        let first = first_run(&s);
        let scan = send.clone();
        let access = send.clone();
        let keys = send.clone();
        let mouse = send.clone();
        let clip = send.clone();
        let edge_drop = send.clone();
        let corners = send.clone();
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
            return header.child(caption(s.notice.map_or(t.dev_preparing, t.notice)));
        }
        if !pairing.get() {
            // Step 1: Permissions & LAN readiness first so macOS Accessibility / Windows
            // System Input Service is never accidentally skipped before starting.
            let mut setup_group = group();
            if let Some(svc_row) = input_service.row(t) {
                setup_group = setup_group.child(svc_row).child(line());
            }
            setup_group = setup_group
                .child(permission(t, allowed, send.clone()))
                .child(line())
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
                    dot(!s.network_denied && s.lan_available != Some(false)),
                ));
            let skip_allowed = cfg!(not(target_os = "macos")) || allowed.get();
            let mut footer = view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.));
            if skip_allowed {
                footer = footer.child(action(
                    if first { t.skip } else { t.nav_workspace },
                    Kind::Quiet,
                    move || {
                        if first {
                            dismiss(Command::SetupDone(true));
                        }
                        close();
                    },
                ));
            } else {
                footer = footer.child(caption(t.access_hint));
            }
            footer = footer.child(action(t.setup_next, Kind::Primary, move || {
                refresh_access(allowed, &access, false);
                scan(Command::Scan);
                pairing.set(true)
            }));
            let network_notice = if s.network_denied {
                #[cfg(target_os = "macos")]
                let notice = view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(view().flex_1().child(caption(t.network_denied)))
                    .child(action(t.settings, Kind::Quiet, open_network_settings));
                #[cfg(not(target_os = "macos"))]
                let notice = view().child(caption(t.network_denied));
                notice
            } else if s.lan_available == Some(false) {
                view().child(caption(t.no_route))
            } else {
                view().child(caption(s.notice.map_or(t.troubleshoot, t.notice)))
            };
            return header
                .child(heading_step(1, t.setup_permissions))
                .child(setup_group)
                .child(network_notice)
                .child(footer);
        }
        let prefs = group()
            .child(login.row(t))
            .child(line())
            .child(setting_row(
                t.ws_share,
                t.setup_motion,
                toggle_switch(t.ws_share, s.share_enabled, move |v| {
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
            ))
            .child(line())
            .child(setting_row(
                t.clip,
                t.setup_clipboard_hint,
                toggle_switch(t.clip, s.options.auto_clipboard, move |v| {
                    clip(Command::SetAutoClipboard(v))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.file_edge_drop_title,
                t.file_edge_drop_desc,
                toggle_switch(t.file_edge_drop_title, s.options.edge_drag_drop, move |v| {
                    edge_drop(Command::SetEdgeDragDrop(v))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.corners,
                t.corners_hint,
                toggle_switch(t.corners, s.options.corners, move |v| {
                    corners(Command::SetCorners(v))
                }),
            ));
        header
            .child(heading_step(2, t.setup_preferences))
            .child(prefs)
            .child(caption(t.pair_hint))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(action(t.setup_back, Kind::Quiet, move || {
                        pairing.set(false)
                    }))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(action(t.setup_finish, Kind::Quiet, move || {
                                if first {
                                    dismiss(Command::SetupDone(true));
                                }
                                close();
                            }))
                            .child(action(t.ws_go_pair, Kind::Primary, move || {
                                if first {
                                    finish(Command::SetupDone(true));
                                }
                                devices()
                            })),
                    ),
            )
    })))
}

pub fn recovery(t: &'static Strings, send: Dispatcher) -> impl IntoElement {
    page_shell(
        view().w_full().items_center().pt(px(40.)).child(
            group()
                .max_w(px(440.))
                .p(px(28.))
                .items_center()
                .gap(px(14.))
                .child(glyph(BRAND, 40., theme::ink()))
                .child(page_title(t.recover))
                .child(caption(t.recover_hint))
                .child(
                    view()
                        .pt(px(6.))
                        .child(action(t.resume_start, Kind::Primary, move || {
                            send(Command::ResumeStartup)
                        })),
                ),
        ),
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
    fn PermissionFixture() -> impl IntoElement {
        app_window().id("main").content(|| {
            let allowed = signal(false);
            let retries = signal(0);
            let (tx, rx) = std::sync::mpsc::channel();
            let send: Dispatcher = Arc::new(move |c| tx.send(c).unwrap());
            let t = i18n::strings(i18n::Lang::ZhHans);
            let check = send.clone();
            view()
                .flex_col()
                .child(action("授权", Kind::Quiet, move || {
                    apply_access(allowed, &check, false, true);
                    apply_access(allowed, &check, false, true);
                    retries.set(
                        rx.try_iter()
                            .filter(|c| matches!(c, Command::RetryInput))
                            .count(),
                    );
                }))
                .child(dynamic(move || permission(t, allowed, send.clone())))
                .child(dynamic(move || {
                    caption(format!("Retries {}", retries.get()))
                }))
        })
    }

    #[test]
    fn permission_grant_refreshes_view_and_retries_once() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<PermissionFixture>())).unwrap();
        app.wait_for("授权").unwrap();
        app.press("授权").unwrap();
        #[cfg(target_os = "macos")]
        app.wait_for("已授权").unwrap();
        app.wait_for("Retries 1").unwrap();
    }

    #[component]
    fn SetupFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            ready: true,
            language: rikka_session::LanguagePref::ZhHans,
            ..Default::default()
        });
        app_window().id("main").content(move || {
            let allowed = signal(rikka_session::input_access());
            guide(
                state,
                allowed,
                Arc::new(|c| ACTIONS.lock().unwrap().push(c)),
                || {},
                || {},
            )
        })
    }

    #[test]
    fn setup_waits_for_startup_and_can_be_skipped() {
        ACTIONS.lock().unwrap().clear();
        let mut s = Snapshot::default();
        assert!(!first_run(&s));
        s.ready = true;
        assert!(first_run(&s));
        s.options.setup_done = true;
        assert!(!first_run(&s));
        let mut app = Headless::start(EngineConfig::new(windowed_root::<SetupFixture>())).unwrap();
        app.wait_for("欢迎使用 rikka").unwrap();
        app.wait_for("允许键鼠控制").unwrap();
        app.press("下一步").unwrap();
        app.wait_for("登录时自动启动").unwrap();
        app.press("键盘跟随鼠标").unwrap();
        app.press("共享剪贴板").unwrap();
        app.press("保护屏幕四角").unwrap();
        app.press("稍后配对").unwrap();
        app.press("上一步").unwrap();
        app.wait_for("允许键鼠控制").unwrap();
        assert!(matches!(
            ACTIONS.lock().unwrap().as_slice(),
            [
                Command::Scan,
                Command::SetKeyboard(false),
                Command::SetAutoClipboard(false),
                Command::SetCorners(false),
                Command::SetupDone(true),
            ]
        ));
    }
}
