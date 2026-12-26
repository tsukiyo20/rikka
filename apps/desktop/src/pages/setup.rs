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
    login_notice: Signal<String>,
}
impl Login {
    pub(super) fn new() -> Self {
        let login_enabled = signal(false);
        let login_notice = signal(String::new());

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
                                    login_notice.set(unavail_msg.into());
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
                            login_notice.set(unavail_msg.into());
                        }
                    }
                });
            }),
        )
    }
}
#[derive(Clone, Copy)]
pub(super) struct ElevatedLogin {
    enabled: Signal<bool>,
    busy: Signal<bool>,
    notice: Signal<String>,
}
impl ElevatedLogin {
    pub(super) fn new() -> Self {
        let enabled = signal(false);
        let busy = signal(false);
        let notice = signal(String::new());
        #[cfg(windows)]
        spawn(async move {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::elevated::task_installed());
            });
            loop {
                match rx.try_recv() {
                    Ok(installed) => {
                        enabled.set(installed);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        let _ = next_frame().await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        });
        Self {
            enabled,
            busy,
            notice,
        }
    }
    pub(super) fn row(self, t: &'static Strings, login: Login) -> Option<View> {
        if !cfg!(windows) {
            return None;
        }
        let Self {
            enabled,
            busy,
            notice,
        } = self;
        let is_on = enabled.get();
        let is_busy = busy.get();
        let note = notice.get();
        let subtitle = if note.is_empty() {
            t.gen_elevated_desc.to_owned()
        } else {
            note
        };
        let fail_msg = t.gen_elevated_failed;
        let mut controls = view().flex_row().items_center().gap(px(8.));
        if is_on && !crate::elevated::is_elevated() {
            controls = controls.child(action(t.gen_elevated_restart, Kind::Quiet, move || {
                notice.set(String::new());
                if crate::elevated::launch_via_task() {
                    crate::stop_network();
                    std::process::exit(0);
                } else {
                    notice.set(fail_msg.into());
                }
            }));
        } else if !is_on && crate::elevated::is_elevated() {
            controls = controls.child(action(
                t.gen_elevated_restart_normal,
                Kind::Quiet,
                move || {
                    notice.set(String::new());
                    if crate::elevated::launch_unelevated() {
                        crate::stop_network();
                        std::process::exit(0);
                    } else {
                        notice.set(fail_msg.into());
                    }
                },
            ));
        }
        controls = controls.child(view().opacity(if is_busy { 0.45 } else { 1.0 }).child(
            toggle_switch(t.gen_elevated_title, is_on, move |next| {
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                notice.set(String::new());
                let want_autostart = login.login_enabled.get_untracked();
                spawn(async move {
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = crate::elevated::set_enabled(next, want_autostart);
                        let installed = crate::elevated::task_installed();
                        let auto = crate::elevated::autostart_enabled();
                        let _ = tx.send((res, installed, auto));
                    });
                    loop {
                        match rx.try_recv() {
                            Ok((res, installed, auto)) => {
                                enabled.set(installed);
                                match res {
                                    Ok(()) if installed => {
                                        // Remove the duplicate non-elevated Registry Run entry while
                                        // keeping the "Launch at login" toggle reflecting the task trigger.
                                        let _ = desktop::set_launch_at_login(false).await;
                                        login.login_enabled.set(auto);
                                    }
                                    Ok(()) => {
                                        // Preserve the user's autostart preference when leaving elevated mode.
                                        if want_autostart {
                                            let _ = desktop::set_launch_at_login(true).await;
                                        }
                                        login.login_enabled.set(desktop::launch_at_login().await);
                                    }
                                    Err(_) => notice.set(fail_msg.into()),
                                }
                                busy.set(false);
                                break;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                let _ = next_frame().await;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                busy.set(false);
                                break;
                            }
                        }
                    }
                });
            }),
        ));
        Some(setting_row(t.gen_elevated_title, subtitle, controls))
    }
}

#[derive(Clone, Copy)]
pub(super) struct InputServiceToggle {
    installed: Signal<bool>,
    running: Signal<bool>,
    busy: Signal<bool>,
    notice: Signal<String>,
}
impl InputServiceToggle {
    pub(super) fn new() -> Self {
        let installed = signal(false);
        let running = signal(false);
        let busy = signal(false);
        let notice = signal(String::new());
        #[cfg(windows)]
        spawn(async move {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(crate::service::status());
            });
            loop {
                match rx.try_recv() {
                    Ok((inst, run)) => {
                        installed.set(inst);
                        running.set(run);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        let _ = next_frame().await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        });
        Self {
            installed,
            running,
            busy,
            notice,
        }
    }
    pub(super) fn row(self, t: &'static Strings) -> Option<View> {
        if !cfg!(windows) {
            return None;
        }
        let Self {
            installed,
            running,
            busy,
            notice,
        } = self;
        let is_on = installed.get();
        let is_running = running.get();
        let is_busy = busy.get();
        let note = notice.get();
        let subtitle = if note.is_empty() {
            t.gen_service_desc.to_owned()
        } else {
            note
        };
        let fail_msg = t.gen_service_failed;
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
                notice.set(String::new());
                spawn(async move {
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let res = crate::service::set_enabled(next);
                        if res.is_ok() && next {
                            // Give the Session 0 service a brief moment to spawn the active-session worker pipe.
                            std::thread::sleep(std::time::Duration::from_millis(400));
                        }
                        let st = crate::service::status();
                        let _ = tx.send((res, st));
                    });
                    loop {
                        match rx.try_recv() {
                            Ok((res, (inst, run))) => {
                                installed.set(inst);
                                running.set(run);
                                if res.is_err() {
                                    notice.set(fail_msg.into());
                                }
                                busy.set(false);
                                break;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                let _ = next_frame().await;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                busy.set(false);
                                break;
                            }
                        }
                    }
                });
            }),
        ));
        Some(setting_row(t.gen_service_title, subtitle, controls))
    }
}

#[derive(Clone, Copy)]
pub(super) struct PasteMenuToggle {
    enabled: Signal<bool>,
    notice: Signal<String>,
}
impl PasteMenuToggle {
    pub(super) fn new() -> Self {
        let enabled = signal(crate::paste_menu::is_installed());
        let notice = signal(String::new());
        Self { enabled, notice }
    }
    pub(super) fn row(self, t: &'static Strings) -> Option<View> {
        if !cfg!(windows) {
            return None;
        }
        let Self { enabled, notice } = self;
        let is_on = enabled.get();
        let note = notice.get();
        let subtitle = if note.is_empty() {
            t.gen_paste_menu_desc.to_owned()
        } else {
            note
        };
        let label = t.gen_paste_menu_label;
        let fail_msg = t.gen_paste_menu_failed;
        Some(setting_row(
            t.gen_paste_menu_title,
            subtitle,
            toggle_switch(t.gen_paste_menu_title, is_on, move |next| {
                notice.set(String::new());
                match crate::paste_menu::set_enabled(next, label) {
                    Ok(()) => enabled.set(crate::paste_menu::is_installed()),
                    Err(_) => {
                        enabled.set(crate::paste_menu::is_installed());
                        notice.set(fail_msg.into());
                    }
                }
            }),
        ))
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
    let allowed = access_state(send.clone());
    let login = Login::new();
    let elevated = ElevatedLogin::new();
    let input_service = InputServiceToggle::new();
    let pairing = signal(false);
    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let t = i18n::strings(i18n::current(s.language));
        let dismiss = send.clone();
        let first = first_run(&s);
        let scan = send.clone();
        let access = send.clone();
        let keys = send.clone();
        let mouse = send.clone();
        let clip = send.clone();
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
            return header.child(caption(if s.notice.is_empty() {
                t.dev_preparing.to_owned()
            } else {
                s.notice
            }));
        }
        if !pairing.get() {
            let mut prefs = group().child(login.row(t));
            if let Some(elev_row) = elevated.row(t, login) {
                prefs = prefs.child(line()).child(elev_row);
            }
            if let Some(svc_row) = input_service.row(t) {
                prefs = prefs.child(line()).child(svc_row);
            }
            prefs = prefs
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
                    t.corners,
                    t.corners_hint,
                    toggle_switch(t.corners, s.options.corners, move |v| {
                        corners(Command::SetCorners(v))
                    }),
                ));
            return header
                .child(heading_step(1, t.setup_preferences))
                .child(prefs)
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
                            refresh_access(allowed, &access, false);
                            scan(Command::Scan);
                            pairing.set(true)
                        })),
                );
        }
        header
            .child(heading_step(2, t.connect))
            .child(
                group()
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
                    )),
            )
            .child(caption(t.pair_hint))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(view().flex_1().child(caption(if s.network_denied {
                        t.network_denied.to_owned()
                    } else if s.lan_available == Some(false) {
                        t.no_route.to_owned()
                    } else if s.notice.is_empty() {
                        t.troubleshoot.to_owned()
                    } else {
                        s.notice
                    })))
                    .child(action(t.setup_back, Kind::Quiet, move || {
                        pairing.set(false)
                    }))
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
        app.press("共享剪贴板").unwrap();
        app.press("保护屏幕四角").unwrap();
        app.press("下一步").unwrap();
        app.press("稍后配对").unwrap();
        app.press("上一步").unwrap();
        app.press("使用默认设置开始").unwrap();
        assert!(matches!(
            ACTIONS.lock().unwrap().as_slice(),
            [
                Command::SetKeyboard(false),
                Command::SetAutoClipboard(false),
                Command::SetCorners(false),
                Command::Scan,
                Command::SetupDone(true),
                Command::SetupDone(true)
            ]
        ));
    }
}
