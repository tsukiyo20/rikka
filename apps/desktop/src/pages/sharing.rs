use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{group, line, page_shell, section_label, segmented, setting_row, toggle_switch},
};
use nsh_core::{
    element::{blocking, desktop::MenuItem},
    prelude::*,
};
use rikka_session::{
    AppIdentity, Command, Edge, EdgeModifier, KeyRemap, RemapKey, ShareConfig, Snapshot,
};

pub(super) fn exchange_hint<'a>(
    t: &'a i18n::Strings,
    paused: bool,
    enabled: bool,
    negotiated: Option<bool>,
    off: &'a str,
    waiting: &'a str,
    active: &'a str,
) -> &'a str {
    match (enabled, paused, negotiated) {
        (false, _, _) => off,
        (_, true, _) => t.paused_all,
        (_, _, None) => t.wait_reconnect,
        (_, _, Some(false)) => waiting,
        (_, _, Some(true)) => active,
    }
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let switch_recording = signal(false);
    let peer_recording: Signal<Option<String>> = signal(None);
    let advanced_open = signal(false);
    let stable_state = computed(move || state.with(super::selectors::sharing));
    page_shell(view().child(dynamic(move || {
        let s = stable_state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let cfg = s.share_config;
        let connected_diags: Vec<_> = s
            .devices
            .iter()
            .filter(|d| d.trusted && matches!(d.state, rikka_session::State::Connected))
            .filter_map(|d| s.diagnostics.get(&d.id))
            .collect();
        let peer_keyboard_off = s.keyboard
            && !s.all_paused
            && !connected_diags.is_empty()
            && connected_diags.iter().any(|d| !d.peer_keyboard);

        let key_dispatch = dispatch.clone();
        let edge_dispatch = dispatch.clone();
        let hz_dispatch = dispatch.clone();

        let corners = dispatch.clone();
        let edge_delay_dispatch = dispatch.clone();
        let edge_mod_dispatch = dispatch.clone();
        let fullscreen = dispatch.clone();
        let sync_lock = dispatch.clone();
        let gestures = dispatch.clone();
        let mute_local_dispatch = dispatch.clone();
        let mut peers = view().flex_col().gap(px(16.));
        let mut peer_count = 0usize;
        for peer in s.devices.iter().filter(|d| d.trusted) {
            peer_count += 1;
            let send = dispatch.clone();
            let receive = dispatch.clone();
            let send_id = peer.id.clone();
            let receive_id = peer.id.clone();
            let lock = dispatch.clone();
            let lock_id = peer.id.clone();
            let game = dispatch.clone();
            let game_id = peer.id.clone();
            let speed = dispatch.clone();
            let clip = dispatch.clone();
            let peer_id = peer.id.clone();
            let clip_id = peer.id.clone();
            let enabled = s.clipboard.contains(&peer.id);
            let diag = s.diagnostics.get(&peer.id);
            let hint = exchange_hint(
                t,
                s.all_paused,
                enabled,
                diag.map(|d| d.clipboard),
                t.clip_hint,
                t.clip_wait,
                t.clip_on,
            );
            let game_enabled = s.game.contains(&peer.id);
            let game_hint = if diag.is_some_and(|d| d.playing) {
                t.playing
            } else if diag.is_some_and(|d| d.game_ready) {
                t.game_ready
            } else if game_enabled && diag.is_some_and(|d| !d.peer_game) {
                t.game_wait
            } else {
                t.game_hint
            };
            let online = matches!(peer.state, rikka_session::State::Connected);
            let current_speed = s.speed.get(&peer.id).copied().unwrap_or(100);
            let audio_send_on = !s.audio_block_send.contains(&peer.id);
            let audio_send_hint = if !s.audio_capture_supported {
                t.audio_local_unsupported
            } else if diag.is_some_and(|d| d.audio_sending) {
                t.audio_sending_active
            } else if audio_send_on {
                t.audio_send_waiting
            } else {
                t.audio_send_desc
            };
            let audio_send_dispatch = dispatch.clone();
            let audio_send_id = peer.id.clone();
            let peer_shortcut_dispatch = dispatch.clone();
            let peer_shortcut_id = peer.id.clone();
            let peer_shortcut_current = s.peer_shortcuts.get(&peer.id).cloned().unwrap_or_default();

            let peer_group = group()
                .child(setting_row(
                    t.send_input,
                    if diag.is_some_and(|d| d.peer_blocks_input) {
                        t.peer_blocked
                    } else {
                        t.send_hint
                    },
                    toggle_switch(t.send_input, !s.block_send.contains(&peer.id), move |v| {
                        send(Command::SetSendInput(send_id.clone(), v))
                    }),
                ))
                .child(line())
                .child(setting_row(
                    t.receive_input,
                    t.receive_hint,
                    toggle_switch(
                        t.receive_input,
                        !s.block_receive.contains(&peer.id),
                        move |v| receive(Command::SetReceiveInput(receive_id.clone(), v)),
                    ),
                ))
                .child(line())
                .child(setting_row(
                    t.remote_lock,
                    t.remote_lock_hint,
                    toggle_switch(t.remote_lock, !s.block_lock.contains(&peer.id), move |v| {
                        lock(Command::SetRemoteLock(lock_id.clone(), v))
                    }),
                ))
                .child(line())
                .child(setting_row(
                    t.clip,
                    hint,
                    toggle_switch(t.clip, enabled, move |v| {
                        clip(Command::SetClipboard(clip_id.clone(), v))
                    }),
                ))
                .child(line())
                .child(setting_row(
                    t.game,
                    game_hint,
                    toggle_switch(t.game, s.game.contains(&peer.id), move |v| {
                        game(Command::SetGame(game_id.clone(), v))
                    }),
                ))
                .child(line())
                .child(setting_row(
                    t.speed,
                    format!("{current_speed}%"),
                    crate::ui::choice_menu(
                        t.speed,
                        [
                            ("50%", 50),
                            ("75%", 75),
                            ("90%", 90),
                            ("100%", 100),
                            ("110%", 110),
                            ("125%", 125),
                            ("150%", 150),
                            ("175%", 175),
                            ("200%", 200),
                        ],
                        current_speed,
                        move |v| speed(Command::SetSpeed(peer_id.clone(), v)),
                    ),
                ))
                .child(line())
                .child(setting_row(
                    t.audio_send_title,
                    audio_send_hint,
                    toggle_switch(t.audio_send_title, audio_send_on, move |v| {
                        audio_send_dispatch(Command::SetAudioAllowSend(audio_send_id.clone(), v))
                    }),
                ))
                .child(line())
                .child(setting_row(
                    t.peer_shortcut_title,
                    t.peer_shortcut_desc,
                    crate::pages::files::shortcut_recorder_slot(
                        peer_recording,
                        peer.id.clone(),
                        peer_shortcut_current,
                        s.os == "macos",
                        t.peer_shortcut_title,
                        t,
                        move |combo| {
                            peer_shortcut_dispatch(Command::SetPeerShortcut(
                                peer_shortcut_id.clone(),
                                combo,
                            ))
                        },
                    ),
                ));
            peers = peers.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(crate::ui::dot(online))
                            .child(section_label_owned(peer.name.clone()))
                            .child(crate::ui::caption(if online {
                                t.dev_status_connected
                            } else {
                                t.dev_status_offline
                            })),
                    )
                    .child(peer_group),
            );
        }
        if peer_count == 0 {
            let pair = open_devices.clone();
            peers = peers.child(
                group().child(
                    view()
                        .py(px(14.))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(crate::ui::caption(t.island_no_peers))
                        .child(crate::ui::action(
                            t.ws_go_pair,
                            crate::ui::Kind::Primary,
                            pair,
                        )),
                ),
            );
        }
        let pause = dispatch.clone();
        let paused = s.all_paused;
        let label = if paused { t.resume_all } else { t.pause_all };
        let pause_card = group().child(setting_row(
            if paused { t.paused_all } else { t.nav_sharing },
            t.paused_hint,
            crate::ui::action(label, crate::ui::Kind::Quiet, move || {
                pause(Command::SetAllPaused(!paused))
            }),
        ));

        let input = group().child(setting_row(
            t.sharing_kb_title,
            if peer_keyboard_off {
                t.peer_keyboard_off
            } else {
                t.keyboard_hint
            },
            toggle_switch(t.sharing_kb_title, s.keyboard, move |v| {
                key_dispatch(Command::SetKeyboard(v))
            }),
        ));
        let input = if s.can_map_mac {
            let map = dispatch.clone();
            input.child(line()).child(setting_row(
                t.mac_shortcuts_title,
                t.mac_shortcuts_desc,
                toggle_switch(t.mac_shortcuts_title, s.mac_shortcuts, move |v| {
                    map(Command::SetMacShortcuts(v))
                }),
            ))
        } else {
            input
        };

        let switch_send = dispatch.clone();
        let locate_toggle_send = dispatch.clone();
        let locate_shortcut_send = dispatch.clone();
        let is_mac = s.os == "macos";
        let mut input = input
            .child(line())
            .child(crate::ui::setting_row_tip(
                t.switch_shortcut_title,
                t.switch_shortcut_desc,
                t.tip_switch_shortcut,
                crate::pages::files::shortcut_recorder_with(
                    switch_recording,
                    s.switch_shortcut.clone(),
                    is_mac,
                    t.switch_shortcut_title,
                    t,
                    move |combo| switch_send(Command::SetSwitchShortcut(combo)),
                ),
            ))
            .child(line())
            .child(setting_row(
                t.locate_cursor_title,
                t.locate_cursor_desc,
                toggle_switch(t.locate_cursor_title, s.locate_cursor, move |v| {
                    locate_toggle_send(Command::SetLocateCursor(v))
                }),
            ));
        if s.locate_cursor {
            input = input.child(line()).child(setting_row(
                t.locate_cursor_shortcut_title,
                t.locate_cursor_shortcut_desc,
                crate::pages::files::shortcut_recorder_slot(
                    peer_recording,
                    "locate-cursor-shortcut".into(),
                    s.locate_cursor_shortcut.clone(),
                    is_mac,
                    t.locate_cursor_shortcut_title,
                    t,
                    move |combo| locate_shortcut_send(Command::SetLocateCursorShortcut(combo)),
                ),
            ));
        }

        let mut behavior = group()
            .child(setting_row(
                t.corners,
                t.corners_hint,
                toggle_switch(t.corners, s.corners, move |v| {
                    corners(Command::SetCorners(v))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.edge_delay_title,
                t.edge_delay_desc,
                crate::ui::choice_menu(
                    t.edge_delay_title,
                    [
                        (t.edge_delay_instant, Some(0u16)),
                        (t.edge_double_bump, None),
                        ("100 ms", Some(100)),
                        ("200 ms", Some(200)),
                        ("350 ms", Some(350)),
                        ("500 ms", Some(500)),
                    ],
                    s.edge_delay_ms,
                    move |ms| {
                        edge_delay_dispatch(
                            ms.map_or(Command::SetEdgeDoubleBump, Command::SetEdgeDelayMs),
                        )
                    },
                ),
            ))
            .child(line())
            .child(setting_row(
                t.edge_mod_title,
                t.edge_mod_desc,
                crate::ui::choice_menu(
                    t.edge_mod_title,
                    [
                        (t.edge_mod_none, EdgeModifier::None),
                        (
                            if is_mac { "⌃ Control" } else { "Ctrl" },
                            EdgeModifier::Ctrl,
                        ),
                        (if is_mac { "⌥ Option" } else { "Alt" }, EdgeModifier::Alt),
                        (
                            if is_mac { "⇧ Shift" } else { "Shift" },
                            EdgeModifier::Shift,
                        ),
                        (if is_mac { "⌘ Command" } else { "Win" }, EdgeModifier::Meta),
                    ],
                    s.edge_modifier,
                    move |m| edge_mod_dispatch(Command::SetEdgeModifier(m)),
                ),
            ))
            .child(line())
            .child(setting_row(
                t.fullscreen,
                t.fullscreen_hint,
                toggle_switch(t.fullscreen, s.fullscreen, move |v| {
                    fullscreen(Command::SetFullscreen(v))
                }),
            ));
        if s.fullscreen {
            let existing_keys: Vec<String> = s
                .fullscreen_ignored_apps
                .iter()
                .map(|a| a.key().to_owned())
                .collect();
            let add_fs = dispatch.clone();
            behavior = behavior.child(line()).child(setting_row(
                t.fullscreen_allow_title,
                t.fullscreen_allow_desc,
                crate::ui::action(t.fullscreen_allow_add, crate::ui::Kind::Quiet, move || {
                    let send = add_fs.clone();
                    let existing = existing_keys.clone();
                    spawn(async move {
                        let apps = blocking(rikka_session::running_apps)
                            .await
                            .unwrap_or_default();
                        let mut choices = Vec::new();
                        for app in apps {
                            let taken = existing.iter().any(|k| k == app.key());
                            let label = app.label.clone();
                            let send = send.clone();
                            choices.push(
                                MenuItem::new(label)
                                    .on_select(move || {
                                        send(Command::AddFullscreenIgnoredApp(app.clone()));
                                    })
                                    .disabled(taken),
                            );
                        }
                        if choices.is_empty() {
                            choices.push(MenuItem::new(t.auto_none).disabled(true));
                        }
                        crate::ui::open_popup_menu(choices);
                    });
                }),
            ));
            for app in &s.fullscreen_ignored_apps {
                let remove_fs = dispatch.clone();
                let key = app.key().to_owned();
                behavior = behavior.child(line()).child(
                    view()
                        .py(px(10.))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            text(app.label.clone())
                                .size(px(13.))
                                .text_color(crate::theme::ink()),
                        )
                        .child(crate::ui::action(
                            t.fullscreen_allow_remove,
                            crate::ui::Kind::Quiet,
                            move || remove_fs(Command::RemoveFullscreenIgnoredApp(key.clone())),
                        )),
                );
            }
        }
        let behavior = behavior
            .child(line())
            .child(setting_row(
                t.sync_lock_title,
                t.sync_lock_desc,
                toggle_switch(t.sync_lock_title, s.sync_lock, move |v| {
                    sync_lock(Command::SetSyncLock(v))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.gestures_title,
                t.gestures_desc,
                toggle_switch(t.gestures_title, s.forward_gestures, move |v| {
                    gestures(Command::SetForwardGestures(v))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.audio_mute_local_title,
                t.audio_mute_local_desc,
                toggle_switch(t.audio_mute_local_title, s.audio_mute_local, move |v| {
                    mute_local_dispatch(Command::SetAudioMuteLocal(v))
                }),
            ));

        let advanced_section = view()
            .flex_col()
            .gap(px(8.))
            .child(crate::ui::ghost_button(
                t.sharing_section_advanced,
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(section_label(t.sharing_section_advanced))
                    .child(crate::ui::glyph(
                        if advanced_open.get() {
                            crate::ui::CHEVRON_UP
                        } else {
                            crate::ui::CHEVRON_DOWN
                        },
                        13.,
                        crate::theme::muted(),
                    )),
                move || advanced_open.set(!advanced_open.get_untracked()),
            ))
            .child(if !advanced_open.get() {
                view()
            } else {
                view()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        group()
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
                            })),
                    )
                    .child(remap_panel(
                        t,
                        &s.key_remaps,
                        s.os == "macos",
                        dispatch.clone(),
                    ))
            });

        let body = view().flex_col().gap(px(20.)).child(crate::ui::page_header(
            crate::ui::SHARING,
            t.nav_sharing,
            t.sharing_subtitle,
        ));
        body.child(pause_card)
            .child(peers)
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.sharing_section_input))
                    .child(input)
                    .child(behavior)
                    .child(clipboard_card(
                        t,
                        s.clipboard_mode,
                        &s.remote_paste_shortcut,
                        is_mac,
                        peer_recording,
                        &s.clipboard_excluded_apps,
                        dispatch.clone(),
                    )),
            )
            .child(advanced_section)
    })))
}

fn clipboard_card(
    t: &'static i18n::Strings,
    mode: rikka_session::ClipboardMode,
    paste_shortcut: &str,
    is_mac: bool,
    recording_slot: Signal<Option<String>>,
    excluded: &[AppIdentity],
    dispatch: Dispatcher,
) -> View {
    let mode_dispatch = dispatch.clone();
    let shortcut_dispatch = dispatch.clone();
    let existing_keys: Vec<String> = excluded.iter().map(|a| a.key().to_owned()).collect();
    let add_dispatch = dispatch.clone();
    let mut card = group()
        .child(setting_row(
            t.clip_mode_title,
            t.clip_mode_desc,
            segmented(
                &[
                    (t.clip_mode_auto, rikka_session::ClipboardMode::AutoSync),
                    (
                        t.clip_mode_independent,
                        rikka_session::ClipboardMode::LocalFirst,
                    ),
                ],
                mode,
                move |m| mode_dispatch(Command::SetClipboardMode(m)),
            ),
        ))
        .child(line())
        .child(setting_row(
            t.clip_paste_shortcut_title,
            t.clip_paste_shortcut_desc,
            crate::pages::files::shortcut_recorder_slot(
                recording_slot,
                "remote-paste-shortcut".into(),
                paste_shortcut.to_owned(),
                is_mac,
                t.clip_paste_shortcut_title,
                t,
                move |combo| shortcut_dispatch(Command::SetRemotePasteShortcut(combo)),
            ),
        ))
        .child(line())
        .child(setting_row(
            t.clip_exclude_title,
            t.clip_exclude_desc,
            crate::ui::action(t.clip_exclude_add, crate::ui::Kind::Quiet, move || {
                let send = add_dispatch.clone();
                let existing = existing_keys.clone();
                spawn(async move {
                    let apps = blocking(rikka_session::running_apps)
                        .await
                        .unwrap_or_default();
                    let mut choices = Vec::new();
                    for app in apps {
                        let taken = existing.iter().any(|k| k == app.key());
                        let label = app.label.clone();
                        let send = send.clone();
                        choices.push(
                            MenuItem::new(label)
                                .on_select(move || {
                                    send(Command::AddClipboardExcludedApp(app.clone()));
                                })
                                .disabled(taken),
                        );
                    }
                    if choices.is_empty() {
                        choices.push(MenuItem::new(t.auto_none).disabled(true));
                    }
                    crate::ui::open_popup_menu(choices);
                });
            }),
        ));
    for app in excluded {
        let remove_dispatch = dispatch.clone();
        let key = app.key().to_owned();
        card = card.child(line()).child(
            view()
                .py(px(10.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    text(app.label.clone())
                        .size(px(13.))
                        .text_color(crate::theme::ink()),
                )
                .child(crate::ui::action(
                    t.clip_exclude_remove,
                    crate::ui::Kind::Quiet,
                    move || remove_dispatch(Command::RemoveClipboardExcludedApp(key.clone())),
                )),
        );
    }
    card
}

fn remap_key_label(key: RemapKey, mac: bool) -> &'static str {
    match key {
        RemapKey::Ctrl => {
            if mac {
                "⌃ Control"
            } else {
                "Ctrl"
            }
        }
        RemapKey::Alt => {
            if mac {
                "⌥ Option"
            } else {
                "Alt"
            }
        }
        RemapKey::Meta => {
            if mac {
                "⌘ Command"
            } else {
                "Win"
            }
        }
        RemapKey::Shift => {
            if mac {
                "⇧ Shift"
            } else {
                "Shift"
            }
        }
        RemapKey::CapsLock => "Caps Lock",
        RemapKey::Escape => "Esc",
    }
}

fn remap_panel(
    t: &'static i18n::Strings,
    rules: &[KeyRemap],
    mac: bool,
    dispatch: Dispatcher,
) -> View {
    let choices: [(&'static str, RemapKey); 6] = std::array::from_fn(|i| {
        let k = RemapKey::ALL[i];
        (remap_key_label(k, mac), k)
    });
    let add_dispatch = dispatch.clone();
    let existing = rules.to_vec();
    let reset_dispatch = dispatch.clone();
    let mut header_actions = view().flex_row().items_center().gap(px(8.));
    if !rules.is_empty() {
        header_actions = header_actions.child(crate::ui::action(
            t.remap_reset,
            crate::ui::Kind::Quiet,
            move || reset_dispatch(Command::SetKeyRemaps(Vec::new())),
        ));
    }
    if rules.len() < RemapKey::ALL.len() {
        header_actions = header_actions.child(crate::ui::action(
            t.remap_add,
            crate::ui::Kind::Quiet,
            move || {
                let mut next = existing.clone();
                if let Some(&from) = RemapKey::ALL
                    .iter()
                    .find(|&&k| !next.iter().any(|r| r.from == k))
                {
                    let to = if from == RemapKey::CapsLock {
                        RemapKey::Escape
                    } else {
                        RemapKey::Ctrl
                    };
                    let to = if to == from { RemapKey::Meta } else { to };
                    next.push(KeyRemap { from, to });
                    add_dispatch(Command::SetKeyRemaps(next));
                }
            },
        ));
    }

    let mut card = group().child(setting_row(t.remap_title, t.remap_desc, header_actions));
    for (idx, &rule) in rules.iter().enumerate() {
        let from_rules = rules.to_vec();
        let from_dispatch = dispatch.clone();
        let to_rules = rules.to_vec();
        let to_dispatch = dispatch.clone();
        let del_rules = rules.to_vec();
        let del_dispatch = dispatch.clone();
        card = card.child(line()).child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .py(px(10.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(crate::ui::choice_menu(
                            t.remap_from,
                            choices,
                            rule.from,
                            move |new_from| {
                                let mut next = from_rules.clone();
                                if let Some(slot) = next.get_mut(idx) {
                                    slot.from = new_from;
                                    from_dispatch(Command::SetKeyRemaps(next));
                                }
                            },
                        ))
                        .child(crate::ui::glyph(
                            crate::ui::ARROW_RIGHT,
                            13.,
                            crate::theme::muted(),
                        ))
                        .child(crate::ui::choice_menu(
                            t.remap_to,
                            choices,
                            rule.to,
                            move |new_to| {
                                let mut next = to_rules.clone();
                                if let Some(slot) = next.get_mut(idx) {
                                    slot.to = new_to;
                                    to_dispatch(Command::SetKeyRemaps(next));
                                }
                            },
                        )),
                )
                .child(crate::ui::action(
                    t.remap_remove,
                    crate::ui::Kind::Quiet,
                    move || {
                        let mut next = del_rules.clone();
                        if idx < next.len() {
                            next.remove(idx);
                            del_dispatch(Command::SetKeyRemaps(next));
                        }
                    },
                )),
        );
    }
    card
}

fn section_label_owned(label: String) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(crate::theme::muted())
        .text_size(px(12.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::{LanguagePref, ShareState};
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    fn connected_snapshot() -> Snapshot {
        Snapshot {
            name: "PC".into(),
            os: "windows".into(),
            devices: vec![rikka_session::Device {
                jitter_ms: 0,
                effective_hz: 0,
                rtt_ms: None,
                sharing: false,
                controlling: false,
                id: "0123456789".into(),
                name: "Office".into(),
                os: "macos".into(),
                app_version: None,
                edge: rikka_session::Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![],
                trusted: true,
                state: rikka_session::State::Connected,
            }],
            ready: true,
            language: LanguagePref::ZhHans,
            share_enabled: true,
            share_config: ShareConfig {
                edge: Edge::Right,
                hz: 500,
            },
            share_state: ShareState::Active("0123456789".into()),
            ..Snapshot::default()
        }
    }

    #[test]
    fn exchange_hints_distinguish_pause_offline_and_peer_consent() {
        use i18n::Lang::*;
        for lang in [En, ZhHans, ZhHant, Ja, Ko] {
            let t = i18n::strings(lang);
            let hint = |paused, local, remote| {
                exchange_hint(
                    t,
                    paused,
                    local,
                    remote,
                    t.clip_hint,
                    t.clip_wait,
                    t.clip_on,
                )
            };
            assert_eq!(hint(false, false, Some(true)), t.clip_hint);
            assert_eq!(hint(true, true, Some(true)), t.paused_all);
            assert_eq!(hint(false, true, None), t.wait_reconnect);
            assert_eq!(hint(false, true, Some(false)), t.clip_wait);
            assert_ne!(t.wait_reconnect, t.clip_wait);
            assert_eq!(hint(false, true, Some(true)), t.clip_on);
        }
    }

    #[test]
    fn mapping_requires_a_connected_trusted_mac_destination() {
        let mut s = connected_snapshot();
        let mut d = s.devices.remove(0);
        assert!(!s.mac_shortcuts);
        assert!(s.can_map_mac(&d));
        d.state = rikka_session::State::Offline;
        assert!(!s.can_map_mac(&d));
        d.state = rikka_session::State::Connected;
        d.trusted = false;
        assert!(!s.can_map_mac(&d));
        d.trusted = true;
        d.os = "windows".into();
        assert!(!s.can_map_mac(&d));
        s.os = "macos".into();
        assert!(s.can_map_mac(&d));
        d.os = "macos".into();
        assert!(!s.can_map_mac(&d));
    }

    #[component]
    fn SharingFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(connected_snapshot());
        let dispatch: Dispatcher = Arc::new(|cmd| {
            if let Some(log) = RECORDED.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        app_window()
            .id("main")
            .content(move || page(state, dispatch.clone(), || {}))
    }

    #[test]
    fn sharing_controls_dispatch_commands() {
        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<SharingFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("暂停全部共享").unwrap();
        app.press("暂停全部共享").unwrap();
        app.press("键盘跟随鼠标").unwrap();
        app.press("Mac 键盘自动映射").unwrap();
        app.press("高级输入设置").unwrap();
        app.wait_for("左侧").unwrap();
        app.press("左侧").unwrap();
        app.press("500 Hz").unwrap();
        app.choose_menu_item("1000 Hz").unwrap();

        app.press("立即跨屏").unwrap();
        app.choose_menu_item("双次碰边").unwrap();
        app.press("保护屏幕四角").unwrap();
        app.press("全屏时锁定鼠标").unwrap();
        app.press("自动同步锁屏").unwrap();
        app.press("允许远程锁屏").unwrap();
        app.press("控制对方电脑").unwrap();
        app.press("允许对方控制本机").unwrap();
        app.press("共享剪贴板").unwrap();
        app.press("游戏模式（Beta）").unwrap();
        app.press("100%").unwrap();
        app.choose_menu_item("125%").unwrap();
        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAllPaused(true),
                Command::SetKeyboard(false),
                Command::SetMacShortcuts(true),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Left,
                    hz: 500
                }),
                Command::SetShareConfig(ShareConfig {
                    edge: Edge::Right,
                    hz: 1000
                }),
                Command::SetEdgeDoubleBump,
                Command::SetCorners(false),
                Command::SetFullscreen(true),
                Command::SetSyncLock(true),
                Command::SetRemoteLock(_, false),
                Command::SetSendInput(_, false),
                Command::SetReceiveInput(_, false),
                Command::SetClipboard(_, true),
                Command::SetGame(_, true),
                Command::SetSpeed(_, 125),
            ]
        ));
    }

    #[test]
    fn audio_controls_dispatch_receive_send_volume_and_mute() {
        static AUDIO_RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

        #[component]
        fn AudioSharingFixture() -> impl IntoElement {
            let log = AUDIO_RECORDED.get_or_init(|| Mutex::new(Vec::new()));
            log.lock().unwrap().clear();
            let mut options = rikka_session::Options::default();
            options.audio_receive.insert("peer-pc".into());
            options.audio_volume.insert("peer-pc".into(), 100);
            let mut diagnostics = std::collections::BTreeMap::new();
            diagnostics.insert(
                "peer-pc".into(),
                rikka_session::Diagnostics {
                    peer_audio_allow: true,
                    peer_audio_supported: true,
                    audio_receiving: true,
                    ..Default::default()
                },
            );
            let state = signal(Snapshot {
                ready: true,
                language: LanguagePref::ZhHans,
                audio_capture_supported: true,
                options,
                diagnostics,
                devices: vec![rikka_session::Device {
                    id: "peer-pc".into(),
                    name: "GamingPC".into(),
                    os: "windows".into(),
                    app_version: None,
                    state: rikka_session::State::Connected,
                    trusted: true,
                    edge: Edge::Right,
                    pos: None,
                    hidden: false,
                    displays: vec![],
                    sharing: false,
                    controlling: false,
                    rtt_ms: None,
                    jitter_ms: 0,
                    effective_hz: 0,
                }],
                ..Default::default()
            });
            let dispatch: Dispatcher = Arc::new(|cmd| {
                AUDIO_RECORDED.get().unwrap().lock().unwrap().push(cmd);
            });
            page(state, dispatch, || {})
        }

        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<AudioSharingFixture>())).unwrap();
        app.wait_for("允许向此设备发送本机音频").unwrap();
        app.press("转发时自动静音本机扬声器").unwrap();
        app.press("允许向此设备发送本机音频").unwrap();
        let commands = AUDIO_RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAudioMuteLocal(false),
                Command::SetAudioAllowSend(p3, false),
            ] if p3 == "peer-pc"
        ));
    }
}
