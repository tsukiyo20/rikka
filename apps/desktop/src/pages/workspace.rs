//! Assemble the workspace without owning panel, gesture or preset logic.
mod canvas;
mod devices;
mod displays;
mod panels;
mod presets;

use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{caption, group, line, page_shell, page_title, section_label, setting_row, toggle_switch},
};
use devices::relay_row;
use nsh_core::prelude::*;
use presets::preset_row;
pub(crate) use presets::{key_label, scene_items, switch_message, window_items, window_message};
use rikka_session::{Command, Device, DisplayInfo, ShareState, Snapshot};

fn os_label(os: &str) -> &'static str {
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "LAN",
    }
}

/// Backing resolution can differ from native panel resolution on scaled displays.
fn format_resolution(d: &DisplayInfo, os: &str) -> String {
    if os == "windows" {
        return format!("{}×{}", d.width, d.height);
    }
    let scale = if d.scale > 0.1 { d.scale } else { 1.0 };
    let phys_w = (d.width as f32 * scale).round() as i32;
    let phys_h = (d.height as f32 * scale).round() as i32;
    if (scale - 1.0).abs() > 0.05 {
        format!("≈{phys_w}×{phys_h} · {scale:.1}x")
    } else {
        format!("{phys_w}×{phys_h}")
    }
}

fn dimensions(d: &DisplayInfo) -> String {
    let mut detail = String::new();
    if let Some((w, h)) = d.oriented_mm() {
        let inches = f64::from(w).hypot(f64::from(h)) / 25.4;
        detail.push_str(&format!(" · ≈{inches:.1}″ · {w}×{h} mm"));
    }
    if let Some(angle) = d.probe.rotation {
        detail.push_str(&format!(" · {angle}°"));
    }
    detail
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    // Link samples must not recreate the native pan recognizer during a drag.
    let state = computed(move || {
        let mut s = state.get();
        for d in &mut s.devices {
            d.rtt_ms = None;
            d.jitter_ms = 0;
            d.effective_hz = 0;
        }
        s
    });
    let canvas = canvas::CanvasState::new();
    let draft = signal(String::new());

    page_shell(view().child(dynamic(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
        let topology_card = canvas.card(&s, &trusted, lang, dispatch.clone());
        let placement_section = devices::placement(
            &trusted,
            &s.positions(),
            lang,
            dispatch.clone(),
            open_devices.clone(),
        );
        let status_text = match &s.share_state {
            ShareState::Active(_) => t.share_status_active.to_owned(),
            ShareState::Idle => t.share_status_idle.to_owned(),
            ShareState::Paused => t.share_status_paused.to_owned(),
            ShareState::Unavailable(msg) => msg.clone(),
        };
        let toggle_dispatch = dispatch.clone();

        let mut body = view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(t.nav_workspace))
                    .child(caption(t.ws_subtitle)),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(preset_row(&s, t, draft, dispatch.clone()))
                    .child(section_label(t.ws_section_topology))
                    .child(topology_card),
            );
        if !s.presets.is_empty() {
            body = body.child(super::automation::card(&s, t, dispatch.clone()));
        }
        if let Some(message) = window_message(&s, t) {
            body = body.child(caption(message));
        }
        if let Some(message) = switch_message(&s, t) {
            body = body.child(caption(message));
        }
        if !s.notice.is_empty() {
            body = body.child(caption(s.notice.clone()));
        }
        if !s.local_displays.is_empty() {
            body = body.child(displays::section(&s, t, dispatch.clone()));
        }

        body = body.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.ws_section_devices))
                .child(placement_section),
        );

        body.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.ws_section_quick))
                .child(
                    group()
                        .child(relay_row(&s, t, dispatch.clone()))
                        .child(line())
                        .child(setting_row(
                            t.ws_auto_share,
                            status_text,
                            toggle_switch(t.ws_auto_share, s.share_enabled, move |enabled| {
                                toggle_dispatch(Command::SetShareEnabled(enabled))
                            }),
                        )),
                ),
        )
    })))
}

#[cfg(test)]
mod tests;
