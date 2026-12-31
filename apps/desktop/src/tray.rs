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
use rikka_session::{Command, ShareState, Snapshot, State};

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

fn ddc_port_label(code: u16, t: &i18n::Strings) -> String {
    match code {
        15..=16 => format!("DP {}", code - 14),
        17..=18 => format!("HDMI {}", code - 16),
        27 => "USB-C".into(),
        n => format!("{} 0x{n:02X}", t.port_prefix),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TrayDdcSwitch {
    label: String,
    peer: String,
    screen: String,
    generation: u64,
}

fn ready_ddc_switches(s: &Snapshot, t: &i18n::Strings) -> Vec<TrayDdcSwitch> {
    let mut switches = Vec::new();
    for screen in &s.local_displays {
        for peer in s
            .devices
            .iter()
            .filter(|d| d.trusted && d.state == State::Connected)
        {
            let Some(plan) = s.panels.get(&peer.id) else {
                continue;
            };
            let Some(link) = plan.links.iter().find(|l| l.local == screen.id) else {
                continue;
            };
            if link.elsewhere {
                continue;
            }
            let Some(remote) = peer.displays.iter().find(|d| d.id == link.remote) else {
                continue;
            };
            let mismatch = matches!(
                (&screen.probe.fingerprint, &remote.probe.fingerprint),
                (Some(a), Some(b)) if a != b
            );
            if mismatch {
                continue;
            }
            let Some(generation) = s.diagnostics.get(&peer.id).map(|d| d.generation) else {
                continue;
            };
            let (Some(here), Some(there)) = (link.wiring.here, link.wiring.there) else {
                continue;
            };
            if s.grants.get(&(peer.id.clone(), link.local.clone())) != Some(&true) {
                continue;
            }
            let (device, port) = if link.on_peer {
                (t.panel_here, here)
            } else {
                (peer.name.as_str(), there)
            };
            switches.push(TrayDdcSwitch {
                label: format!("{} {} · {}", t.switch_ddc, device, ddc_port_label(port, t)),
                peer: peer.id.clone(),
                screen: link.local.clone(),
                generation,
            });
            break;
        }
    }
    switches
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
    cursor_locked: bool,
    lock_counts: (usize, usize),
    lock_warnings: Vec<String>,
    share_enabled: bool,
    pending_files: bool,
    ddc_switches: Vec<TrayDdcSwitch>,
    presets: Vec<(String, bool, Option<u8>, usize)>,
    switch_pending: bool,
    window_busy: bool,
    has_rules: bool,
    automation_paused: bool,
    automation_message: Option<String>,
    window_message: Option<String>,
    switch_message: Option<String>,
    conflicts: Vec<u8>,
    island_enabled: bool,
    island_open: bool,
    island_shortcut: String,
}

pub(crate) fn lock_messages(s: &Snapshot, t: &i18n::Strings) -> Vec<String> {
    use rikka_session::LockResult::*;
    s.lock_results
        .iter()
        .filter_map(|(id, status)| {
            let label = match status {
                Confirmed => return None,
                Denied => t.lock_denied,
                Failed => t.lock_failed,
                Unconfirmed => t.lock_unknown,
                Legacy => t.lock_legacy,
                Pending => t.lock_pending,
            };
            let name = if id.is_empty() {
                &s.name
            } else {
                s.devices
                    .iter()
                    .find(|d| d.id == *id)
                    .map_or(id, |d| &d.name)
            };
            Some(format!("{name} · {label}"))
        })
        .collect()
}
impl TrayKey {
    fn from_snapshot(
        s: &Snapshot,
        lang: i18n::Lang,
        conflicts: Vec<u8>,
        island_open: bool,
    ) -> Self {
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
            cursor_locked: s.options.cursor_locked,
            lock_counts: s
                .devices
                .iter()
                .filter(|d| d.trusted && d.state == State::Connected)
                .fold((1, 1), |(n, total), d| {
                    (
                        n + usize::from(
                            s.diagnostics.get(&d.id).and_then(|d| d.remote_lock) != Some(false),
                        ),
                        total + 1,
                    )
                }),
            lock_warnings: lock_messages(s, t),
            share_enabled: s.share_enabled,
            pending_files,
            ddc_switches: ready_ddc_switches(s, t),
            presets,
            switch_pending: s.switch_status == rikka_session::SwitchStatus::Pending,
            window_busy: s.window_status == rikka_session::WindowStatus::Busy,
            has_rules: !s.options.rules.is_empty(),
            automation_paused: s.options.automation_paused,
            automation_message: crate::pages::automation::message(s, t),
            window_message: window_message(s, t),
            switch_message: switch_message(s, t),
            conflicts,
            island_enabled: s.options.island_enabled,
            island_open,
            island_shortcut: s.options.island_shortcut.clone(),
        }
    }
}

pub fn install(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    island: crate::pages::files::IslandController,
    open_window: impl Fn() + Clone + 'static,
    show_files: impl Fn() + Clone + 'static,
    show_updates: impl Fn() + Clone + 'static,
) {
    desktop::set_quit_mode(QuitMode::Explicit);
    desktop::on_reopen(open_window.clone());

    // NSH unregisters shortcuts with their reactive owner. Only rerun
    // registration when the set of usable bindings actually changes.
    let bindings = computed(move || {
        state.with(|s| {
            s.shortcuts
                .iter()
                .filter(|(name, _)| s.scenes.contains_key(*name))
                .map(|(name, slot)| (name.clone(), *slot))
                .collect::<Vec<_>>()
        })
    });
    let conflicts = signal(Vec::<u8>::new());
    let shortcut_gen = std::rc::Rc::new(std::cell::Cell::new(0_u64));
    let send = dispatch.clone();
    effect(move || {
        let my_gen = shortcut_gen.get().wrapping_add(1);
        shortcut_gen.set(my_gen);
        conflicts.set(Vec::new());
        for (name, slot) in bindings.get() {
            let send = send.clone();
            let gen_ref = shortcut_gen.clone();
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
                if !answer.await && gen_ref.get() == my_gen {
                    conflicts.update(|v| v.push(slot));
                }
            });
        }
    });

    // Only rebuild the native system tray when visible tray fields actually change.
    // Rebuilding on unrelated snapshot updates (e.g. RTT metrics or transfer bytes)
    // dismisses open tray menus and invalidates menu item callbacks on macOS/Windows.
    let tray_key = computed(move || {
        let conflicts_val = conflicts.get();
        let island_open = island.is_open();
        state.with(|s| {
            TrayKey::from_snapshot(s, i18n::current(s.language), conflicts_val, island_open)
        })
    });

    effect(move || {
        let key = tray_key.get();
        let s = state.get_untracked();
        let lang = key.lang;
        let t = i18n::strings(lang);
        let pending = key.pending_files;
        let summary = key.summary.clone();

        let toggle_label = if s.share_enabled {
            t.tray_pause
        } else {
            t.tray_resume
        };
        let toggle_next = !s.share_enabled;
        let toggle_dispatch = dispatch.clone();
        let resume_all_dispatch = dispatch.clone();

        let lock_dispatch = dispatch.clone();
        let lock_all_dispatch = dispatch.clone();
        let paused = s.options.all_paused;
        let cursor_locked = s.options.cursor_locked;
        let show_files = show_files.clone();
        let open_item = open_window.clone();
        let primary_item = if paused {
            MenuItem::new(t.resume_all)
                .disabled(!s.ready || s.service_stopped)
                .on_select(move || resume_all_dispatch(Command::SetAllPaused(false)))
        } else {
            MenuItem::new(toggle_label)
                .disabled(!s.ready || s.service_stopped)
                .on_select(move || toggle_dispatch(Command::SetShareEnabled(toggle_next)))
        };
        let mut menu = vec![
            MenuItem::new(summary.clone()).disabled(true),
            MenuItem::new(t.tray_open).on_select(open_item),
            MenuItem::separator(),
            primary_item,
            MenuItem::new(t.tray_lock_cursor)
                .checked(cursor_locked)
                .disabled(!s.ready || s.service_stopped || paused || !s.share_enabled)
                .on_select(move || lock_dispatch(Command::SetCursorLock(!cursor_locked))),
        ];
        for warning in &key.lock_warnings {
            menu.push(MenuItem::new(warning.clone()).disabled(true));
        }
        let (n, total) = key.lock_counts;
        if total > 1 {
            let title = if n == total {
                format!("{} ({total})", t.tray_lock_all)
            } else {
                format!("{} ({n}/{total})", t.lock_available)
            };
            menu.push(
                MenuItem::new(title)
                    .disabled(!s.ready || s.service_stopped)
                    .on_select(move || lock_all_dispatch(Command::LockAllPeers)),
            );
        }
        let dynamic_pos = menu.len();
        menu.push(MenuItem::separator());
        if key.island_enabled {
            let base = if key.island_open {
                t.island_hide
            } else {
                t.island_show
            };
            let label = if key.island_shortcut.is_empty() {
                base.to_owned()
            } else {
                format!(
                    "{base} ({})",
                    crate::pages::files::format_shortcut(&key.island_shortcut, s.os == "macos")
                )
            };
            menu.push(MenuItem::new(label).on_select(move || island.toggle()));
        }
        if pending {
            menu.push(MenuItem::new(t.file_incoming).on_select(show_files));
        }
        if let Some(version) = crate::updates::notice() {
            menu.push(
                MenuItem::new(format!("{} · {version}", t.new_release))
                    .on_select(show_updates.clone()),
            );
        }
        menu.push(MenuItem::separator());
        menu.push(MenuItem::new(t.tray_quit).on_select(|| {
            crate::stop_network();
            desktop::quit();
        }));
        if !key.ddc_switches.is_empty() {
            let busy = s.switch_status == rikka_session::SwitchStatus::Pending;
            for item in key.ddc_switches.iter().rev() {
                if let Some(plan) = s.panels.get(&item.peer).cloned() {
                    let cmd = Command::Monitor {
                        generation: item.generation,
                        peer: item.peer.clone(),
                        expected: plan,
                        screen: item.screen.clone(),
                        grant: None,
                    };
                    let send = dispatch.clone();
                    menu.insert(
                        dynamic_pos,
                        MenuItem::new(item.label.clone())
                            .disabled(busy)
                            .on_select(move || send(cmd.clone())),
                    );
                }
            }
            menu.insert(dynamic_pos, MenuItem::separator());
        }
        if !s.presets.is_empty() {
            menu.insert(
                dynamic_pos,
                MenuItem::submenu(t.window_positions, window_items(&s, t, dispatch.clone())),
            );
            menu.insert(
                dynamic_pos,
                MenuItem::submenu(t.scene_apply, scene_items(&s, t, dispatch.clone()))
                    .disabled(s.switch_status == rikka_session::SwitchStatus::Pending),
            );
        }
        if !s.options.rules.is_empty() {
            menu.insert(
                dynamic_pos,
                crate::pages::automation::pause(&s, t, &dispatch),
            );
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
        let initial = TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false);

        // High-frequency diagnostic updates should not rebuild the tray menu.
        s.diagnostics.insert(
            "peer-1".into(),
            Diagnostics {
                generation: 2,
                files: true,
                ..Diagnostics::default()
            },
        );
        assert_eq!(
            TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false),
            initial
        );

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
        let active = TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false);
        assert_eq!(active, initial);
        s.transfers.get_mut("peer-1").unwrap().done = 800;
        assert_eq!(
            TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false),
            active
        );

        // Visible tray state changes (e.g. pause or incoming offer) must update the key.
        s.transfers.get_mut("peer-1").unwrap().phase = FilePhase::Incoming;
        assert_ne!(
            TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false),
            initial
        );
        s.transfers.clear();
        s.options.all_paused = true;
        assert_ne!(
            TrayKey::from_snapshot(&s, i18n::Lang::En, vec![], false),
            initial
        );
    }

    #[test]
    fn tray_key_exposes_direct_ddc_switch_without_presets() {
        let mut plan = rikka_session::PanelPlan::default();
        plan.links.push(rikka_session::PanelLink {
            local: "mac-1".into(),
            remote: "win-1".into(),
            on_peer: false,
            elsewhere: false,
            wiring: rikka_session::Wiring {
                here: Some(17),
                there: Some(15),
            },
            local_fingerprint: None,
            remote_fingerprint: None,
        });
        let mut s = Snapshot {
            ready: true,
            language: rikka_session::LanguagePref::ZhHans,
            local_displays: vec![rikka_session::DisplayInfo {
                id: "mac-1".into(),
                name: "TCL R32U81".into(),
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 2.0,
                primary: true,
                hidden: false,
                probe: Default::default(),
            }],
            devices: vec![rikka_session::Device {
                id: "peer-win".into(),
                name: "Tsuki".into(),
                os: "windows".into(),
                app_version: None,
                edge: rikka_session::Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![rikka_session::DisplayInfo {
                    id: "win-1".into(),
                    name: "TCL R32U81".into(),
                    x: 0,
                    y: 0,
                    width: 3840,
                    height: 2160,
                    scale: 1.5,
                    primary: true,
                    hidden: false,
                    probe: Default::default(),
                }],
                trusted: true,
                state: State::Connected,
                rtt_ms: None,
                jitter_ms: 0,
                effective_hz: 0,
                sharing: false,
                controlling: false,
            }],
            ..Snapshot::default()
        };
        s.panels.insert("peer-win".into(), plan);
        s.diagnostics.insert(
            "peer-win".into(),
            Diagnostics {
                generation: 3,
                ..Diagnostics::default()
            },
        );
        // Without bilateral grant, no switch item should appear.
        let ungranted = TrayKey::from_snapshot(&s, i18n::Lang::ZhHans, vec![], false);
        assert!(ungranted.ddc_switches.is_empty());

        // With bilateral grant, direct DDC switch appears even with zero presets.
        s.grants.insert(("peer-win".into(), "mac-1".into()), true);
        let ready = TrayKey::from_snapshot(&s, i18n::Lang::ZhHans, vec![], false);
        assert_eq!(ready.ddc_switches.len(), 1);
        assert_eq!(ready.ddc_switches[0].label, "切换输入源至 Tsuki · DP 1");
    }
}
