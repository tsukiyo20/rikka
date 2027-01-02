//! Dedicated Rikka Island settings page (shortcut, idle auto-hide, and Live Activities).
use super::devices::Dispatcher;
use super::files::{CardTone, IslandController, draggable_file_card, shortcut_recorder_with};
use crate::ui::{
    Kind, action, caption, choice_menu, group, line, page_header, page_shell, setting_row,
    setting_row_tip,
};
use nsh_core::prelude::*;
use rikka_session::{Command, DEFAULT_ISLAND_SHORTCUT, Snapshot};

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    island: Option<IslandController>,
) -> impl IntoElement {
    let recording = signal(false);
    let stable_state = computed(move || state.with(super::selectors::island));
    let content = view().child(dynamic(move || {
        let s = stable_state.get();
        let t = crate::i18n::strings(crate::i18n::current(s.language));
        let shortcut_sub = if island.as_ref().is_some_and(|i| i.has_conflict()) {
            t.island_shortcut_conflict
        } else {
            t.island_desc
        };

        let enabled_send = dispatch.clone();
        let shortcut_send = dispatch.clone();
        let menu_send = dispatch.clone();
        let hide_send = dispatch.clone();
        let audio_live_send = dispatch.clone();
        let island_enabled = s.island_enabled;

        let toggle_ctrl = island.filter(|_| island_enabled).map(|ctrl| {
            let open = ctrl.is_open();
            let label = if open { t.island_hide } else { t.island_show };
            let kind = if open { Kind::Quiet } else { Kind::Primary };
            action(label, kind, move || ctrl.toggle())
        });

        let mut behavior_card = group().child(setting_row(
            t.island_enabled_title,
            t.island_enabled_desc,
            crate::ui::toggle_switch(t.island_enabled_title, island_enabled, move |on| {
                enabled_send(Command::SetIslandEnabled(on));
            }),
        ));
        if island_enabled {
            if let Some(btn) = toggle_ctrl {
                behavior_card = behavior_card.child(line()).child(setting_row(
                    t.island_preview_title,
                    t.island_preview_desc,
                    btn,
                ));
            }
            behavior_card = behavior_card
                .child(line())
                .child(setting_row(
                    t.island_shortcut_label,
                    if island.as_ref().is_some_and(|i| i.has_conflict()) {
                        shortcut_sub
                    } else {
                        ""
                    },
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(shortcut_recorder_with(
                            recording,
                            s.island_shortcut.clone(),
                            s.mac,
                            t.island_shortcut_label,
                            t,
                            move |v| shortcut_send(Command::SetIslandShortcut(v)),
                        ))
                        .child({
                            let reset = menu_send.clone();
                            let clear = menu_send.clone();
                            crate::ui::action_menu(
                                crate::ui::menu_icon_trigger(
                                    t.island_shortcut_label,
                                    crate::ui::MORE_HORIZONTAL,
                                ),
                                Align::End,
                                vec![
                                    crate::ui::MenuEntry::item(
                                        t.island_shortcut_reset,
                                        move || {
                                            reset(Command::SetIslandShortcut(
                                                DEFAULT_ISLAND_SHORTCUT.to_owned(),
                                            ))
                                        },
                                    ),
                                    crate::ui::MenuEntry::item(
                                        t.island_shortcut_clear,
                                        move || clear(Command::SetIslandShortcut(String::new())),
                                    ),
                                ],
                            )
                        }),
                ))
                .child(line())
                .child(setting_row(
                    t.island_auto_hide_title,
                    t.island_auto_hide_desc,
                    choice_menu(
                        t.island_auto_hide_title,
                        [
                            (t.island_auto_hide_10s, 10_u32),
                            (t.island_auto_hide_30s, 30_u32),
                            (t.island_auto_hide_60s, 60_u32),
                            (t.island_auto_hide_never, 0_u32),
                        ],
                        s.island_auto_hide_secs,
                        move |secs| hide_send(Command::SetIslandAutoHideSecs(secs)),
                    ),
                ));
        }

        let live_card = island_enabled.then(|| {
            group().child(setting_row_tip(
                t.island_audio_live_title,
                t.island_audio_live_desc,
                t.tip_island_audio_live,
                crate::ui::toggle_switch(
                    t.island_audio_live_title,
                    s.island_audio_live,
                    move |on| audio_live_send(Command::SetIslandAudioLive(on)),
                ),
            ))
        });

        let mut shelf_card = group();
        let shelf_items = island.map(|ctrl| ctrl.shelf_items()).unwrap_or_default();
        let clear_action = if let Some(ctrl) = island
            && !shelf_items.is_empty()
        {
            action(t.island_shelf_clear, Kind::Quiet, move || {
                ctrl.clear_shelf()
            })
            .into_element()
        } else {
            view().into_element()
        };
        shelf_card = shelf_card.child(setting_row_tip(
            t.island_shelf_title,
            t.island_shelf_desc,
            t.tip_island_shelf,
            clear_action,
        ));
        if shelf_items.is_empty() {
            shelf_card = shelf_card.child(line()).child(
                view()
                    .px(px(16.))
                    .py(px(12.))
                    .child(caption(t.island_shelf_empty)),
            );
        } else {
            let mut list = view().flex_col().gap(px(8.)).px(px(16.)).py(px(12.));
            for item in shelf_items {
                let item_id = item.id;
                let remove_btn = island.map(|ctrl| {
                    crate::ui::icon_button(t.file_dismiss, crate::ui::CLOSE, move || {
                        ctrl.remove_shelf_item(item_id);
                    })
                    .into_element()
                });
                list = list.child(draggable_file_card(
                    item.paths,
                    CardTone::Adaptive,
                    remove_btn,
                ));
            }
            shelf_card = shelf_card.child(line()).child(list);
        }

        let mut page_col = view()
            .flex_col()
            .gap(px(16.))
            .child(page_header(crate::ui::ISLAND, t.island_title, ""))
            .child(behavior_card);
        if let Some(live) = live_card {
            page_col = page_col.child(live);
        }
        page_col.child(shelf_card)
    }));
    if use_context::<super::sharing::Preferences>().is_some() {
        content.into_element()
    } else {
        page_shell(content).into_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::LanguagePref;
    use std::sync::{Arc, Mutex};

    static COMMANDS: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn IslandSettingsFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            language: LanguagePref::ZhHans,
            ..Default::default()
        });
        app_window()
            .id("island-settings")
            .content(move || page(state, Arc::new(|c| COMMANDS.lock().unwrap().push(c)), None))
    }

    #[test]
    fn island_settings_page_renders_and_dispatches_audio_live_toggle() {
        COMMANDS.lock().unwrap().clear();
        let mut config = EngineConfig::new(windowed_root::<IslandSettingsFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("灵动岛").unwrap();
        app.wait_for("无操作自动收起").unwrap();
        app.wait_for("30 秒").unwrap();
        app.wait_for("音频活跃时自动上岛").unwrap();

        app.press("音频活跃时自动上岛").unwrap();
        let cmds = COMMANDS.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::SetIslandAudioLive(false)))
        );
    }
}
