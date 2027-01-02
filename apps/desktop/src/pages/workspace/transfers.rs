//! Project progress independently so transfer ticks never rebuild screen gestures.
use super::*;
use rikka_session::{FileAction, FilePhase as Phase, State};
pub(crate) fn available(s: &Snapshot, id: &str) -> bool {
    !s.options.all_paused
        && s.devices
            .iter()
            .any(|d| d.id == id && d.trusted && d.state == State::Connected)
        && s.diagnostics.get(id).is_some_and(|d| d.files)
        && s.transfers
            .get(id)
            .is_none_or(|f| matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied))
}
pub(super) fn choose(live: Signal<Snapshot>, id: String, send: Dispatcher) {
    spawn(async move {
        if let Ok(paths) = nsh_core::file_dialog::FileDialog::new().open_files().await
            && !paths.is_empty()
            && live.with_untracked(|s| available(s, &id))
        {
            send(Command::File(id, FileAction::Send(paths)));
        }
    });
}
fn percentage(f: &rikka_session::Transfer) -> Option<u8> {
    (f.total > 0 && matches!(f.phase, Phase::Sending | Phase::Receiving))
        .then(|| (u128::from(f.done) * 100 / u128::from(f.total)).min(100) as u8)
}

pub(super) fn indicator(live: Signal<Snapshot>, id: String, w: f32, h: f32) -> impl IntoElement {
    let pct = computed(move || live.with(|s| s.transfers.get(&id).and_then(percentage)));
    dynamic(move || {
        let Some(n) = pct.get() else {
            return view().absolute();
        };
        let width = (w - 16.).min(180.);
        view()
            .absolute()
            .test_id("device-progress")
            .top(px(h + 5.))
            .left(px((w - width) / 2.))
            .w(px(width))
            .h(px(4.))
            .rounded(px(2.))
            .bg(theme::segment_track())
            .overflow_hidden()
            .child(
                view()
                    .h_full()
                    .w(px(width * f32::from(n) / 100.))
                    .bg(theme::accent()),
            )
    })
}
pub(super) fn strip(live: Signal<Snapshot>, send: Dispatcher) -> impl IntoElement {
    let progress = computed(move || {
        live.with(|s| {
            let t = i18n::strings(i18n::current(s.language));
            let mut rows = vec![];
            for (id, f) in &s.transfers {
                let Some(peer) = s.devices.iter().find(|d| d.id == *id && d.trusted) else {
                    continue;
                };
                let mut label =
                    format!("{} · {}", peer.name, crate::pages::files::phase_label(f, t));
                if f.count > 0 {
                    label.push_str(&format!(
                        " · {} {} · {}",
                        f.count,
                        t.file_items,
                        crate::pages::files::size(f.total)
                    ));
                }
                let percent = percentage(f);
                if let Some(value) = percent {
                    label.push_str(&format!(" · {value}%"))
                }
                rows.push((
                    id.clone(),
                    f.number,
                    f.name.clone(),
                    label,
                    f.phase,
                    f.phase == Phase::Failed && f.retryable && available(s, id),
                ));
            }
            (s.language, rows)
        })
    });
    dynamic(move || {
        let (lang, rows) = progress.get();
        let t = i18n::strings(i18n::current(lang));
        let mut list = view().w_full().flex_col();
        for (id, n, name, label, phase, ready) in rows {
            let mut summary = view().flex_1().flex_col().gap(px(3.));
            if !name.is_empty() {
                summary = summary.child(
                    text(name)
                        .truncate()
                        .text_color(theme::ink())
                        .text_size(px(13.)),
                )
            }
            let mut row = view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(summary.child(caption(label)));
            let ended = matches!(phase, Phase::Failed | Phase::Done | Phase::Copied);
            if phase == Phase::Incoming {
                let (send, id) = (send.clone(), id.clone());
                row = row.child(action(t.file_accept, Kind::Primary, move || {
                    send(Command::File(id.clone(), FileAction::Accept(n)))
                }));
            } else if phase == Phase::Failed && ready {
                let (send, id) = (send.clone(), id.clone());
                row = row.child(action(t.file_resend, Kind::Quiet, move || {
                    send(Command::File(id.clone(), FileAction::Retry(n)))
                }));
            }
            let send = send.clone();
            list = list.child(row.child(action(
                if ended { t.file_dismiss } else { t.dev_cancel },
                Kind::Quiet,
                move || send(Command::File(id.clone(), FileAction::Cancel(n))),
            )));
        }
        list
    })
}

pub(super) fn target(
    tile: View,
    live: Signal<Snapshot>,
    id: String,
    t: &'static i18n::Strings,
    send: Dispatcher,
) -> View {
    let over = signal(false);
    let dest = id.clone();
    tile.on_file_drag_enter(move |_: &FileDragEvent| over.set(true))
        .on_file_drag_leave(move || over.set(false))
        .on_file_drop(move |ev: &FileDropEvent| {
            over.set(false);
            if !ev.uris.is_empty() && live.with_untracked(|s| available(s, &id)) {
                send(Command::File(
                    id.clone(),
                    FileAction::WorkspaceDrop(ev.uris.clone()),
                ));
            }
        })
        .child(dynamic(move || {
            if !over.get() {
                return view();
            }
            let ok = live.with_untracked(|s| available(s, &dest));
            view()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .bg(theme::tile_badge())
                .border_2()
                .border_color(if ok { theme::accent() } else { theme::muted() })
                .rounded(px(10.))
                .justify_center()
                .items_center()
                .child(
                    text(if ok { t.ws_send } else { t.ws_block })
                        .text_color(theme::tile_ink())
                        .text_size(px(13.)),
                )
        }))
}
