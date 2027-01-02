//! Per-device LAN Audio Output routing card in Workspace.
//!
//! Each online computer independently chooses where its sound plays (its own
//! speakers/headphones or any other online computer). Max 1-hop routing makes
//! loopback structurally impossible while supporting both single-headphone and
//! multi-headphone desk setups (e.g. `C -> A` and `D -> B` simultaneously).
use crate::{
    i18n::Strings,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, choice_menu, dot, line, menu_picker, volume_slider},
};
use nsh_core::{element::desktop::MenuItem, prelude::*};
use rikka_session::{AudioMode, Command, Snapshot, State};

pub(super) fn card(
    s: &Snapshot,
    t: &'static Strings,
    expanded: Signal<bool>,
    dispatch: Dispatcher,
) -> Option<View> {
    if s.options.all_paused {
        return None;
    }
    let online: Vec<_> = s
        .devices
        .iter()
        .filter(|d| d.trusted && d.state == State::Connected)
        .collect();
    if online.is_empty() {
        return None;
    }

    let online_ids: Vec<String> = online.iter().map(|d| d.id.clone()).collect();
    let local_id = s.local_id.clone();
    let local_name = if s.name.is_empty() {
        t.audio_ws_this_device.to_owned()
    } else {
        s.name.clone()
    };

    // Helper to resolve a device ID to its display name in the target picker.
    let target_label = |target: Option<&str>, source_id: &str| -> String {
        match target {
            None => {
                if source_id == local_id {
                    t.audio_ws_this_device.to_owned()
                } else {
                    online
                        .iter()
                        .find(|p| p.id == source_id)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| t.audio_ws_this_device.to_owned())
                }
            }
            Some(dst) if dst == local_id => t.audio_ws_this_device.to_owned(),
            Some(dst) => online
                .iter()
                .find(|p| p.id == dst)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| t.audio_ws_this_device.to_owned()),
        }
    };

    let any_routing = s.options.audio_routes.iter().any(|(src, dst)| {
        (src == &local_id || online_ids.contains(src))
            && (dst == &local_id || online_ids.contains(dst))
    });
    if !expanded.get()
        && s.audio_error.is_none()
        && online.len() == 1
        && s.options.audio_routes.len() == 1
    {
        let peer = online[0];
        if s.options.audio_routes.get(&peer.id) == Some(&local_id)
            && let Some(diag) = s.diagnostics.get(&peer.id)
            && diag.peer_audio_supported
            && diag.peer_audio_allow
        {
            let muted = s.options.audio_muted.contains(&peer.id);
            let vol = s
                .options
                .audio_volume
                .get(&peer.id)
                .copied()
                .unwrap_or(100)
                .min(100);
            let (volume, mute) = (peer.id.clone(), peer.id.clone());
            let send = dispatch.clone();
            let reset = dispatch.clone();
            let title = format!("{} → {}", peer.name, local_name);
            return Some(
                theme::sheet()
                    .w_full()
                    .px(px(14.))
                    .py(px(12.))
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(9.))
                    .child(crate::ui::audio_button(
                        if muted { t.audio_unmute } else { t.audio_mute },
                        muted,
                        move || dispatch(Command::SetAudioMuted(mute.clone(), !muted)),
                    ))
                    .child(
                        view()
                            .flex_col()
                            .flex_1()
                            .min_w(px(96.))
                            .child(
                                text(title)
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(theme::ink()),
                            )
                            .child(caption(if muted {
                                t.ws_muted
                            } else if diag.audio_receiving {
                                t.ws_playing
                            } else {
                                t.ws_audio_idle
                            })),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(volume_slider(t.audio_volume_title, vol, move |v| {
                                send(Command::SetAudioVolume(volume.clone(), v))
                            }))
                            .child(view().w(px(36.)).child(caption(format!("{vol}%")))),
                    )
                    .child(crate::ui::route_button(
                        t.audio_reset_all,
                        crate::ui::RESET,
                        move || reset(Command::SetAudioSink(None)),
                    ))
                    .child(crate::ui::route_button(
                        t.audio_per_device,
                        crate::ui::SLIDERS,
                        move || expanded.set(true),
                    )),
            );
        }
    }
    let show_rows = any_routing || expanded.get();

    let mut header_right = view().flex_row().items_center().gap(px(8.));
    if any_routing {
        let mode_dispatch = dispatch.clone();
        let reset_dispatch = dispatch.clone();
        header_right = header_right
            .child(choice_menu(
                t.audio_mode_title,
                [
                    (t.audio_mode_opus, AudioMode::Opus),
                    (t.audio_mode_pcm, AudioMode::LosslessPcm),
                ],
                s.options.audio_mode,
                move |mode| mode_dispatch(Command::SetAudioMode(mode)),
            ))
            .child(action(t.audio_reset_all, Kind::Quiet, move || {
                reset_dispatch(Command::SetAudioSink(None));
            }));
    } else {
        let all_here_dispatch = dispatch.clone();
        let sink_id = local_id.clone();
        header_right = header_right
            .child(action(t.audio_all_here, Kind::Quiet, move || {
                all_here_dispatch(Command::SetAudioSink(Some(sink_id.clone())));
            }))
            .child(action(
                if expanded.get() {
                    t.ws_done
                } else {
                    t.audio_per_device
                },
                Kind::Quiet,
                move || expanded.set(!expanded.get_untracked()),
            ));
    }

    if any_routing && expanded.get() && online.len() == 1 {
        header_right =
            header_right.child(action(t.ws_done, Kind::Quiet, move || expanded.set(false)));
    }
    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(super::control_mark(crate::ui::VOLUME))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .gap(px(2.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            text(t.audio_hub_title)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink())
                                .text_size(px(13.5)),
                        )
                        .child(crate::ui::info_tip(t.tip_audio_hub)),
                )
                .child(if !any_routing && !show_rows {
                    view().child(caption(t.ws_speakers))
                } else {
                    view()
                }),
        )
        .child(header_right);

    let mut card = theme::sheet()
        .w_full()
        .px(px(14.))
        .py(px(12.))
        .flex_col()
        .gap(px(10.))
        .child(header);

    if !show_rows {
        if let Some(err) = &s.audio_error {
            card = card
                .child(line())
                .child(caption(format!("{}: {err}", t.audio_error_prefix)));
        }
        return Some(card);
    }

    // Collect all online target choices: (id, label).
    let mut all_devices: Vec<(String, String)> = Vec::with_capacity(online.len() + 1);
    all_devices.push((local_id.clone(), t.audio_ws_this_device.to_owned()));
    for peer in &online {
        all_devices.push((peer.id.clone(), peer.name.clone()));
    }

    // Row 1: Local computer's audio output route.
    let local_target = s
        .options
        .audio_routes
        .get(&local_id)
        .filter(|dst| online_ids.contains(dst))
        .cloned();
    let local_current = target_label(local_target.as_deref(), &local_id);
    let local_picker = {
        let choices = all_devices.clone();
        let src = local_id.clone();
        let cur = local_target.clone();
        let tx = dispatch.clone();
        menu_picker(
            format!("{}: {}", t.audio_hub_title, t.audio_ws_this_device),
            local_current,
            move || {
                let menu = choices
                    .iter()
                    .map(|(dst_id, dst_label)| {
                        let is_local = *dst_id == src;
                        let selected = if is_local {
                            cur.is_none()
                        } else {
                            cur.as_deref() == Some(dst_id.as_str())
                        };
                        let next_target = if is_local { None } else { Some(dst_id.clone()) };
                        let source = src.clone();
                        let send = tx.clone();
                        MenuItem::new(dst_label.clone())
                            .checked(selected)
                            .on_select(move || {
                                send(Command::SetAudioRoute {
                                    source: source.clone(),
                                    target: next_target.clone(),
                                })
                            })
                    })
                    .collect();
                crate::ui::open_popup_menu(menu);
            },
        )
    };
    let mut local_left = view()
        .flex_1()
        .min_w(px(100.))
        .flex_col()
        .gap(px(2.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(dot(local_target.is_some()))
                .child(
                    text(if local_name == t.audio_ws_this_device {
                        local_name.clone()
                    } else {
                        format!("{local_name} ({})", t.audio_ws_this_device)
                    })
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .truncate(),
                ),
        );
    if local_target.is_some() && !s.audio_capture_supported {
        local_left = local_left.child(caption(t.audio_local_unsupported));
    }
    card = card.child(line()).child(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(local_left)
            .child(caption("→"))
            .child(local_picker),
    );

    // Rows 2..N: Each online peer's audio output route (+ volume/mute when routed here).
    for peer in &online {
        let diag = s.diagnostics.get(&peer.id).cloned().unwrap_or_default();
        let peer_target = s
            .options
            .audio_routes
            .get(&peer.id)
            .filter(|dst| *dst == &local_id || online_ids.contains(dst))
            .cloned();
        let routed_to_local = peer_target.as_deref() == Some(local_id.as_str());
        let peer_current = target_label(peer_target.as_deref(), &peer.id);

        let peer_picker = {
            let choices = all_devices.clone();
            let src = peer.id.clone();
            let cur = peer_target.clone();
            let tx = dispatch.clone();
            menu_picker(
                format!("{}: {}", t.audio_hub_title, peer.name),
                peer_current,
                move || {
                    let menu = choices
                        .iter()
                        .map(|(dst_id, dst_label)| {
                            let is_self = *dst_id == src;
                            let selected = if is_self {
                                cur.is_none()
                            } else {
                                cur.as_deref() == Some(dst_id.as_str())
                            };
                            let next_target = if is_self { None } else { Some(dst_id.clone()) };
                            let source = src.clone();
                            let send = tx.clone();
                            MenuItem::new(dst_label.clone())
                                .checked(selected)
                                .on_select(move || {
                                    send(Command::SetAudioRoute {
                                        source: source.clone(),
                                        target: next_target.clone(),
                                    })
                                })
                        })
                        .collect();
                    crate::ui::open_popup_menu(menu);
                },
            )
        };

        let mut peer_left = view()
            .flex_1()
            .min_w(px(100.))
            .flex_col()
            .gap(px(2.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(diag.audio_receiving || peer_target.is_some()))
                    .child(
                        text(peer.name.clone())
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .truncate(),
                    ),
            );
        if routed_to_local {
            if !diag.peer_audio_supported {
                peer_left = peer_left.child(caption(t.audio_peer_unsupported));
            } else if !diag.peer_audio_allow {
                peer_left = peer_left.child(caption(t.audio_wait_peer));
            }
        }

        let mut peer_block = view().w_full().flex_col().gap(px(8.)).child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(peer_left)
                .child(caption("→"))
                .child(peer_picker),
        );

        if routed_to_local && diag.peer_audio_supported && diag.peer_audio_allow {
            let muted = s.options.audio_muted.contains(&peer.id);
            let vol = s
                .options
                .audio_volume
                .get(&peer.id)
                .copied()
                .unwrap_or(100)
                .min(100);
            let vol_dispatch = dispatch.clone();
            let vol_id = peer.id.clone();
            let mute_dispatch = dispatch.clone();
            let mute_id = peer.id.clone();
            peer_block = peer_block.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(caption(t.audio_volume_title))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(volume_slider(t.audio_volume_title, vol, move |v| {
                                vol_dispatch(Command::SetAudioVolume(vol_id.clone(), v))
                            }))
                            .child(
                                text(format!("{vol}%"))
                                    .text_size(px(12.))
                                    .text_color(theme::muted()),
                            )
                            .child(action(
                                if muted { t.audio_unmute } else { t.audio_mute },
                                Kind::Quiet,
                                move || {
                                    mute_dispatch(Command::SetAudioMuted(mute_id.clone(), !muted))
                                },
                            )),
                    ),
            );
        }

        card = card.child(line()).child(peer_block);
    }

    if let Some(err) = &s.audio_error {
        card = card
            .child(line())
            .child(caption(format!("{}: {err}", t.audio_error_prefix)));
    }

    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{i18n, ui::page_shell};
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::{Device, Diagnostics, Edge, LanguagePref, Options};
    use std::sync::{Arc, Mutex, OnceLock};

    #[test]
    fn workspace_audio_routes_per_device_and_supports_reset_all() {
        static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

        #[component]
        fn WorkspaceAudioFixture() -> impl IntoElement {
            let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
            log.lock().unwrap().clear();
            let mut options = Options::default();
            options
                .audio_routes
                .insert("peer-game".into(), "local-mac".into());
            options.audio_volume.insert("peer-game".into(), 80);
            let mut diagnostics = std::collections::BTreeMap::new();
            for id in ["peer-work", "peer-game"] {
                diagnostics.insert(
                    id.into(),
                    Diagnostics {
                        peer_audio_allow: true,
                        peer_audio_supported: true,
                        audio_receiving: id == "peer-game",
                        ..Default::default()
                    },
                );
            }
            let snap = Snapshot {
                ready: true,
                name: "MacBook".into(),
                local_id: "local-mac".into(),
                language: LanguagePref::ZhHans,
                audio_capture_supported: true,
                options,
                diagnostics,
                devices: vec![
                    Device {
                        id: "peer-work".into(),
                        name: "WorkPC".into(),
                        os: "windows".into(),
                        app_version: None,
                        state: State::Connected,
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
                    },
                    Device {
                        id: "peer-game".into(),
                        name: "GamePC".into(),
                        os: "windows".into(),
                        app_version: None,
                        state: State::Connected,
                        trusted: true,
                        edge: Edge::Left,
                        pos: None,
                        hidden: false,
                        displays: vec![],
                        sharing: false,
                        controlling: false,
                        rtt_ms: None,
                        jitter_ms: 0,
                        effective_hz: 0,
                    },
                ],
                ..Default::default()
            };
            let dispatch: Dispatcher = Arc::new(|cmd| {
                RECORDED.get().unwrap().lock().unwrap().push(cmd);
            });
            let expanded = signal(false);
            let t = i18n::strings(i18n::Lang::ZhHans);
            nsh_core::element::desktop::window()
                .id("main")
                .content(move || page_shell(card(&snap, t, expanded, dispatch.clone()).unwrap()))
        }

        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<WorkspaceAudioFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("音频输出").unwrap();
        app.wait_for("GamePC").unwrap();
        app.wait_for("80%").unwrap();
        // Mute GamePC (routed to local-mac), then route GamePC to WorkPC, then reset all.
        app.press("静音").unwrap();
        app.press("音频输出: GamePC").unwrap();
        app.choose_menu_item("WorkPC").unwrap();
        app.press("全部恢复本机").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAudioMuted(p, true),
                Command::SetAudioRoute {
                    source,
                    target: Some(dst)
                },
                Command::SetAudioSink(None),
            ] if p == "peer-game" && source == "peer-game" && dst == "peer-work"
        ));
    }
}
