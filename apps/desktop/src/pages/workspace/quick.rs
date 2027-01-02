//! Commands stay scoped to the authenticated peer, never to a tile index.
use super::*;
use crate::ui::{self, ghost_button, glyph, line};
use nsh_core::element::desktop::MenuItem;
use rikka_session::State;

pub(super) fn menu(s: &Snapshot, t: &'static i18n::Strings, send: Dispatcher) -> impl IntoElement {
    let lock = s.options.cursor_locked;
    let paused = s.options.all_paused;
    let enabled = s.share_enabled;
    let online = s
        .devices
        .iter()
        .filter(|d| d.trusted && d.state == State::Connected)
        .count();
    let ready = s.ready && !s.service_stopped;
    ui::icon_button(t.ws_section_quick, ui::MORE_HORIZONTAL, move || {
        let cursor = send.clone();
        let share = send.clone();
        let all = send.clone();
        let mut items = Vec::new();
        if !paused {
            items.push(
                MenuItem::new(t.tray_lock_cursor)
                    .checked(lock)
                    .disabled(!ready || !enabled)
                    .on_select(move || cursor(Command::SetCursorLock(!lock))),
            );
            items.push(
                MenuItem::new(if enabled { t.tray_pause } else { t.tray_resume })
                    .disabled(!ready)
                    .on_select(move || share(Command::SetShareEnabled(!enabled))),
            );
        }
        items.push(
            MenuItem::new(if paused { t.resume_all } else { t.pause_all }).on_select(move || {
                if paused {
                    all(Command::SetAllPaused(false));
                    return;
                }
                let all = all.clone();
                spawn(async move {
                    if ui::confirm_dialog(
                        t.pause_all.into(),
                        t.paused_hint.into(),
                        t.pause_all,
                        Some(t.dev_cancel),
                        Kind::Primary,
                    )
                    .await
                    {
                        all(Command::SetAllPaused(true))
                    }
                });
            }),
        );
        if online > 0 && ready && !paused {
            let send = send.clone();
            items.push(MenuItem::separator());
            items.push(MenuItem::new(t.tray_lock_all).on_select(move || {
                let send = send.clone();
                spawn(async move {
                    if ui::confirm_dialog(
                        t.tray_lock_all.into(),
                        t.ws_lock_scope.into(),
                        t.tray_lock_all,
                        Some(t.dev_cancel),
                        Kind::Primary,
                    )
                    .await
                    {
                        send(Command::LockAllPeers)
                    }
                });
            }));
        }
        ui::open_popup_menu(items)
    })
}

pub(super) fn can_control(s: &Snapshot, d: &Device) -> bool {
    d.trusted
        && d.state == State::Connected
        && d.sharing
        && s.share_enabled
        && !s.options.all_paused
        && !s.options.cursor_locked
        && !s.options.block_send.contains(&d.id)
        && !s
            .diagnostics
            .get(&d.id)
            .is_some_and(|x| x.peer_blocks_input || !x.peer_willing)
}

fn command(label: &'static str, icon: &'static str, f: impl Fn() + 'static) -> impl IntoElement {
    ghost_button(
        label,
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(9.))
            .px(px(8.))
            .min_h(px(31.))
            .rounded(px(7.))
            .transition_colors()
            .duration(if nsh_core::element::reduce_motion() {
                0.
            } else {
                110.
            })
            .hover(|s| s.bg(theme::quiet_hover_bg()))
            .child(glyph(icon, 16., theme::muted()))
            .child(text(label).text_color(theme::ink()).text_size(px(13.))),
        f,
    )
}
fn toggle(
    label: &'static str,
    on: bool,
    send: Dispatcher,
    id: &str,
    cmd: impl Fn(String, bool) -> Command + 'static,
) -> View {
    let id = id.to_owned();
    view()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .min_h(px(34.))
        .px(px(8.))
        .child(
            text(label)
                .text_size(px(13.))
                .text_color(theme::ink())
                .flex_1(),
        )
        .child(toggle_switch(label, on, move |v| send(cmd(id.clone(), v))))
}
pub(super) fn status<'a>(d: &Device, t: &'a i18n::Strings) -> &'a str {
    match d.state {
        State::IncompatibleProtocol { local, peer } if peer > local => t.dev_status_update_local,
        State::IncompatibleProtocol { .. } => t.dev_status_update_peer,
        State::Connected => t.dev_status_connected,
        State::Connecting => t.dev_status_connecting,
        State::Waiting(..) => t.dev_status_waiting,
        State::Confirm(..) => t.dev_status_confirm,
        State::Nearby => t.dev_status_nearby,
        State::Offline => t.dev_status_offline,
    }
}
pub(super) fn sheet(
    live: Signal<Snapshot>,
    id: String,
    send: Dispatcher,
    details: Signal<bool>,
    prefs: Option<crate::pages::sharing::Preferences>,
) -> View {
    let section = signal(0);
    let slide = animated_value(0.);
    let previous = signal(0);
    let token = signal(0u64);
    let position = signal(0.);
    effect(move || {
        let next = section.get();
        let old = previous.get_untracked();
        if next != old {
            previous.set(next);
            position.set(if next == 0 { -8. } else { 8. });
            slide.set(position.get_untracked());
            ui::spring_to(slide, token, position, 0.)
        }
    });
    let peer_id = id.clone();
    let files_ready = computed(move || live.with(|s| transfers::available(s, &peer_id)));
    let opt_id = id.clone();
    let peer_opts = computed(move || {
        live.with(|s| {
            (
                s.options.all_paused,
                s.receiving_input,
                s.devices
                    .iter()
                    .find(|d| d.id == opt_id)
                    .is_some_and(|d| d.controlling),
                s.options.clipboard.contains(&opt_id),
                s.options.block_send.contains(&opt_id),
                s.options.block_receive.contains(&opt_id),
                s.options.invert_scroll.contains(&opt_id),
                s.options.block_lock.contains(&opt_id),
                s.options.game.contains(&opt_id),
                s.options.speed.get(&opt_id).copied().unwrap_or(100),
                s.options.audio_routes.get(&opt_id).cloned(),
                s.diagnostics
                    .get(&opt_id)
                    .map(|d| (d.peer_audio_supported, d.peer_audio_allow)),
            )
        })
    });
    view()
        .macos_backdrop(nsh_core::MacOsBackdrop::default())
        .windows_backdrop(nsh_core::WindowsBackdrop::default())
        .w(px(286.))
        .bg(theme::peer_sheet())
        .border_1()
        .border_color(theme::card_border())
        .rounded(px(17.))
        .shadow_lg()
        .p(px(9.))
        .child(scroll().max_h(px(404.)).child(dynamic(move || {
            let sub = section.get();
            let ready = files_ready.get();
            let _ = peer_opts.get();
            live.with_untracked(|s| {
                let Some(d) = s.devices.iter().find(|d| d.trusted && d.id == id) else {
                    return view();
                };
                let t = i18n::strings(i18n::current(s.language));
                let mut info = format!("{} · {}", os_label(&d.os), status(d, t));
                if let Some(rtt) = d.rtt_ms {
                    info.push_str(&format!(" · {rtt} ms"))
                }
                let mut body = view()
                    .bind_translate_x(&slide)
                    .w_full()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .p(px(8.))
                            .child(glyph(ui::DEVICES, 24., theme::ink()))
                            .child(
                                view()
                                    .flex_1()
                                    .flex_col()
                                    .child(
                                        text(d.name.clone())
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink()),
                                    )
                                    .child(caption(info)),
                            ),
                    )
                    .child(line());
                if sub == 1 {
                    let hide = send.clone();
                    let peer = id.clone();
                    return body
                        .child(toggle(
                            t.remote_lock,
                            !s.options.block_lock.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetRemoteLock,
                        ))
                        .child(toggle(
                            t.game,
                            s.options.game.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetGame,
                        ))
                        .child(caption(format!(
                            "{} · {}%",
                            t.speed,
                            s.options.speed.get(&id).unwrap_or(&100)
                        )))
                        .child(command(t.ws_details, ui::LAYOUT, move || details.set(true)))
                        .child(command(t.ws_hide, ui::DEVICES, move || {
                            hide(Command::SetPeerHidden(peer.clone(), true))
                        }))
                        .child(action(t.setup_back, Kind::Quiet, move || section.set(0)));
                }
                if sub == 2 {
                    if d.state == State::Connected
                        && let Some(diag) = s.diagnostics.get(&id)
                    {
                        if !diag.path.is_empty() {
                            body = body.child(caption(diag.path.clone()));
                        }
                        if diag.peer_blocks_input {
                            body = body.child(caption(t.peer_blocked));
                        } else if !diag.peer_willing {
                            body = body.child(caption(t.peer_share_paused));
                        }
                        if !diag.peer_keyboard {
                            body = body.child(caption(
                                t.sharing_kb_title.to_owned() + " · " + t.input_paused,
                            ));
                        }
                    }
                    if let Some(v) = &d.app_version {
                        body = body.child(caption(format!("rikka {v}")))
                    }
                    if d.effective_hz > 0 {
                        body = body.child(caption(format!("{} Hz", d.effective_hz)))
                    }
                    for display in &d.displays {
                        body = body.child(caption(format!(
                            "{} · {}",
                            display.name,
                            super::format_resolution(display, &d.os)
                        )))
                    }
                    return body.child(action(t.setup_back, Kind::Quiet, move || section.set(0)));
                }
                let dispatch = |cmd: Command| {
                    let send = send.clone();
                    move || send(cmd.clone())
                };
                if s.options.all_paused {
                    body = body.child(command(
                        t.resume_all,
                        ui::PLAY,
                        dispatch(Command::SetAllPaused(false)),
                    ))
                } else if d.state == State::Connected {
                    if ready {
                        let (target, send) = (id.clone(), send.clone());
                        body = body.child(command(t.file_pick, ui::SEND, move || {
                            transfers::choose(live, target.clone(), send.clone())
                        }));
                    }
                    if d.controlling {
                        body = body.child(command(
                            t.ws_return,
                            ui::SHARING,
                            dispatch(Command::ReleaseFocus),
                        ))
                    } else if can_control(s, d) {
                        body = body.child(command(
                            t.ws_focus,
                            ui::SHARING,
                            dispatch(Command::SwitchToPeer(id.clone())),
                        ))
                    }
                    if let Some(diag) = s.diagnostics.get(&id) {
                        if diag.peer_blocks_input {
                            body = body.child(caption(t.peer_blocked))
                        } else if !diag.peer_willing {
                            body = body.child(caption(t.peer_share_paused))
                        }
                        if diag.peer_audio_supported && !s.local_id.is_empty() {
                            if diag.peer_audio_allow {
                                let here = s.options.audio_routes.get(&id) == Some(&s.local_id);
                                let local = s.local_id.clone();
                                body = body.child(toggle(
                                    t.ws_listen,
                                    here,
                                    send.clone(),
                                    &id,
                                    move |source, v| Command::SetAudioRoute {
                                        source,
                                        target: v.then(|| local.clone()),
                                    },
                                ));
                            } else {
                                body = body.child(
                                    view()
                                        .px(px(8.))
                                        .py(px(4.))
                                        .child(caption(t.audio_wait_peer)),
                                );
                            }
                        }
                    }
                    body = body
                        .child(line())
                        .child(toggle(
                            t.clip,
                            s.options.clipboard.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetClipboard,
                        ))
                        .child(toggle(
                            t.send_input,
                            !s.options.block_send.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetSendInput,
                        ))
                        .child(toggle(
                            t.receive_input,
                            !s.options.block_receive.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetReceiveInput,
                        ))
                        .child(toggle(
                            t.invert_scroll_title,
                            s.options.invert_scroll.contains(&id),
                            send.clone(),
                            &id,
                            Command::SetInvertScroll,
                        ));
                } else if d.state == State::Offline {
                    if s.options.wake_macs.contains_key(&id) {
                        body = body.child(command(
                            t.dev_wake,
                            ui::RADIO,
                            dispatch(Command::WakePeer(id.clone())),
                        ))
                    }
                    body = body.child(command(t.dev_scan, ui::ACTIVITY, dispatch(Command::Scan)));
                }
                body = body.child(line());
                if let Some(prefs) = prefs {
                    let preferred = id.clone();
                    body = body.child(command(t.ws_preferences, ui::SLIDERS, move || {
                        prefs.peer(preferred.clone())
                    }));
                }
                body.child(command(t.more_peer_actions, ui::LAYOUT, move || {
                    section.set(1)
                }))
                .child(command(t.ws_connection, ui::ACTIVITY, move || {
                    section.set(2)
                }))
            })
        })))
}
