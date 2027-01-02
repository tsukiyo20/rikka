//! Keep connection health and recovery actions above the canvas.
use super::*;
pub(super) fn banner(
    s: &Snapshot,
    dispatch: Dispatcher,
    open_devices: impl Fn() + 'static,
    canvas: canvas::CanvasState,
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
    if let Some(id) = canvas.undo.get()
        && let Some(d) = trusted.iter().find(|d| d.id == id && d.hidden)
    {
        let restore = dispatch.clone();
        banner = banner.child(
            view()
                .flex_row()
                .items_center()
                .child(caption(format!("{} · {}", d.name, t.ws_hide)))
                .child(action(t.ws_undo, Kind::Quiet, move || {
                    canvas.undo.set(None);
                    restore(Command::SetPeerHidden(id.clone(), false))
                })),
        );
    }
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
    if s.options.cursor_locked && !s.options.all_paused {
        let unlock = dispatch.clone();
        banner = banner.child(
            view()
                .flex_row()
                .items_center()
                .child(caption(t.tray_lock_cursor))
                .child(action(t.ws_undo, Kind::Quiet, move || {
                    unlock(Command::SetCursorLock(false))
                })),
        );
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
            let waiting = signal(false);
            banner = banner.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(caption(format!("{} · {}", peer.name, t.dev_status_offline)))
                    .child(dynamic(move || {
                        if waiting.get() {
                            return caption(t.ws_waking).into_element();
                        }
                        let (send, id) = (send.clone(), id.clone());
                        action(t.dev_wake, Kind::Quiet, move || {
                            waiting.set(true);
                            send(Command::WakePeer(id.clone()));
                            spawn(async move {
                                timer(std::time::Duration::from_secs(10)).await;
                                waiting.set(false)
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
    if let Some(message) = switch_message(s, t) {
        messages = messages.child(caption(message));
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
