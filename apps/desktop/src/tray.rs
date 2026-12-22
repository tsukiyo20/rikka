//! System tray icon, dynamic status menu, and background lifecycle wiring.
use crate::pages::workspace::{
    key_label, scene_items, switch_message, window_items, window_message,
};
use crate::{i18n, pages::devices::Dispatcher, ui::BRAND};
use nsh_core::{
    desktop::QuitMode,
    element::{
        ImageSrc,
        desktop::{self, MenuItem, tray},
    },
    prelude::*,
};
use rikka_session::{Command, Edge, ShareConfig, ShareState, Snapshot, State};

fn status_line(s: &Snapshot, lang: i18n::Lang) -> String {
    let t = i18n::strings(lang);
    if !s.ready {
        return t.tray_initializing.into();
    }
    match &s.share_state {
        ShareState::Active(peer_id) => {
            let peer_name = s
                .devices
                .iter()
                .find(|d| d.id == *peer_id)
                .map(|d| d.name.as_str())
                .unwrap_or(t.nav_devices);
            format!("{} · {peer_name}", t.dev_status_connected)
        }
        ShareState::Paused => {
            if let Some(peer) = s
                .devices
                .iter()
                .find(|d| matches!(d.state, State::Connected))
            {
                format!("{} · {}", t.dev_status_connected, peer.name)
            } else {
                t.tray_paused_waiting.into()
            }
        }
        ShareState::Unavailable(_) => t.tray_unavailable.into(),
        ShareState::Idle => {
            if let Some(peer) = s
                .devices
                .iter()
                .find(|d| matches!(d.state, State::Connected))
            {
                format!("{} · {}", t.dev_status_connected, peer.name)
            } else {
                t.tray_waiting.into()
            }
        }
    }
}

pub fn install(
    state: Signal<Snapshot>,
    window_open: Signal<bool>,
    dispatch: Dispatcher,
    show_files: impl Fn() + Copy + 'static,
) {
    desktop::set_quit_mode(QuitMode::Explicit);
    desktop::on_reopen(move || window_open.set(true));

    // NSH unregisters shortcuts with their reactive owner. Only rerun
    // registration when the set of usable bindings actually changes.
    let bindings = computed(move || {
        let s = state.get();
        s.shortcuts
            .into_iter()
            .filter(|(name, _)| s.scenes.contains_key(name))
            .collect::<Vec<_>>()
    });
    let conflicts = signal(Vec::<u8>::new());
    let send = dispatch.clone();
    effect(move || {
        conflicts.set(Vec::new());
        for (name, slot) in bindings.get() {
            let send = send.clone();
            let answer =
                desktop::register_global_shortcut(&format!("ctrl+alt+shift+{slot}"), move || {
                    let s = state.get_untracked();
                    if s.shortcuts.get(&name) == Some(&slot)
                        && let Some(scene) = s.scenes.get(&name)
                    {
                        send(Command::SwitchPreset(scene.clone()));
                    }
                });
            spawn(async move {
                if !answer.await {
                    conflicts.update(|v| v.push(slot));
                }
            });
        }
    });

    effect(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let pending = crate::pages::files::pending(&s);
        let summary = if s.service_stopped {
            t.service_stopped.into()
        } else if s.permissions_unsaved {
            t.unsaved_grants.into()
        } else if s.options.all_paused {
            t.paused_all.into()
        } else if pending {
            t.file_incoming.to_owned()
        } else {
            status_line(&s, lang)
        };
        let cfg = s.share_config;

        let toggle_label = if s.share_enabled {
            t.tray_pause
        } else {
            t.tray_resume
        };
        let toggle_next = !s.share_enabled;
        let toggle_dispatch = dispatch.clone();

        let edge_item = |edge: Edge| {
            let d = dispatch.clone();
            MenuItem::new(i18n::edge_label(lang, edge))
                .checked(cfg.edge == edge)
                .on_select(move || d(Command::SetShareConfig(ShareConfig { edge, hz: cfg.hz })))
        };

        let hz_item = |label: &str, hz: u32| {
            let d = dispatch.clone();
            MenuItem::new(label)
                .checked(cfg.hz == hz)
                .on_select(move || d(Command::SetShareConfig(ShareConfig { edge: cfg.edge, hz })))
        };

        let pause = dispatch.clone();
        let paused = s.options.all_paused;
        let mut menu = vec![
            MenuItem::new(summary.clone()).disabled(true),
            MenuItem::new(if paused { t.resume_all } else { t.pause_all })
                .disabled(
                    !s.ready
                        || s.service_stopped
                        || s.review_permissions
                        || s.permissions_unsaved && paused,
                )
                .on_select(move || pause(Command::SetAllPaused(!paused))),
            MenuItem::new(toggle_label)
                .disabled(!s.ready || s.service_stopped || paused)
                .on_select(move || toggle_dispatch(Command::SetShareEnabled(toggle_next))),
            MenuItem::separator(),
            MenuItem::submenu(
                t.tray_default_edge,
                [
                    edge_item(Edge::Left),
                    edge_item(Edge::Right),
                    edge_item(Edge::Top),
                    edge_item(Edge::Bottom),
                ],
            ),
            MenuItem::submenu(
                t.tray_rate,
                [
                    hz_item(t.gen_lang_auto, 0),
                    hz_item("125 Hz", 125),
                    hz_item("250 Hz", 250),
                    hz_item("500 Hz", 500),
                    hz_item("1000 Hz", 1000),
                    hz_item("2000 Hz · β", 2000),
                    hz_item("4000 Hz · β", 4000),
                    hz_item("8000 Hz · β", 8000),
                ],
            ),
            MenuItem::separator(),
            MenuItem::new(if pending {
                t.file_incoming
            } else {
                t.file_files
            })
            .on_select(show_files),
            MenuItem::new(t.tray_open).on_select(move || window_open.set(true)),
            MenuItem::new(t.tray_quit).on_select(|| {
                crate::stop_network();
                desktop::quit();
            }),
        ];
        if !s.presets.is_empty() {
            menu.insert(
                2,
                MenuItem::submenu(t.window_positions, window_items(&s, t, dispatch.clone())),
            );
            menu.insert(
                2,
                MenuItem::submenu(t.scene_apply, scene_items(&s, t, dispatch.clone()))
                    .disabled(s.switch_status == rikka_session::SwitchStatus::Pending),
            );
        }
        if !s.options.rules.is_empty() {
            menu.insert(2, crate::pages::automation::pause(&s, t, &dispatch));
            if let Some(message) = crate::pages::automation::message(&s, t) {
                menu.insert(1, MenuItem::new(message).disabled(true));
            }
        }
        if let Some(message) = window_message(&s, t) {
            menu.insert(1, MenuItem::new(message).disabled(true));
        }
        if let Some(message) = switch_message(&s, t) {
            menu.insert(1, MenuItem::new(message).disabled(true));
        }
        for slot in conflicts.get() {
            menu.insert(
                1,
                MenuItem::new(format!("{} · {}", t.scene_conflict, key_label(slot))).disabled(true),
            );
        }
        desktop::set_tray(
            tray()
                .icon(ImageSrc::svg_markup(BRAND))
                .tooltip(format!("Rikka — {summary}"))
                .menu(menu),
        );
    });
}
