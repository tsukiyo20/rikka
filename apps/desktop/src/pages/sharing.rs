use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{group, line, page_shell, section_label, segmented, setting_row, toggle_switch},
};
use nsh_core::prelude::*;
use rikka_session::{
    AudioMode, Command, Edge, KeyRemap, RemapKey, ShareConfig, ShareState, Snapshot,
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

pub fn page(state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
    let switch_recording = signal(false);
    let kvm_recording = signal(false);
    let stable_state = computed(move || state.with(Snapshot::without_live_telemetry));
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
        let peer_share_paused = s.share_enabled
            && !s.options.all_paused
            && !connected_diags.is_empty()
            && connected_diags.iter().all(|d| !d.peer_willing);
        let peer_keyboard_off = s.keyboard
            && !s.options.all_paused
            && !connected_diags.is_empty()
            && connected_diags.iter().any(|d| !d.peer_keyboard);
        let status_text = if s.options.all_paused {
            t.paused_all.to_owned()
        } else if peer_share_paused {
            t.peer_share_paused.to_owned()
        } else {
            match &s.share_state {
                ShareState::Active(_) => t.share_status_active.to_owned(),
                ShareState::Idle => t.share_status_idle.to_owned(),
                ShareState::Paused => t.share_status_paused.to_owned(),
                ShareState::Unavailable(stage) => t.input_issue(stage).to_owned(),
            }
        };

        let toggle_dispatch = dispatch.clone();
        let key_dispatch = dispatch.clone();
        let edge_dispatch = dispatch.clone();
        let hz_dispatch = dispatch.clone();

        let corners = dispatch.clone();
        let fullscreen = dispatch.clone();
        let sync_lock = dispatch.clone();
        let gestures = dispatch.clone();
        let audio_mode_dispatch = dispatch.clone();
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
            let enabled = s.options.clipboard.contains(&peer.id);
            let diag = s.diagnostics.get(&peer.id);
            let hint = exchange_hint(
                t,
                s.options.all_paused,
                enabled,
                diag.map(|d| d.clipboard),
                t.clip_hint,
                t.clip_wait,
                t.clip_on,
            );
            let game_enabled = s.options.game.contains(&peer.id);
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
            let current_speed = s.options.speed.get(&peer.id).copied().unwrap_or(100);
            let audio_recv_on = s.options.audio_receive.contains(&peer.id);
            let audio_send_on = !s.options.audio_block_send.contains(&peer.id);
            let audio_vol = s.options.audio_volume.get(&peer.id).copied().unwrap_or(100);
            let audio_muted = s.options.audio_muted.contains(&peer.id);
            let audio_recv_hint = if diag.is_some_and(|d| d.audio_receiving) {
                t.audio_receiving_active
            } else if audio_recv_on && diag.is_some_and(|d| d.audio_sending) {
                t.audio_loopback_hint
            } else if audio_recv_on && diag.is_some_and(|d| !d.peer_audio_supported) {
                t.audio_peer_unsupported
            } else if audio_recv_on && diag.is_some_and(|d| !d.peer_audio_allow) {
                t.audio_wait_peer
            } else {
                t.audio_receive_desc
            };
            let audio_send_hint = if !s.audio_capture_supported {
                t.audio_local_unsupported
            } else if diag.is_some_and(|d| d.audio_sending) {
                t.audio_sending_active
            } else if audio_send_on && diag.is_some_and(|d| !d.peer_audio_want) {
                t.audio_send_waiting
            } else {
                t.audio_send_desc
            };
            let audio_recv_send = dispatch.clone();
            let audio_recv_id = peer.id.clone();
            let audio_send_dispatch = dispatch.clone();
            let audio_send_id = peer.id.clone();
            let audio_vol_dispatch = dispatch.clone();
            let audio_vol_id = peer.id.clone();
            let audio_mute_dispatch = dispatch.clone();
            let audio_mute_id = peer.id.clone();

            let mut peer_group = group()
                .child(setting_row(
                    t.send_input,
                    if diag.is_some_and(|d| d.peer_blocks_input) {
                        t.peer_blocked
                    } else {
                        t.send_hint
                    },
                    toggle_switch(
                        t.send_input,
                        !s.options.block_send.contains(&peer.id),
                        move |v| send(Command::SetSendInput(send_id.clone(), v)),
                    ),
                ))
                .child(line())
                .child(setting_row(
                    t.receive_input,
                    t.receive_hint,
                    toggle_switch(
                        t.receive_input,
                        !s.options.block_receive.contains(&peer.id),
                        move |v| receive(Command::SetReceiveInput(receive_id.clone(), v)),
                    ),
                ))
                .child(line())
                .child(setting_row(
                    t.remote_lock,
                    t.remote_lock_hint,
                    toggle_switch(
                        t.remote_lock,
                        !s.options.block_lock.contains(&peer.id),
                        move |v| lock(Command::SetRemoteLock(lock_id.clone(), v)),
                    ),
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
                    toggle_switch(t.game, s.options.game.contains(&peer.id), move |v| {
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
                    t.audio_receive_title,
                    audio_recv_hint,
                    toggle_switch(t.audio_receive_title, audio_recv_on, move |v| {
                        audio_recv_send(Command::SetAudioReceive(audio_recv_id.clone(), v))
                    }),
                ));
            if audio_recv_on {
                let vol_clamped = audio_vol.min(100);
                peer_group = peer_group.child(line()).child(setting_row(
                    t.audio_volume_title,
                    format!("{vol_clamped}%"),
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(crate::ui::volume_slider(
                            t.audio_volume_title,
                            vol_clamped,
                            move |v| {
                                audio_vol_dispatch(Command::SetAudioVolume(audio_vol_id.clone(), v))
                            },
                        ))
                        .child(crate::ui::action(
                            if audio_muted {
                                t.audio_unmute
                            } else {
                                t.audio_mute
                            },
                            crate::ui::Kind::Quiet,
                            move || {
                                audio_mute_dispatch(Command::SetAudioMuted(
                                    audio_mute_id.clone(),
                                    !audio_muted,
                                ))
                            },
                        )),
                ));
            }
            peer_group = peer_group.child(line()).child(setting_row(
                t.audio_send_title,
                audio_send_hint,
                toggle_switch(t.audio_send_title, audio_send_on, move |v| {
                    audio_send_dispatch(Command::SetAudioAllowSend(audio_send_id.clone(), v))
                }),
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
            peers = peers.child(
                group().child(
                    view()
                        .py(px(14.))
                        .child(crate::ui::caption(t.island_no_peers)),
                ),
            );
        }
        let pause = dispatch.clone();
        let paused = s.options.all_paused;
        let label = if paused { t.resume_all } else { t.pause_all };
        let input = group()
            .child(setting_row(
                if paused { t.paused_all } else { t.nav_sharing },
                t.paused_hint,
                crate::ui::action(label, crate::ui::Kind::Quiet, move || {
                    pause(Command::SetAllPaused(!paused))
                }),
            ))
            .child(line())
            .child(setting_row(
                t.sharing_mouse_title,
                status_text,
                toggle_switch(t.sharing_mouse_title, s.share_enabled, move |enabled| {
                    toggle_dispatch(Command::SetShareEnabled(enabled))
                }),
            ))
            .child(line())
            .child(setting_row(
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
        let input = if s.devices.iter().any(|d| s.can_map_mac(d)) {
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
        let kvm_shortcut_send = dispatch.clone();
        let kvm_relay_send = dispatch.clone();
        let input = input
            .child(line())
            .child(setting_row(
                t.switch_shortcut_title,
                t.switch_shortcut_desc,
                crate::pages::files::shortcut_recorder_with(
                    switch_recording,
                    s.options.switch_shortcut.clone(),
                    s.os == "macos",
                    t.switch_shortcut_title,
                    t,
                    move |combo| switch_send(Command::SetSwitchShortcut(combo)),
                ),
            ))
            .child(line())
            .child(setting_row(
                t.kvm_shortcut_title,
                t.kvm_shortcut_desc,
                crate::pages::files::shortcut_recorder_with(
                    kvm_recording,
                    s.options.kvm_shortcut.clone(),
                    s.os == "macos",
                    t.kvm_shortcut_title,
                    t,
                    move |combo| kvm_shortcut_send(Command::SetKvmShortcut(combo)),
                ),
            ))
            .child(line())
            .child(setting_row(
                t.kvm_auto_relay_title,
                t.kvm_auto_relay_desc,
                toggle_switch(t.kvm_auto_relay_title, s.options.kvm_auto_relay, move |v| {
                    kvm_relay_send(Command::SetKvmAutoRelay(v))
                }),
            ));

        let mut body = view().flex_col().gap(px(20.)).child(crate::ui::page_header(
            crate::ui::SHARING,
            t.nav_sharing,
            t.sharing_subtitle,
        ));
        if let Some(err) = &s.audio_error {
            body = body.child(
                crate::theme::sheet()
                    .w_full()
                    .px(px(14.))
                    .py(px(10.))
                    .child(
                        text(format!("{}: {err}", t.audio_error_prefix))
                            .text_size(px(12.5))
                            .text_color(crate::theme::ink()),
                    ),
            );
        }
        body.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.sharing_section_input))
                .child(
                    input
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
                        })),
                )
                .child(
                    group()
                        .child(setting_row(
                            t.corners,
                            t.corners_hint,
                            toggle_switch(t.corners, s.options.corners, move |v| {
                                corners(Command::SetCorners(v))
                            }),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.fullscreen,
                            t.fullscreen_hint,
                            toggle_switch(t.fullscreen, s.options.fullscreen, move |v| {
                                fullscreen(Command::SetFullscreen(v))
                            }),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.sync_lock_title,
                            t.sync_lock_desc,
                            toggle_switch(t.sync_lock_title, s.options.sync_lock, move |v| {
                                sync_lock(Command::SetSyncLock(v))
                            }),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.gestures_title,
                            t.gestures_desc,
                            toggle_switch(t.gestures_title, s.options.forward_gestures, move |v| {
                                gestures(Command::SetForwardGestures(v))
                            }),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.audio_mode_title,
                            t.audio_mode_desc,
                            segmented(
                                &[
                                    (t.audio_mode_opus, AudioMode::Opus),
                                    (t.audio_mode_pcm, AudioMode::LosslessPcm),
                                ],
                                s.options.audio_mode,
                                move |mode| audio_mode_dispatch(Command::SetAudioMode(mode)),
                            ),
                        ))
                        .child(line())
                        .child(setting_row(
                            t.audio_mute_local_title,
                            t.audio_mute_local_desc,
                            {
                                let mute_local_dispatch = dispatch.clone();
                                toggle_switch(
                                    t.audio_mute_local_title,
                                    s.options.audio_mute_local,
                                    move |v| mute_local_dispatch(Command::SetAudioMuteLocal(v)),
                                )
                            },
                        )),
                )
                .child(remap_panel(
                    t,
                    &s.options.key_remaps,
                    s.os == "macos",
                    dispatch.clone(),
                )),
        )
        .child(peers)
    })))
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
    use rikka_session::LanguagePref;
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
        app.wait_for("共享鼠标").unwrap();
        app.press("暂停全部共享").unwrap();
        app.press("共享鼠标").unwrap();
        app.press("键盘跟随鼠标").unwrap();
        app.press("Mac 键盘自动映射").unwrap();
        app.press("左侧").unwrap();
        app.press("500 Hz").unwrap();
        app.choose_menu_item("1000 Hz").unwrap();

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
                Command::SetShareEnabled(false),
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
            page(state, dispatch)
        }

        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<AudioSharingFixture>())).unwrap();
        app.wait_for("接收此设备的音频").unwrap();
        app.press("PCM 无损").unwrap();
        app.press("接收此设备的音频").unwrap();
        app.press("静音").unwrap();
        app.press("允许向此设备发送本机音频").unwrap();
        let commands = AUDIO_RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAudioMode(AudioMode::LosslessPcm),
                Command::SetAudioReceive(p1, false),
                Command::SetAudioMuted(p2, true),
                Command::SetAudioAllowSend(p3, false),
            ] if p1 == "peer-pc" && p2 == "peer-pc" && p3 == "peer-pc"
        ));
    }
}
