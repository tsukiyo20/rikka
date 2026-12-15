use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{
        caption, group, line, page_shell, page_title, pill, section_label, segmented, setting_row,
        toggle_switch,
    },
};
use nsh_core::prelude::*;
use orvyn_session::{Command, Edge, ShareConfig, ShareState, Snapshot};

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let expanded = signal(false);
    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let cfg = s.share_config;
        let status_text = match &s.share_state {
            ShareState::Active(_) => t.share_status_active.to_owned(),
            ShareState::Idle => t.share_status_idle.to_owned(),
            ShareState::Paused => t.share_status_paused.to_owned(),
            ShareState::Unavailable(msg) => msg.clone(),
        };

        let toggle_dispatch = dispatch.clone();
        let key_dispatch = dispatch.clone();
        let edge_dispatch = dispatch.clone();
        let hz_dispatch = dispatch.clone();

        view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(t.nav_sharing))
                    .child(caption(t.sharing_subtitle)),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.sharing_section_input))
                    .child(
                        group()
                            .child(setting_row(
                                t.sharing_mouse_title,
                                status_text,
                                toggle_switch(
                                    t.sharing_mouse_title,
                                    s.share_enabled,
                                    move |enabled| {
                                        toggle_dispatch(Command::SetShareEnabled(enabled))
                                    },
                                ),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.sharing_kb_title,
                                t.keyboard_hint,
                                toggle_switch(t.sharing_kb_title, s.keyboard, move |v| {
                                    key_dispatch(Command::SetKeyboard(v))
                                }),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.sharing_edge_title,
                                t.sharing_edge_desc,
                                segmented(
                                    &[
                                        (i18n::edge_label(lang, Edge::Left), Edge::Left),
                                        (i18n::edge_label(lang, Edge::Right), Edge::Right),
                                        (i18n::edge_label(lang, Edge::Top), Edge::Top),
                                        (i18n::edge_label(lang, Edge::Bottom), Edge::Bottom),
                                    ],
                                    cfg.edge,
                                    move |edge| {
                                        edge_dispatch(Command::SetShareConfig(ShareConfig {
                                            edge,
                                            hz: cfg.hz,
                                        }))
                                    },
                                ),
                            ))
                            .child(line())
                            .child(setting_row(t.sharing_rate_title, t.sharing_rate_desc, {
                                let choices = [
                                    (t.gen_lang_auto, 0),
                                    ("125 Hz", 125),
                                    ("250 Hz", 250),
                                    ("500 Hz", 500),
                                    ("1000 Hz", 1000),
                                    ("2000 Hz · β", 2000),
                                    ("4000 Hz · β", 4000),
                                    ("8000 Hz · β", 8000),
                                ];
                                crate::ui::choice_menu(
                                    t.sharing_rate_title,
                                    choices,
                                    cfg.hz,
                                    move |hz| {
                                        hz_dispatch(Command::SetShareConfig(ShareConfig {
                                            edge: cfg.edge,
                                            hz,
                                        }))
                                    },
                                )
                            }))
                            .child(line())
                            .child(setting_row(
                                t.sharing_esc_title,
                                t.sharing_esc_desc,
                                pill("Esc"),
                            )),
                    ),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        nsh_base::button()
                            .on_press(move || expanded.set(!expanded.get_untracked()))
                            .child(section_label(t.sharing_section_future))
                            .child(caption(if expanded.get() { "⌃" } else { "⌄" }))
                            .flex_row()
                            .gap(px(8.)),
                    )
                    .child(if !expanded.get() {
                        view()
                    } else {
                        group()
                            .child(setting_row(
                                t.sharing_audio_title,
                                t.sharing_audio_desc,
                                pill(t.sharing_soon),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.sharing_ddc_title,
                                t.sharing_ddc_desc,
                                pill(t.sharing_soon),
                            ))
                    }),
            )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use orvyn_session::LanguagePref;
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn SharingFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            share_enabled: true,
            share_config: ShareConfig {
                edge: Edge::Right,
                hz: 500,
            },
            share_state: ShareState::Active("0123456789".into()),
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
    fn sharing_controls_dispatch_commands() {
        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<SharingFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("双向鼠标共享").unwrap();
        app.press("双向鼠标共享").unwrap();
        app.press("键盘跟随鼠标").unwrap();
        app.press("左侧").unwrap();
        app.press("500 Hz  ⌄").unwrap();
        app.choose_menu_item("1000 Hz").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetShareEnabled(false),
                Command::SetKeyboard(true),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Left,
                    hz: 500
                }),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Right,
                    hz: 1000
                }),
            ]
        ));
    }
}
