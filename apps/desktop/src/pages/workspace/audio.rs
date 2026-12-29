//! Desk-wide Audio Output Hub card in Workspace.
//!
//! Instead of per-peer send/receive toggles, users pick a single audio output
//! destination (`Off | This device | Peer A | Peer B ...`). Switching from any
//! computer immediately syncs across the desk with zero loopback possible.
use crate::{
    i18n::Strings,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, choice_menu, dot, line, segmented_named, volume_slider},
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

    // Build segmented options: 0 = Off, 1 = This device, 2.. = each connected peer.
    let mut items: Vec<(SharedString, SharedString, usize)> = Vec::with_capacity(online.len() + 2);
    items.push((
        t.audio_hub_off.into(),
        format!("{}: {}", t.audio_hub_title, t.audio_hub_off).into(),
        0,
    ));
    items.push((
        t.audio_ws_this_device.into(),
        format!("{}: {}", t.audio_hub_title, t.audio_ws_this_device).into(),
        1,
    ));
    for (idx, peer) in online.iter().enumerate() {
        items.push((
            peer.name.clone().into(),
            format!("{}: {}", t.audio_hub_title, peer.name).into(),
            idx + 2,
        ));
    }

    let current_sink = s.options.audio_sink.as_deref();
    let selected = if current_sink.is_none() {
        0
    } else if current_sink == Some(s.local_id.as_str()) {
        1
    } else if let Some(pos) = online
        .iter()
        .position(|p| Some(p.id.as_str()) == current_sink)
    {
        pos + 2
    } else {
        0
    };

    let sink_targets: Vec<Option<String>> = std::iter::once(None)
        .chain(std::iter::once(Some(s.local_id.clone())))
        .chain(online.iter().map(|p| Some(p.id.clone())))
        .collect();
    let sink_dispatch = dispatch.clone();

    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(dot(selected != 0))
                .child(
                    text(t.audio_hub_title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink())
                        .text_size(px(13.5)),
                ),
        )
        .child(segmented_named(&items, selected, move |idx| {
            if let Some(target) = sink_targets.get(idx).cloned() {
                sink_dispatch(Command::SetAudioSink(target));
            }
        }));

    let mut card = theme::sheet()
        .w_full()
        .px(px(16.))
        .py(px(12.))
        .flex_col()
        .gap(px(10.))
        .child(header);

    if selected == 0 {
        card = card.child(caption(t.audio_hub_off_hint));
    } else if selected == 1 {
        // This device is the desk Audio Output Hub: show per-peer smooth volume sliders.
        let mode_dispatch = dispatch.clone();
        card = card.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(caption(t.audio_hub_receiving_all))
                .child(choice_menu(
                    t.audio_mode_title,
                    [
                        (t.audio_mode_opus, AudioMode::Opus),
                        (t.audio_mode_pcm, AudioMode::LosslessPcm),
                    ],
                    s.options.audio_mode,
                    move |mode| mode_dispatch(Command::SetAudioMode(mode)),
                )),
        );

        for peer in &online {
            let diag = s.diagnostics.get(&peer.id).cloned().unwrap_or_default();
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

            let mut row = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(dot(diag.audio_receiving))
                        .child(
                            text(peer.name.clone())
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::ink()),
                        ),
                );

            if !diag.peer_audio_supported {
                row = row.child(caption(t.audio_peer_unsupported));
            } else if !diag.peer_audio_allow {
                row = row.child(caption(t.audio_wait_peer));
            } else {
                row = row.child(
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
                            move || mute_dispatch(Command::SetAudioMuted(mute_id.clone(), !muted)),
                        )),
                );
            }
            card = card.child(line()).child(row);
        }
    } else if let Some(target_peer) = online.get(selected - 2) {
        // A remote peer is the desk Audio Output Hub: this computer is sending to it.
        let mode_dispatch = dispatch.clone();
        let status_text = if !s.audio_capture_supported {
            t.audio_local_unsupported.to_owned()
        } else {
            format!("{} {}", t.audio_hub_sending_to, target_peer.name)
        };
        card = card.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(caption(status_text))
                .child(choice_menu(
                    t.audio_mode_title,
                    [
                        (t.audio_mode_opus, AudioMode::Opus),
                        (t.audio_mode_pcm, AudioMode::LosslessPcm),
                    ],
                    s.options.audio_mode,
                    move |mode| mode_dispatch(Command::SetAudioMode(mode)),
                )),
        );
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
    fn workspace_audio_hub_switches_direction_and_mutes() {
        static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

        #[component]
        fn WorkspaceAudioFixture() -> impl IntoElement {
            let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
            log.lock().unwrap().clear();
            let mut options = Options {
                audio_sink: Some("local-mac".into()),
                ..Default::default()
            };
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
                local_id: "local-mac".into(),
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
        app.wait_for("音频输出").unwrap();
        app.wait_for("80%").unwrap();
        app.press("静音").unwrap();
        app.press("音频输出: Tsuki").unwrap();
        app.press("音频输出: 关闭").unwrap();
        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetAudioMuted(p1, true),
                Command::SetAudioSink(Some(target)),
                Command::SetAudioSink(None),
            ] if p1 == "peer-win" && target == "peer-win"
        ));
    }
}
