//! System tray icon, dynamic status menu, and background lifecycle wiring.
use crate::{i18n, pages::devices::Dispatcher, ui::BRAND};
use nsh_core::{
    desktop::QuitMode,
    element::{
        ImageSrc,
        desktop::{self, MenuItem, tray},
    },
    prelude::*,
};
use orvyn_session::{Command, Edge, ShareConfig, ShareState, Snapshot, State};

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

pub fn install(state: Signal<Snapshot>, window_open: Signal<bool>, dispatch: Dispatcher) {
    desktop::set_quit_mode(QuitMode::Explicit);
    desktop::on_reopen(move || window_open.set(true));

    effect(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let summary = status_line(&s, lang);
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

        desktop::set_tray(
            tray()
                .icon(ImageSrc::svg_markup(BRAND))
                .tooltip(format!("Orvyn — {summary}"))
                .menu([
                    MenuItem::new(summary).disabled(true),
                    MenuItem::new(toggle_label)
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
                    MenuItem::new(t.tray_open).on_select(move || window_open.set(true)),
                    MenuItem::new(t.tray_quit).on_select(desktop::quit),
                ]),
        );
    });
}
