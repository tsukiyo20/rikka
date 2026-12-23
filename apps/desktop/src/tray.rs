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
                format!("{} · {}", t.input_paused, peer.name)
            } else {
                t.tray_paused_waiting.into()
            }
        }
        ShareState::Unavailable(stage) => t.input_issue(stage).into(),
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayKey {
    lang: i18n::Lang,
    summary: String,
    ready: bool,
    service_stopped: bool,
    review_permissions: bool,
    permissions_unsaved: bool,
    all_paused: bool,
    share_enabled: bool,
    share_edge: Edge,
    share_hz: u32,
    pending_files: bool,
    presets: Vec<(String, bool, Option<u8>, usize)>,
    switch_pending: bool,
    window_busy: bool,
    has_rules: bool,
    automation_paused: bool,
    automation_message: Option<String>,
    window_message: Option<String>,
    switch_message: Option<String>,
    conflicts: Vec<u8>,
}

impl TrayKey {
    fn from_snapshot(s: &Snapshot, lang: i18n::Lang, conflicts: Vec<u8>) -> Self {
        let t = i18n::strings(lang);
        let pending_files = crate::pages::files::pending(s);
        let summary = if s.service_stopped {
            t.service_stopped.into()
        } else if s.permissions_unsaved {
            t.unsaved_grants.into()
        } else if s.options.all_paused {
            t.paused_all.into()
        } else if pending_files {
            t.file_incoming.to_owned()
        } else {
            status_line(s, lang)
        };
        let presets = s
            .presets
            .iter()
            .map(|name| {
                (
                    name.clone(),
                    s.scenes.contains_key(name),
                    s.shortcuts.get(name).copied(),
                    s.remembered.get(name).copied().unwrap_or_default(),
                )
            })
            .collect();
        Self {
            lang,
            summary,
            ready: s.ready,
            service_stopped: s.service_stopped,
            review_permissions: s.review_permissions,
            permissions_unsaved: s.permissions_unsaved,
            all_paused: s.options.all_paused,
            share_enabled: s.share_enabled,
            share_edge: s.share_config.edge,
            share_hz: s.share_config.hz,
            pending_files,
            presets,
            switch_pending: s.switch_status == rikka_session::SwitchStatus::Pending,
            window_busy: s.window_status == rikka_session::WindowStatus::Busy,
            has_rules: !s.options.rules.is_empty(),
            automation_paused: s.options.automation_paused,
            automation_message: crate::pages::automation::message(s, t),
            window_message: window_message(s, t),
            switch_message: switch_message(s, t),
            conflicts,
        }
    }
}

pub fn install(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_window: impl Fn() + Clone + 'static,
    show_files: impl Fn() + Clone + 'static,
) {
    desktop::set_quit_mode(QuitMode::Explicit);
    desktop::on_reopen(open_window.clone());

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

    // Only rebuild the native system tray when visible tray fields actually change.
    // Rebuilding on unrelated snapshot updates (e.g. RTT metrics or transfer bytes)
    // dismisses open tray menus and invalidates menu item callbacks on macOS/Windows.
    let tray_key = computed(move || {
        let s = state.get();
        TrayKey::from_snapshot(&s, i18n::current(s.language), conflicts.get())
    });

    effect(move || {
        let key = tray_key.get();
        let s = state.get_untracked();
        let lang = key.lang;
        let t = i18n::strings(lang);
        let pending = key.pending_files;
        let summary = key.summary.clone();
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
        let show_files = show_files.clone();
        let open_item = open_window.clone();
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
            MenuItem::new(t.tray_open).on_select(open_item),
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
        for slot in &key.conflicts {
            menu.insert(
                1,
                MenuItem::new(format!("{} · {}", t.scene_conflict, key_label(*slot)))
                    .disabled(true),
            );
        }
        let icon = tray()
            .icon(ImageSrc::svg_markup(BRAND))
            .tooltip(format!("Rikka — {summary}"))
            .menu(menu);
        #[cfg(windows)]
        let icon = {
            let open_click = open_window.clone();
            icon.on_click(move |_| open_click())
        };
        desktop::set_tray(icon);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rikka_session::{Diagnostics, FilePhase, Transfer};

    #[test]
    fn tray_key_ignores_diagnostics_and_transfer_progress_updates() {
        let mut s = Snapshot {
            ready: true,
            language: rikka_session::LanguagePref::En,
            ..Snapshot::default()
        };
        let initial = TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]);

        // High-frequency diagnostic updates should not rebuild the tray menu.
        s.diagnostics.insert(
            "peer-1".into(),
            Diagnostics {
                generation: 2,
                files: true,
                ..Diagnostics::default()
            },
        );
        assert_eq!(TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]), initial);

        // Ongoing file transfer progress should not rebuild the tray menu.
        s.transfers.insert(
            "peer-1".into(),
            Transfer {
                number: 1,
                name: "archive.zip".into(),
                count: 1,
                total: 1000,
                done: 200,
                phase: FilePhase::Sending,
                ..Transfer::default()
            },
        );
        let active = TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]);
        assert_eq!(active, initial);
        s.transfers.get_mut("peer-1").unwrap().done = 800;
        assert_eq!(TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]), active);

        // Visible tray state changes (e.g. pause or incoming offer) must update the key.
        s.transfers.get_mut("peer-1").unwrap().phase = FilePhase::Incoming;
        assert_ne!(TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]), initial);
        s.transfers.clear();
        s.options.all_paused = true;
        assert_ne!(TrayKey::from_snapshot(&s, i18n::Lang::En, vec![]), initial);
    }
}
