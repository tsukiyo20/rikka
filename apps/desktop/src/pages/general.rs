use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{
        caption, dot, group, line, page_shell, page_title, pill, section_label, segmented,
        setting_row, toggle_switch,
    },
};
use nsh_core::{element::desktop, prelude::*};
use orvyn_session::{Command, LanguagePref, ShareState, Snapshot, State, ThemeMode};

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let login_enabled = signal(false);
    let login_notice = signal(String::new());

    spawn(async move {
        login_enabled.set(desktop::launch_at_login().await);
    });

    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let theme_dispatch = dispatch.clone();
        let lang_dispatch = dispatch.clone();

        let trusted_count = s.devices.iter().filter(|d| d.trusted).count();
        let online_count = s
            .devices
            .iter()
            .filter(|d| matches!(d.state, State::Connected))
            .count();
        let (perm_label, perm_ok) = match &s.share_state {
            ShareState::Active(_) => (t.share_status_active.to_owned(), true),
            ShareState::Idle => (t.share_status_idle.to_owned(), true),
            ShareState::Paused => (t.share_status_paused.to_owned(), true),
            ShareState::Unavailable(msg) => (msg.clone(), false),
        };
        let local_name = if s.name.is_empty() {
            "Orvyn".to_owned()
        } else {
            s.name.clone()
        };

        let enabled = login_enabled.get();
        let note = login_notice.get();
        let login_subtitle = if note.is_empty() {
            t.gen_login_desc.to_owned()
        } else {
            note
        };
        let unavail_msg = t.gen_login_unavail;

        view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(t.nav_general))
                    .child(caption(t.gen_subtitle)),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_appearance))
                    .child(
                        group()
                            .child(setting_row(
                                t.gen_theme_title,
                                t.gen_theme_desc,
                                segmented(
                                    &[
                                        (t.gen_theme_system, ThemeMode::System),
                                        (t.gen_theme_light, ThemeMode::Light),
                                        (t.gen_theme_dark, ThemeMode::Dark),
                                    ],
                                    s.theme_mode,
                                    move |mode| theme_dispatch(Command::SetThemeMode(mode)),
                                ),
                            ))
                            .child(line())
                            .child(
                                view()
                                    .w_full()
                                    .py(px(12.))
                                    .flex_col()
                                    .gap(px(10.))
                                    .child(
                                        view()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                text(t.gen_lang_title)
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(crate::theme::ink()),
                                            )
                                            .child(caption(t.gen_lang_desc)),
                                    )
                                    .child(segmented(
                                        &[
                                            (t.gen_lang_auto, LanguagePref::System),
                                            ("简中", LanguagePref::ZhHans),
                                            ("繁中", LanguagePref::ZhHant),
                                            ("EN", LanguagePref::En),
                                            ("日本語", LanguagePref::Ja),
                                            ("한국어", LanguagePref::Ko),
                                        ],
                                        s.language,
                                        move |pref| lang_dispatch(Command::SetLanguage(pref)),
                                    )),
                            ),
                    ),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_startup))
                    .child(
                        group()
                            .child(setting_row(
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
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_tray_title,
                                t.gen_tray_desc,
                                pill(t.gen_enabled),
                            )),
                    ),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_diag))
                    .child(
                        group()
                            .child(setting_row(
                                t.gen_mdns_title,
                                format!("{local_name} · _orvyn._udp.local."),
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(s.ready))
                                    .child(caption(if s.ready {
                                        t.gen_running
                                    } else {
                                        t.not_ready
                                    })),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_devices_title,
                                format!("{online_count} / {trusted_count}"),
                                pill(format!("{online_count} / {trusted_count}")),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_perm_title,
                                perm_label,
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(perm_ok))
                                    .child(caption(if perm_ok {
                                        t.gen_ok
                                    } else {
                                        t.gen_attention
                                    })),
                            )),
                    ),
            )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn GeneralFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            theme_mode: ThemeMode::System,
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(|cmd| {
            if let Some(log) = RECORDED.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        app_window()
            .id("main")
            .content(move || page(state, dispatch.clone()))
    }

    #[test]
    fn appearance_and_language_controls_dispatch_commands() {
        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<GeneralFixture>())).unwrap();
        app.wait_for("外观模式").unwrap();
        app.press("深色").unwrap();
        app.press("日本語").unwrap();
        app.press("EN").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetThemeMode(ThemeMode::Dark),
                Command::SetLanguage(LanguagePref::Ja),
                Command::SetLanguage(LanguagePref::En),
            ]
        ));
    }
}
