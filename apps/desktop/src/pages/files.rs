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
pub use island::{IslandController, format_shortcut, install_island, shortcut_recorder_with};
use nsh_base::button;
use nsh_core::{
    element::{desktop::MenuItem, reveal_path},
    file_dialog::FileDialog,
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
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.)
    } else {
        format!("{:.2} GB", n as f64 / 1073741824.)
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
    let recording = signal(false);
    let stable_state = computed(move || state.with(Snapshot::without_live_telemetry));
    page_shell(view().child(dynamic(move || {
        let s = stable_state.get();
        let t = crate::i18n::strings(crate::i18n::current(s.language));
        let island_subtitle = if island.as_ref().is_some_and(|i| i.has_conflict()) {
            t.island_shortcut_conflict
        } else {
            t.island_desc
        };
        let island_menu_send = dispatch.clone();
        let island_card = group()
            .child(crate::ui::setting_row(
                t.island_title,
                island_subtitle,
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(island::shortcut_recorder(
                        recording,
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
                            items.push(MenuItem::new(t.island_shortcut_reset).on_select(
                                move || {
                                    reset(Command::SetIslandShortcut(
                                        DEFAULT_ISLAND_SHORTCUT.to_owned(),
                                    ))
                                },
                            ));
                            let clear = island_menu_send.clone();
                            items.push(MenuItem::new(t.island_shortcut_clear).on_select(
                                move || clear(Command::SetIslandShortcut(String::new())),
                            ));
                            crate::ui::open_popup_menu(items);
                        },
                    )),
            ))
            .child(crate::ui::line())
            .child(island_destination(&s, t, &dispatch));
        let edge_drag_dispatch = dispatch.clone();
        let edge_drop_card = group().child(crate::ui::setting_row(
            t.file_edge_drop_title,
            t.file_edge_drop_desc,
            crate::ui::toggle_switch(
                t.file_edge_drop_title,
                s.options.edge_drag_drop,
                move |on| edge_drag_dispatch(Command::SetEdgeDragDrop(on)),
            ),
        ));
        let mut content = view()
            .flex_col()
            .gap(px(16.))
            .child(crate::ui::page_header(crate::ui::FILES, t.file_files, ""))
            .child(edge_drop_card)
            .child(island_card);
        let mut peers: Vec<_> = s
            .devices
            .iter()
            .filter(|d| {
                d.trusted
                    && (s.diagnostics.get(&d.id).is_some_and(|diag| diag.files)
                        || s.transfers.contains_key(&d.id))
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
            let online = matches!(peer.state, rikka_session::State::Connected);
            let status_label = if online {
                t.dev_status_connected
            } else {
                t.dev_status_offline
            };
            let mut card = group().child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .pt(px(14.))
                    .pb(px(10.))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(crate::ui::glyph(crate::ui::DEVICES, 16., theme::accent()))
                            .child(
                                text(peer.name.clone())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::ink())
                                    .text_size(px(14.))
                                    .truncate(),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(crate::ui::dot(online))
                            .child(caption(status_label)),
                    ),
            );
            let has_panel = s.diagnostics.get(&peer.id).is_some_and(|d| d.files)
                || s.transfers.contains_key(&peer.id);
            if has_panel {
                card = card
                    .child(panel(&s, &peer.id, t, &dispatch))
                    .child(crate::ui::line());
            }
            let confirm_files = s.options.confirm_files.contains(&peer.id);
            let confirm_dispatch = dispatch.clone();
            let confirm_target = peer.id.clone();
            card = card.child(crate::ui::setting_row(
                t.file_confirm_title,
                t.file_confirm_desc,
                crate::ui::toggle_switch(t.file_confirm_title, confirm_files, move |on| {
                    confirm_dispatch(Command::SetConfirmFiles(confirm_target.clone(), on))
                }),
            ));
            if s.options.edge_drag_drop {
                card = card
                    .child(crate::ui::line())
                    .child(destination(&s, &peer.id, t, &dispatch));
            }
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
    let dest =
        s.options
            .drop_destinations
            .get(id)
            .cloned()
            .unwrap_or(if s.options.edge_drag_drop {
                Dest::Continuous
            } else {
                Dest::Downloads
            });
    let lazy = s.diagnostics.get(id).is_some_and(|d| d.lazy_files);
    let paired = s.diagnostics.get(id).is_some_and(|d| d.continuous);
    let current_label: String = match &dest {
        Dest::Downloads => t.file_downloads.to_owned(),
        Dest::Desktop => t.file_desktop.to_owned(),
        Dest::Application => t.file_app.to_owned(),
        Dest::Continuous => t.file_continuous.to_owned(),
        Dest::Folder(p) => p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(t.file_choose)
            .to_owned(),
    };
    let subtitle: Option<String> = match &dest {
        Dest::Folder(p) => Some(p.display().to_string()),
        Dest::Application => Some(t.file_stage.to_owned()),
        Dest::Continuous => {
            let state = if paired && lazy {
                t.file_lazy
            } else if paired {
                t.file_ready_drag
            } else {
                t.file_pending_drag
            };
            Some(format!("{state} {}", t.file_early))
        }
        Dest::Downloads | Dest::Desktop => None,
    };
    let id = id.to_owned();
    let tx = dispatch.clone();
    let picker = button()
        .accessibility_label(t.file_destination)
        .on_press(move || {
            let select = |d: Dest| {
                let tx = tx.clone();
                let id = id.clone();
                move || tx(Command::SetDropDestination(id.clone(), d.clone()))
            };
            let tx_folder = tx.clone();
            let id_folder = id.clone();
            let menu = vec![
                MenuItem::new(t.file_downloads)
                    .checked(dest == Dest::Downloads)
                    .on_select(select(Dest::Downloads)),
                MenuItem::new(t.file_desktop)
                    .checked(dest == Dest::Desktop)
                    .on_select(select(Dest::Desktop)),
                MenuItem::new(t.file_choose)
                    .checked(matches!(dest, Dest::Folder(_)))
                    .on_select(move || {
                        let tx = tx_folder.clone();
                        let id = id_folder.clone();
                        spawn(async move {
                            if let Ok(Some(path)) = FileDialog::new().open_folder().await {
                                tx(Command::SetDropDestination(id, Dest::Folder(path)));
                            }
                        });
                    }),
                MenuItem::new(t.file_app)
                    .checked(dest == Dest::Application)
                    .on_select(select(Dest::Application)),
                MenuItem::new(t.file_continuous)
                    .checked(dest == Dest::Continuous)
                    .on_select(select(Dest::Continuous)),
            ];
            crate::ui::open_popup_menu(menu);
        })
        .child(crate::ui::select_pill(format!("{current_label}  ⌄")));

    let mut left = view()
        .flex_1()
        .min_w(px(140.))
        .flex_col()
        .gap(px(2.))
        .child(
            text(t.file_destination)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        );
    if let Some(sub) = subtitle {
        left = left.child(caption(sub));
    }
    view()
        .w_full()
        .min_h(px(46.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(left)
        .child(picker)
}

fn island_destination(s: &Snapshot, t: &'static Strings, dispatch: &Dispatcher) -> View {
    let dest = match &s.options.island_destination {
        Dest::Downloads | Dest::Desktop | Dest::Folder(_) => s.options.island_destination.clone(),
        Dest::Application | Dest::Continuous => Dest::Downloads,
    };
    let current_label: String = match &dest {
        Dest::Downloads => t.file_downloads.to_owned(),
        Dest::Desktop => t.file_desktop.to_owned(),
        Dest::Folder(p) => p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(t.file_choose)
            .to_owned(),
        Dest::Application | Dest::Continuous => t.file_downloads.to_owned(),
    };
    let subtitle: Option<String> = match &dest {
        Dest::Folder(p) => Some(p.display().to_string()),
        _ => None,
    };
    let tx = dispatch.clone();
    let picker = button()
        .accessibility_label(t.island_dest_title)
        .on_press(move || {
            let select = |d: Dest| {
                let tx = tx.clone();
                move || tx(Command::SetIslandDestination(d.clone()))
            };
            let tx_folder = tx.clone();
            let menu = vec![
                MenuItem::new(t.file_downloads)
                    .checked(dest == Dest::Downloads)
                    .on_select(select(Dest::Downloads)),
                MenuItem::new(t.file_desktop)
                    .checked(dest == Dest::Desktop)
                    .on_select(select(Dest::Desktop)),
                MenuItem::new(t.file_choose)
                    .checked(matches!(dest, Dest::Folder(_)))
                    .on_select(move || {
                        let tx = tx_folder.clone();
                        spawn(async move {
                            if let Ok(Some(path)) = FileDialog::new().open_folder().await {
                                tx(Command::SetIslandDestination(Dest::Folder(path)));
                            }
                        });
                    }),
            ];
            crate::ui::open_popup_menu(menu);
        })
        .child(crate::ui::select_pill(format!("{current_label}  ⌄")));

    let mut left = view()
        .flex_1()
        .min_w(px(140.))
        .flex_col()
        .gap(px(2.))
        .child(
            text(t.island_dest_title)
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        );
    if let Some(sub) = subtitle {
        left = left.child(caption(sub));
    }
    view()
        .w_full()
        .min_h(px(46.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(left)
        .child(picker)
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
    let mut box_view = view().flex_col().gap(px(10.)).pb(px(14.));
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
        let mut transfer_card = view()
            .w_full()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(9.))
            .bg(theme::pin_bg())
            .border_1()
            .border_color(theme::card_border());
        let mut buttons = view().flex_row().flex_wrap().gap(px(8.));
        if f.phase == Phase::Incoming {
            let accept = send.clone();
            buttons = buttons.child(action(t.file_accept, Kind::Primary, move || {
                accept(Act::Accept(n))
            }));
        }
        let ended = matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied);
        let moving = matches!(f.phase, Phase::Sending | Phase::Receiving);
        if f.count > 0 {
            transfer_card = transfer_card.child(
                text(f.name.clone())
                    .text_color(theme::ink())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(13.5))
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
            transfer_card = transfer_card.child(caption(format!(
                "{phase} · {} {} · {progress}",
                f.count, t.file_items
            )));
        } else {
            transfer_card = transfer_card.child(caption(phase));
        }
        if moving {
            let ratio = f.done as f32 / f.total.max(1) as f32;
            transfer_card = transfer_card.child(
                view()
                    .flex_row()
                    .h(px(5.))
                    .rounded(px(3.))
                    .overflow_hidden()
                    .child(view().flex_grow(ratio).bg(theme::accent()))
                    .child(view().flex_grow(1. - ratio).bg(theme::segment_track())),
            );
        }
        if let Some(path) = f.received.first().cloned() {
            transfer_card = transfer_card.child(drag_handle(t, f.received.clone()));
            let copy = send.clone();
            buttons = buttons
                .child(action(t.file_reveal, Kind::Quiet, move || {
                    drop(reveal_path(path.clone()));
                }))
                .child(action(t.file_copy, Kind::Quiet, move || copy(Act::Copy(n))));
        }
        let cancel = send.clone();
        buttons = buttons.child(action(
            if ended { t.file_dismiss } else { t.dev_cancel },
            Kind::Quiet,
            move || cancel(Act::Cancel(n)),
        ));
        transfer_card = transfer_card.child(buttons);
        box_view = box_view.child(transfer_card);
        if !ended || !ready {
            return box_view;
        }
    }
    let pick = |label, folder, kind| {
        let choose = send.clone();
        action(label, kind, move || {
            let choose = choose.clone();
            spawn(async move {
                let picked = if folder {
                    FileDialog::new().open_folders().await
                } else {
                    FileDialog::new().open_files().await
                };
                if let Ok(paths) = picked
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
        .justify_center()
        .gap(px(8.))
        .child(pick(t.file_pick, false, Kind::Primary))
        .child(pick(t.file_folder, true, Kind::Quiet))
        .child(action(t.file_paste, Kind::Quiet, move || paste(Act::Paste)));
    let drop_surface = view()
        .w_full()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .py(px(16.))
        .rounded(px(9.))
        .bg(theme::pin_bg())
        .border_1()
        .border_color(theme::card_border())
        .child(caption(t.file_drop))
        .child(buttons);
    box_view.child(drop_surface)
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
                app_version: None,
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
        app.press("跨屏拖放的落点 >> nth=1").unwrap();
        app.choose_menu_item("保存到「桌面」").unwrap();
        app.press("跨屏拖放的落点 >> nth=1").unwrap();
        app.choose_menu_item("连续跨屏拖放").unwrap();
        app.press("接收").unwrap();
        app.press("接收文件前需要确认 >> nth=0").unwrap();
        assert!(
            matches!(LOG.lock().unwrap().as_slice(),[Command::File(a,Act::Drop(paths)),Command::File(b,Act::Paste),Command::SetDropDestination(e,Dest::Desktop),Command::SetDropDestination(g,Dest::Continuous),Command::File(c,Act::Accept(23)),Command::SetConfirmFiles(d,true)] if g==a && e==a && d==c && a=="Studio" && a==b && c=="Laptop" && paths.len()==1)
        );
    }
}
