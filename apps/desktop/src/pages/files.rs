mod edges;
mod island;
mod native_drag;
use super::devices::Dispatcher;
use crate::{
    i18n::Strings,
    theme,
    ui::{Kind, action, caption, group, page_shell},
};
pub use edges::install_edges;
pub use island::{IslandController, format_shortcut, install_island};
use nsh_core::{
    element::{
        desktop::{MenuItem, popup_menu},
        pick_paths, reveal_path,
    },
    file_dialog::OpenDialog,
    prelude::*,
};
use rikka_session::{
    Command, DEFAULT_ISLAND_SHORTCUT, DropDestination as Dest, FileAction as Act,
    FilePhase as Phase, Snapshot,
};

fn size(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.)
    }
}
pub fn pending(s: &Snapshot) -> bool {
    s.transfers.values().any(|f| f.phase == Phase::Incoming)
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    island: Option<IslandController>,
    open_devices: impl Fn() + Clone + 'static,
    open_sharing: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let t = crate::i18n::strings(crate::i18n::current(s.language));
        let island_subtitle = if island.as_ref().is_some_and(|i| i.has_conflict()) {
            t.island_shortcut_conflict
        } else {
            t.island_desc
        };
        let island_menu_send = dispatch.clone();
        let island_card = group().child(crate::ui::setting_row(
            t.island_title,
            island_subtitle,
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(island::shortcut_recorder(
                    s.options.island_shortcut.clone(),
                    s.os == "macos",
                    t,
                    dispatch.clone(),
                ))
                .child(crate::ui::icon_button(
                    t.island_title,
                    "•••",
                    move || {
                        let mut items = Vec::new();
                        if let Some(ctrl) = island {
                            let label = if ctrl.is_open() {
                                t.island_hide
                            } else {
                                t.island_show
                            };
                            items.push(MenuItem::new(label).on_select(move || ctrl.toggle()));
                        }
                        let reset = island_menu_send.clone();
                        items.push(MenuItem::new(t.island_shortcut_reset).on_select(move || {
                            reset(Command::SetIslandShortcut(
                                DEFAULT_ISLAND_SHORTCUT.to_owned(),
                            ))
                        }));
                        let clear = island_menu_send.clone();
                        items.push(
                            MenuItem::new(t.island_shortcut_clear).on_select(move || {
                                clear(Command::SetIslandShortcut(String::new()))
                            }),
                        );
                        drop(popup_menu(items));
                    },
                )),
        ));
        let mut content = view()
            .flex_col()
            .gap(px(16.))
            .child(crate::ui::page_header(crate::ui::FILES, t.file_files, ""))
            .child(island_card);
        let mut peers: Vec<_> = s
            .devices
            .iter()
            .filter(|d| {
                d.trusted
                    && (s.diagnostics.get(&d.id).is_some_and(|diag| diag.files)
                        || s.transfers.contains_key(&d.id)
                        || s.options.direct_files.as_ref() == Some(&d.id))
            })
            .collect();
        peers.sort_by_key(|p| {
            !s.transfers
                .get(&p.id)
                .is_some_and(|f| f.phase == Phase::Incoming)
        });
        if peers.is_empty() {
            let (message, button) = if s.options.all_paused {
                (
                    t.paused_all,
                    action(t.nav_sharing, Kind::Quiet, open_sharing.clone()).into_element(),
                )
            } else {
                let label = if s.devices.iter().any(|d| d.trusted) {
                    t.nav_devices
                } else {
                    t.ws_go_pair
                };
                (
                    t.file_empty,
                    action(label, Kind::Primary, open_devices.clone()).into_element(),
                )
            };
            content = content.child(
                group().child(
                    view()
                        .flex_col()
                        .items_center()
                        .py(px(44.))
                        .gap(px(14.))
                        .child(crate::ui::glyph(crate::ui::FILES, 38., theme::accent()))
                        .child(caption(message))
                        .child(button),
                ),
            );
        }
        for peer in peers {
            let toggle = dispatch.clone();
            let target = peer.id.clone();
            let selected = s.options.direct_files.as_ref() == Some(&target);
            let online = matches!(peer.state, rikka_session::State::Connected);
            let mut card = group()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .pt(px(14.))
                        .child(crate::ui::glyph(crate::ui::DEVICES, 17., theme::accent()))
                        .child(
                            text(peer.name.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink())
                                .text_size(px(14.))
                                .truncate(),
                        )
                        .child(crate::ui::dot(online)),
                )
                .child(crate::ui::setting_row(
                    t.file_direct,
                    super::sharing::exchange_hint(
                        t,
                        s.options.all_paused,
                        selected,
                        s.diagnostics.get(&target).map(|d| d.direct_files),
                        t.file_permission,
                        t.file_wait_peer,
                        t.file_active,
                    ),
                    crate::ui::toggle_switch(t.file_direct, selected, move |on| {
                        toggle(Command::SetDirectFiles(target.clone(), on))
                    }),
                ));
            if selected {
                card = card.child(destination(&s, &peer.id, t, &dispatch));
            }
            card = card
                .child(crate::ui::line())
                .child(panel(&s, &peer.id, t, &dispatch));
            let id = peer.id.clone();
            if s.diagnostics.get(&id).is_some_and(|d| d.files)
                && s.transfers
                    .get(&id)
                    .is_none_or(|f| matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied))
            {
                let send = dispatch.clone();
                card = card.on_file_drop(move |ev: &FileDropEvent| {
                    send(Command::File(id.clone(), Act::Drop(ev.uris.clone())))
                });
            }
            content = content.child(card);
        }
        content
    })))
}
fn destination(s: &Snapshot, id: &str, t: &'static Strings, dispatch: &Dispatcher) -> View {
    let dest = s
        .options
        .drop_destinations
        .get(id)
        .cloned()
        .unwrap_or_default();
    let lazy = s.diagnostics.get(id).is_some_and(|d| d.lazy_files);
    let paired = s.diagnostics.get(id).is_some_and(|d| d.continuous);
    let id = id.to_owned();
    let tx = dispatch.clone();
    let select = move |d| tx(Command::SetDropDestination(id.clone(), d));
    let choice = |label, d: Dest| {
        let send = select.clone();
        action(
            label,
            if dest == d {
                Kind::Primary
            } else {
                Kind::Quiet
            },
            move || send(d.clone()),
        )
    };
    let folder = select.clone();
    let mut row = view()
        .flex_col()
        .gap(px(7.))
        .pb(px(12.))
        .child(caption(t.file_destination))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(choice(t.file_downloads, Dest::Downloads))
                .child(choice(t.file_desktop, Dest::Desktop))
                .child(action(
                    t.file_choose,
                    if matches!(dest, Dest::Folder(_)) {
                        Kind::Primary
                    } else {
                        Kind::Quiet
                    },
                    move || {
                        let send = folder.clone();
                        spawn(async move {
                            if let Ok(Some(paths)) = pick_paths(OpenDialog::folders()).await
                                && let Some(path) = paths.into_iter().next()
                            {
                                send(Dest::Folder(path));
                            }
                        });
                    },
                ))
                .child(choice(t.file_app, Dest::Application)),
        );
    row = row.child(
        view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(choice(t.file_continuous, Dest::Continuous))
            .child(view().flex_1().child(caption(t.file_early))),
    );
    match dest {
        Dest::Folder(p) => {
            row = row.child(
                text(p.display().to_string())
                    .truncate()
                    .text_color(theme::muted())
                    .text_size(px(12.)),
            )
        }
        Dest::Continuous => {
            row = row.child(caption(if paired && lazy {
                t.file_lazy
            } else if paired {
                t.file_ready_drag
            } else {
                t.file_pending_drag
            }))
        }
        Dest::Application => row = row.child(caption(t.file_stage)),
        _ => {}
    }
    row
}

fn drag_handle(t: &'static Strings, paths: Vec<std::path::PathBuf>) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .py(px(8.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(theme::quiet_bg())
        .child(
            text(format!("⠿  {}", t.file_drag))
                .text_color(theme::accent())
                .text_size(px(13.)),
        )
        .on_pan_start(move |_: &PanEvent| native_drag::start(paths.clone()))
}

fn panel(s: &Snapshot, id: &str, t: &'static Strings, dispatch: &Dispatcher) -> View {
    let ready = s.diagnostics.get(id).is_some_and(|d| d.files);
    let status = s.transfers.get(id);
    if !ready && status.is_none() {
        return view();
    }
    let dispatch = dispatch.clone();
    let id = id.to_owned();
    let send = move |act| dispatch(Command::File(id.clone(), act));
    let mut box_view = view().flex_col().gap(px(8.)).py(px(12.));
    if let Some(f) = status {
        let n = f.number;
        let phase = match f.phase {
            Phase::Preparing => t.file_preparing,
            Phase::Waiting => t.file_waiting,
            Phase::Deferred => t.file_deferred,
            Phase::Incoming => t.file_incoming,
            Phase::Sending => t.file_sending,
            Phase::Receiving => t.file_receiving,
            Phase::Verifying => t.file_verifying,
            Phase::Done => t.file_done,
            Phase::Failed if f.disk_full => t.disk_full,
            Phase::Failed => t.file_failed,
            Phase::Copied => t.file_copied,
        };
        let mut buttons = view().flex_row().gap(px(6.));
        if f.phase == Phase::Incoming {
            let accept = send.clone();
            buttons = buttons.child(action(t.file_accept, Kind::Primary, move || {
                accept(Act::Accept(n))
            }));
        }
        if let Some(path) = f.received.first().cloned() {
            box_view = box_view.child(drag_handle(t, f.received.clone()));
            let copy = send.clone();
            buttons = buttons
                .child(action(t.file_reveal, Kind::Quiet, move || {
                    drop(reveal_path(path.clone()));
                }))
                .child(action(t.file_copy, Kind::Quiet, move || copy(Act::Copy(n))));
        }
        let ended = matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied);
        let cancel = send.clone();
        buttons = buttons.child(action(
            if ended { t.file_dismiss } else { t.dev_cancel },
            Kind::Quiet,
            move || cancel(Act::Cancel(n)),
        ));
        let moving = matches!(f.phase, Phase::Sending | Phase::Receiving);
        if f.count > 0 {
            box_view = box_view.child(
                text(f.name.clone())
                    .text_color(theme::ink())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(13.))
                    .truncate(),
            );
            let progress = if moving {
                format!(
                    "{} / {} · {}%",
                    size(f.done),
                    size(f.total),
                    f.done * 100 / f.total.max(1)
                )
            } else {
                size(f.total)
            };
            box_view = box_view.child(caption(format!(
                "{phase} · {} {} · {progress}",
                f.count, t.file_items
            )));
        } else {
            box_view = box_view.child(caption(phase));
        }
        if moving {
            let ratio = f.done as f32 / f.total.max(1) as f32;
            box_view = box_view.child(
                view()
                    .flex_row()
                    .h(px(5.))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .child(view().flex_grow(ratio).bg(theme::accent()))
                    .child(view().flex_grow(1. - ratio).bg(theme::segment_track())),
            );
        }
        box_view = box_view.child(buttons);
        if !ended || !ready {
            return box_view;
        }
    }
    let pick = |label, folder, kind| {
        let choose = send.clone();
        action(label, kind, move || {
            let choose = choose.clone();
            let dialog = if folder {
                OpenDialog::folders()
            } else {
                OpenDialog::files()
            };
            spawn(async move {
                if let Ok(Some(paths)) = pick_paths(dialog.multiple(true)).await
                    && !paths.is_empty()
                {
                    choose(Act::Send(paths));
                }
            });
        })
    };
    let paste = send.clone();
    let buttons = view()
        .flex_row()
        .flex_wrap()
        .gap(px(8.))
        .child(pick(t.file_pick, false, Kind::Quiet))
        .child(pick(t.file_folder, true, Kind::Quiet))
        .child(action(t.file_paste, Kind::Quiet, move || paste(Act::Paste)));
    box_view.child(caption(t.file_drop)).child(buttons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::{Device, Diagnostics, Edge, LanguagePref, State, Transfer};
    use std::sync::{Arc, Mutex};
    static LOG: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn FilesFixture() -> impl IntoElement {
        let mut s = Snapshot {
            language: LanguagePref::ZhHans,
            ..Default::default()
        };
        for id in ["Studio", "Laptop"] {
            s.devices.push(Device {
                id: id.into(),
                name: format!("Desktop {id}"),
                os: "macos".into(),
                edge: Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![],
                trusted: true,
                state: State::Connected,
                jitter_ms: 0,
                effective_hz: 500,
                rtt_ms: None,
                sharing: true,
                controlling: false,
            });
            s.diagnostics.insert(
                id.into(),
                Diagnostics {
                    files: true,
                    ..Default::default()
                },
            );
        }
        s.transfers.insert(
            "Laptop".into(),
            Transfer {
                number: 23,
                phase: Phase::Incoming,
                count: 1,
                name: "hello.txt".into(),
                ..Default::default()
            },
        );
        s.options.direct_files = Some("Studio".into());
        let state = signal(s);
        app_window().id("main").content(move || {
            page(
                state,
                Arc::new(|c| LOG.lock().unwrap().push(c)),
                None,
                || {},
                || {},
            )
        })
    }

    #[test]
    fn file_controls_bind_the_selected_peer_and_offer() {
        let mut config = EngineConfig::new(windowed_root::<FilesFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("文件传输").unwrap();
        app.drop_files("Desktop Studio", vec!["file:///tmp/hello.txt".into()])
            .unwrap();
        app.press("发送剪贴板文件").unwrap();
        app.press("桌面").unwrap();
        app.press("连续拖放").unwrap();
        app.press("接收").unwrap();
        app.press("直接复制与拖放 >> nth=0").unwrap();
        assert!(
            matches!(LOG.lock().unwrap().as_slice(),[Command::File(a,Act::Drop(paths)),Command::File(b,Act::Paste),Command::SetDropDestination(e,Dest::Desktop),Command::SetDropDestination(g,Dest::Continuous),Command::File(c,Act::Accept(23)),Command::SetDirectFiles(d,true)] if g==a && e==a && d==c && a=="Studio" && a==b && c=="Laptop" && paths.len()==1)
        );
    }
}
