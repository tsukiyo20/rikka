//! Compact Workspace-level LAN Audio control card: one-click listen toggle per
//! online peer, directional status pill, synced Opus/PCM mode toggle, and smooth
//! 0-100% hearing-safe volume slider.
use crate::{
    i18n::Strings,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, dot, line, pill, segmented, toggle_switch, volume_slider},
};
use nsh_core::prelude::*;
use rikka_session::{AudioMode, Command, Snapshot, State};

pub(super) fn card(s: &Snapshot, t: &'static Strings, dispatch: Dispatcher) -> Option<View> {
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

    // Build a directional flow badge if any peer is currently streaming audio.
    let active_badge = online.iter().find_map(|peer| {
        let diag = s.diagnostics.get(&peer.id)?;
        if diag.audio_receiving {
            Some(format!("{} -> {}", peer.name, t.audio_ws_this_device))
        } else if diag.audio_sending {
            Some(format!("{} -> {}", t.audio_ws_this_device, peer.name))
        } else {
            None
        }
    });

    let mode_dispatch = dispatch.clone();
    let mut header_left = view().flex_row().items_center().gap(px(8.)).child(
        text(t.audio_ws_title)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::ink())
            .text_size(px(13.5)),
    );
    if let Some(badge) = active_badge {
        header_left = header_left.child(pill(badge));
    }

    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(header_left)
        .child(segmented(
            &[
                (t.audio_mode_opus, AudioMode::Opus),
                (t.audio_mode_pcm, AudioMode::LosslessPcm),
            ],
            s.options.audio_mode,
            move |mode| mode_dispatch(Command::SetAudioMode(mode)),
        ));

    let mut card = theme::sheet()
        .w_full()
        .px(px(16.))
        .py(px(12.))
        .flex_col()
        .gap(px(10.))
        .child(header);

    for peer in online {
        let diag = s.diagnostics.get(&peer.id).cloned().unwrap_or_default();
        let recv_on = s.options.audio_receive.contains(&peer.id);
        let muted = s.options.audio_muted.contains(&peer.id);
        let vol = s
            .options
            .audio_volume
            .get(&peer.id)
            .copied()
            .unwrap_or(100)
            .min(100);

        let hint = if diag.audio_receiving {
            t.audio_receiving_active
        } else if recv_on && diag.audio_sending {
            t.audio_loopback_hint
        } else if diag.audio_sending {
            t.audio_sending_active
        } else if recv_on && !diag.peer_audio_supported {
            t.audio_peer_unsupported
        } else if recv_on && !diag.peer_audio_allow {
            t.audio_wait_peer
        } else {
            t.audio_ws_idle_hint
        };

        let recv_dispatch = dispatch.clone();
        let recv_id = peer.id.clone();
        let row = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(140.))
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(dot(diag.audio_receiving || diag.audio_sending))
                            .child(
                                text(peer.name.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink()),
                            ),
                    )
                    .child(caption(hint)),
            )
            .child(toggle_switch(t.audio_receive_title, recv_on, move |v| {
                recv_dispatch(Command::SetAudioReceive(recv_id.clone(), v))
            }));

        card = card.child(line()).child(row);

        if recv_on {
            let vol_dispatch = dispatch.clone();
            let vol_id = peer.id.clone();
            let mute_dispatch = dispatch.clone();
            let mute_id = peer.id.clone();
            let controls = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(caption(t.audio_volume_title))
                        .child(volume_slider(t.audio_volume_title, vol, move |v| {
                            vol_dispatch(Command::SetAudioVolume(vol_id.clone(), v))
                        }))
                        .child(
                            text(format!("{vol}%"))
                                .text_size(px(12.))
                                .text_color(theme::muted()),
                        ),
                )
                .child(action(
                    if muted { t.audio_unmute } else { t.audio_mute },
                    Kind::Quiet,
                    move || mute_dispatch(Command::SetAudioMuted(mute_id.clone(), !muted)),
                ));
            card = card.child(controls);
        }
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
    fn workspace_audio_card_toggles_listen_mode_and_mute() {
        static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

        #[component]
        fn WorkspaceAudioFixture() -> impl IntoElement {
            let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
            log.lock().unwrap().clear();
            let mut options = Options::default();
            options.audio_receive.insert("peer-win".into());
            options.audio_volume.insert("peer-win".into(), 80);
            let mut diagnostics = std::collections::BTreeMap::new();
            diagnostics.insert(
                "peer-win".into(),
                Diagnostics {
                    peer_audio_allow: true,
                    peer_audio_supported: true,
                    audio_receiving: true,
                    ..Default::default()
                },
            );
            let snap = Snapshot {
                ready: true,
                language: LanguagePref::ZhHans,
                audio_capture_supported: true,
                options,
                diagnostics,
                devices: vec![Device {
                    id: "peer-win".into(),
                    name: "Tsuki".into(),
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
                }],
                ..Default::default()
            };
            let t = i18n::strings(i18n::Lang::ZhHans);
            let dispatch: Dispatcher = Arc::new(|cmd| {
                RECORDED.get().unwrap().lock().unwrap().push(cmd);
            });
            page_shell(card(&snap, t, dispatch).unwrap())
        }

        let mut app =
            Headless::start(EngineConfig::new(windowed_root::<WorkspaceAudioFixture>())).unwrap();
        app.wait_for("局域网音频").unwrap();
        app.wait_for("Tsuki -> 本机").unwrap();
        app.wait_for("80%").unwrap();
        app.press("PCM 无损").unwrap();
        app.press("静音").unwrap();
        app.press("接收此设备的音频").unwrap();
        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAudioMode(AudioMode::LosslessPcm),
                Command::SetAudioMuted(p1, true),
                Command::SetAudioReceive(p2, false),
            ] if p1 == "peer-win" && p2 == "peer-win"
        ));
    }
}
