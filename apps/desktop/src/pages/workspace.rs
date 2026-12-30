//! Assemble the workspace without owning panel, gesture or preset logic.
mod audio;
mod canvas;
mod devices;
mod displays;
mod panels;
mod presets;

use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{caption, group, page_shell, page_title, section_label, toggle_switch},
};
use crate::{
    theme,
    ui::{Kind, action, dot},
};
use devices::relay_row;
use nsh_core::prelude::*;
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
    // Link telemetry ticks must not tear down native buttons or pan recognizers.
    let state = computed(move || state.with(Snapshot::without_live_telemetry));
    let canvas = canvas::CanvasState::new();
    let picker = presets::Picker::new();
    let panel_editor = panels::PanelEditor::new();
    let audio_expanded = signal(false);
    let kvm_recording = signal(false);
    let details = signal(false);

    dynamic(move || {
        let s = state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
        let mut messages = view().flex_col().items_center().gap(px(3.));
        if let Some(message) = window_message(&s, t) {
            messages = messages.child(caption(message));
        }
        if let Some(message) = switch_message(&s, t) {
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
        if !details.get() {
            let count = trusted
                .iter()
                .filter(|d| matches!(d.state, rikka_session::State::Connected))
                .count();
            let send = dispatch.clone();
            let header = view()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(picker.header(&s, t, dispatch.clone()))
                .child(action(t.ws_details, Kind::Quiet, move || details.set(true)));
            let mut content = view()
                .flex_col()
                .w_full()
                .px(px(24.))
                .pt(px(6.))
                .pb(px(16.))
                .gap(px(12.))
                .items_center()
                .child(header);
            let open = open_devices.clone();
            let status = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(14.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(theme::surface())
                .border_1()
                .border_color(theme::card_border())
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
            let quick_bar = if trusted.is_empty() {
                None
            } else {
                panels::quick_bar(&s, t, dispatch.clone(), panel_editor, kvm_recording)
            };
            content = content.child(canvas.card(
                &s,
                &trusted,
                lang,
                dispatch.clone(),
                details,
                quick_bar.is_some(),
            ));
            if trusted.is_empty() {
                content = content.child(action(t.ws_go_pair, Kind::Primary, open_devices.clone()));
            } else {
                content = content.child(caption(t.ws_subtitle));
                if let Some(bar) = quick_bar {
                    content = content.child(bar);
                }
                if let Some(audio_card) = audio::card(&s, t, audio_expanded, dispatch.clone()) {
                    content = content.child(audio_card);
                }
            }
            content = content.child(status);
            if let ShareState::Unavailable(stage) = &s.share_state {
                #[cfg(target_os = "macos")]
                let needs_settings = matches!(stage, rikka_session::InputFailure::Permission);
                #[cfg(not(target_os = "macos"))]
                let needs_settings = false;
                if needs_settings {
                    content = content.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(caption(t.input_issue(stage)))
                            .child(action(
                                t.settings,
                                Kind::Quiet,
                                super::setup::open_access_settings,
                            )),
                    );
                } else {
                    content = content.child(caption(t.input_issue(stage)));
                }
            }
            let mut root = view()
                .relative()
                .flex_1()
                .child(scroll().flex_1().child(content.child(messages)));
            if let Some(modal) = picker.prompt(&s, t, dispatch.clone()) {
                root = root.child(modal);
            }
            if let Some(modal) = panels::modal_overlay(&s, t, dispatch.clone(), panel_editor) {
                root = root.child(modal);
            }
            return root.into_element();
        }
        let placement_section =
            devices::placement(&trusted, lang, dispatch.clone(), open_devices.clone());

        let mut body = view()
            .flex_col()
            .gap(px(20.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(t.ws_details))
                    .child(action(t.ws_done, Kind::Primary, move || details.set(false))),
            )
            .child(messages)
            .child(canvas::toolbar(&s, t, dispatch.clone()));
        if !s.presets.is_empty() {
            body = body.child(super::automation::card(&s, t, dispatch.clone()));
        }
        if !s.local_displays.is_empty() {
            body = body.child(displays::section(&s, t, dispatch.clone(), panel_editor));
        }

        body = body.child(
            view()
                .flex_col()
                .gap(px(8.))
                .child(section_label(t.ws_section_devices))
                .child(placement_section),
        );

        let mut root = view().relative().flex_1().child(page_shell(
            body.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_quick))
                    .child(group().child(relay_row(&s, t, dispatch.clone()))),
            ),
        ));
        if let Some(modal) = panels::modal_overlay(&s, t, dispatch.clone(), panel_editor) {
            root = root.child(modal);
        }
        root.into_element()
    })
}

#[cfg(test)]
mod tests;
