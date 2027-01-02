//! Keep connection health and recovery actions above the canvas.
use super::*;
pub(super) fn focus(s: &Snapshot) -> Option<&Device> {
    if !s.ready
        || s.service_stopped
        || !s.share_enabled
        || s.options.all_paused
        || matches!(s.share_state, ShareState::Unavailable(_))
    {
        return None;
    }
    let mut peers = s
        .devices
        .iter()
        .filter(|d| d.trusted && d.state == rikka_session::State::Connected && d.controlling);
    let first = peers.next()?;
    // During handoff the snapshot may briefly contain two engaged sessions.
    peers.next().is_none().then_some(first)
}

pub(super) fn banner(
    s: &Snapshot,
    waking: Signal<std::collections::BTreeSet<String>>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + 'static,
) -> View {
    let lang = i18n::current(s.language);
    let t = i18n::strings(lang);
    let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
    let count = trusted
        .iter()
        .filter(|d| matches!(d.state, rikka_session::State::Connected))
        .count();
    let send = dispatch.clone();
    let open = open_devices;
    let status = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(4.))
        .child(crate::ui::ghost_button(
            t.nav_devices,
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(dot(count > 0))
                .child(
                    text(if trusted.is_empty() {
                        t.ws_no_peers_title.to_owned()
                    } else {
                        format!("{} {count} / {}", t.dev_status_connected, trusted.len())
                    })
                    .text_color(theme::ink())
                    .text_size(px(13.)),
                ),
            open,
        ))
        .child(if let Some(peer) = focus(s) {
            view()
                .flex_1()
                .min_w(px(0.))
                .px(px(8.))
                .items_center()
                .child(
                    text(format!(
                        "{} · {}",
                        t.ws_direction[usize::from(s.receiving_input)],
                        peer.name
                    ))
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::accent()),
                )
        } else {
            view()
        })
        .child(if s.options.all_paused {
            let resume = dispatch.clone();
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(caption(t.paused_all))
                .child(action(t.resume_all, Kind::Quiet, move || {
                    resume(Command::SetAllPaused(false))
                }))
        } else {
            view()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(text(t.ws_share).text_color(theme::ink()).text_size(px(13.)))
                .child(toggle_switch(t.ws_share, s.share_enabled, move |enabled| {
                    send(Command::SetShareEnabled(enabled))
                }))
        });
    if trusted.is_empty()
        && !s.network_denied
        && !s.options.all_paused
        && s.notice.is_none()
        && !matches!(s.share_state, ShareState::Unavailable(_))
    {
        return view();
    }
    let mut banner = view()
        .flex_col()
        .w_full()
        .gap(px(8.))
        .items_center()
        .child(status);
    if !s.share_enabled && !s.options.all_paused {
        banner = banner.child(caption(t.share_status_paused));
    }
    #[cfg(target_os = "macos")]
    if s.network_denied {
        banner = banner.child(crate::ui::setting_row(
            t.lan,
            t.network_denied,
            action(
                t.settings,
                Kind::Quiet,
                crate::pages::setup::open_network_settings,
            ),
        ));
    }
    if let ShareState::Unavailable(stage) = &s.share_state {
        #[cfg(target_os = "macos")]
        let needs_settings = matches!(stage, rikka_session::InputFailure::Permission);
        #[cfg(not(target_os = "macos"))]
        let needs_settings = false;
        if needs_settings {
            banner = banner.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(caption(t.input_issue(stage)))
                    .child(action(
                        t.settings,
                        Kind::Quiet,
                        crate::pages::setup::open_access_settings,
                    )),
            );
        } else {
            let retry = dispatch.clone();
            banner = banner.child(
                view()
                    .flex_row()
                    .items_center()
                    .child(caption(t.input_issue(stage)))
                    .child(action(t.update_retry, Kind::Quiet, move || {
                        retry(Command::RetryInput)
                    })),
            );
        }
    }
    if !s.options.all_paused && !s.network_denied {
        for peer in trusted.iter().filter(|d| {
            !d.hidden
                && !s.hide_offline
                && d.state == rikka_session::State::Offline
                && s.options.wake_macs.contains_key(&d.id)
        }) {
            let (send, id) = (dispatch.clone(), peer.id.clone());
            banner = banner.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(caption(format!("{} · {}", peer.name, t.dev_status_offline)))
                    .child(dynamic(move || {
                        if waking.with(|set| set.contains(&id)) {
                            return caption(t.ws_waking).into_element();
                        }
                        let (send, id) = (send.clone(), id.clone());
                        action(t.dev_wake, Kind::Quiet, move || {
                            let peer_id = id.clone();
                            waking.update(|set| {
                                set.insert(peer_id.clone());
                            });
                            send(Command::WakePeer(peer_id.clone()));
                            spawn(async move {
                                timer(std::time::Duration::from_secs(10)).await;
                                waking.update(|set| {
                                    set.remove(&peer_id);
                                });
                            });
                        })
                        .into_element()
                    })),
            );
        }
        if count == 0
            && !trusted.is_empty()
            && trusted
                .iter()
                .any(|d| d.state == rikka_session::State::Offline)
        {
            let rescan = dispatch.clone();
            banner = banner.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(caption(t.dev_status_reconnecting))
                    .child(action(t.dev_scan, Kind::Quiet, move || {
                        rescan(Command::Scan)
                    })),
            );
        }
    }
    let mut messages = view().flex_col().items_center().gap(px(3.));
    if let Some(message) = window_message(s, t) {
        messages = messages.child(caption(message));
    }
    if !panels::inline_feedback(s)
        && let Some(feedback) = panels::feedback(s, t)
    {
        messages = messages.child(feedback);
    }
    if let Some(notice) = s.notice {
        messages = messages.child(caption((t.notice)(notice)));
    }
    let connected_trusted: Vec<_> = trusted
        .iter()
        .filter(|d| matches!(d.state, rikka_session::State::Connected))
        .collect();
    if s.share_enabled
        && !s.options.all_paused
        && !connected_trusted.is_empty()
        && connected_trusted.iter().all(|d| {
            s.diagnostics
                .get(&d.id)
                .is_some_and(|diag| !diag.peer_willing)
        })
    {
        messages = messages.child(caption(t.peer_share_paused));
    }
    banner.child(messages)
}
