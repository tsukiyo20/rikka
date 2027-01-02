//! Assemble the workspace without owning panel, gesture or preset logic.
mod audio;
mod canvas;
mod devices;
mod displays;
mod panels;
mod presets;
mod quick;
mod status;
pub(super) mod transfers;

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

fn compact_height() -> bool {
    nsh_core::element::window().height.0 < 600.
}

fn control_mark(icon: &'static str) -> View {
    view()
        .w(px(32.))
        .h(px(32.))
        .rounded(px(10.))
        .bg(theme::accent_tint())
        .items_center()
        .justify_center()
        .child(crate::ui::glyph(icon, 19., theme::accent()))
}

fn section(label: &'static str, content: Option<View>) -> View {
    let Some(content) = content else {
        return view();
    };
    view()
        .w_full()
        .flex_col()
        .gap(px(if compact_height() { 4. } else { 8. }))
        .child(
            view().pl(px(3.)).child(
                text(label)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::ink()),
            ),
        )
        .child(content)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tour {
    Waiting,
    Ready,
    Done,
}
impl Tour {
    fn advance(self, s: &Snapshot) -> Self {
        if self == Self::Done {
            return self;
        }
        if !s
            .devices
            .iter()
            .any(|d| quick::can_control(s, d) && !d.hidden)
        {
            return Self::Waiting;
        }
        if !s.devices.iter().any(|d| d.controlling) {
            return Self::Ready;
        }
        if self == Self::Ready
            && !s.receiving_input
            && s.devices
                .iter()
                .any(|d| d.controlling && !d.hidden && quick::can_control(s, d))
        {
            Self::Done
        } else {
            Self::Waiting
        }
    }
}

pub fn page(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    // Link telemetry ticks must not tear down native buttons or pan recognizers.
    let live = state;
    let state = computed(move || live.with(super::selectors::workspace));
    let canvas_state = computed(move || live.with(super::selectors::workspace_canvas));
    let audio_state = computed(move || live.with(super::selectors::workspace_audio));
    let canvas = canvas::CanvasState::new(live);
    let picker = presets::Picker::new();
    let panel_editor = panels::PanelEditor::new();
    let ext_rev = signal(0u64);
    let kvm_recording = signal(false);
    let waking: Signal<std::collections::BTreeSet<String>> = signal(Default::default());
    let details = signal(
        use_context::<super::sharing::Preferences>().is_some_and(|prefs| {
            let requested = prefs.display.get_untracked();
            if requested {
                prefs.display.set(false);
            }
            requested
        }),
    );

    let requested_row =
        use_context::<super::sharing::Preferences>().and_then(|prefs| prefs.take_display_target());
    let requested_row = signal(requested_row);
    let tour = use_context::<super::sharing::Preferences>().map(|prefs| prefs.tour);
    let progress = signal(Tour::Waiting);
    if let Some(tour) = tour {
        effect(move || {
            if !tour.get() {
                progress.set(Tour::Waiting);
                return;
            }
            let prev = progress.get_untracked();
            if prev == Tour::Done {
                return;
            }
            let next = state.with(|s| prev.advance(s));
            if prev != next {
                progress.set(next);
            }
        });
    }
    let place = dispatch.clone();
    let main_dispatch = dispatch.clone();
    let quick_dispatch = dispatch.clone();
    let audio_dispatch = dispatch.clone();
    let picker_dispatch = dispatch.clone();
    let panel_dispatch = dispatch.clone();
    let details_dispatch = dispatch.clone();
    let open_devices_main = open_devices.clone();
    let open_devices_details = open_devices.clone();

    let transfer_dispatch = dispatch.clone();
    let header_send = dispatch.clone();
    let manage = open_devices.clone();
    let prefs = use_context::<super::sharing::Preferences>();
    let add = move || {
        if let Some(prefs) = prefs {
            prefs.add()
        } else {
            manage()
        }
    };
    let last_switch = signal(state.get_untracked().switch_status);
    let overview_body = view()
        .flex_col()
        .w_full()
        .px(px(24.))
        .pt(px(6.))
        .pb(px(16.))
        .gap(|| px(if compact_height() { 6. } else { 12. }))
        .items_center()
        .child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(picker.header(&s, t, header_send.clone(), details))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(if s.devices.iter().any(|d| d.trusted) {
                            view().child(action(t.ws_add, Kind::Quiet, add.clone()))
                        } else {
                            view()
                        })
                        .child(
                            if s.ready
                                && !s.service_stopped
                                && !s.options.all_paused
                                && s.devices.iter().any(|d| {
                                    d.trusted && d.state == rikka_session::State::Connected
                                })
                            {
                                let lock_send = header_send.clone();
                                view().child(crate::ui::route_button(
                                    t.tray_lock_all,
                                    crate::ui::LOCK,
                                    move || {
                                        let lock_send = lock_send.clone();
                                        spawn(async move {
                                            if crate::ui::confirm_dialog(
                                                t.tray_lock_all.into(),
                                                t.ws_lock_scope.into(),
                                                t.tray_lock_all,
                                                Some(t.dev_cancel),
                                                Kind::Primary,
                                            )
                                            .await
                                            {
                                                lock_send(Command::LockAllPeers)
                                            }
                                        });
                                    },
                                ))
                            } else {
                                view()
                            },
                        )
                        .child(quick::menu(&s, t, header_send.clone())),
                )
        }))
        .child(dynamic(move || {
            let s = state.get();
            let banner = status::banner(&s, waking, dispatch.clone(), open_devices.clone());
            let Some(tour) = tour.filter(|t| t.get()) else {
                return banner;
            };
            let t = i18n::strings(i18n::current(s.language));
            let ready = s.devices.iter().any(|d| quick::can_control(&s, d));
            let crossed = progress.get() == Tour::Done;
            let tip = if crossed {
                t.guide_more
            } else if ready {
                t.guide_edge
            } else {
                t.share_status_idle
            };
            let mut banner = banner;
            if !crossed && ready {
                let lang = i18n::current(s.language);
                for d in s
                    .devices
                    .iter()
                    .filter(|d| quick::can_control(&s, d) && !d.hidden)
                {
                    use rikka_session::Edge::*;
                    let id = d.id.clone();
                    let send = place.clone();
                    banner = banner.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                text(format!("{} · {}", d.name, t.place_peer))
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(theme::ink()),
                            )
                            .child(crate::ui::segmented(
                                &[Left, Right, Top, Bottom].map(|e| (i18n::edge_short(lang, e), e)),
                                d.edge,
                                move |edge| send(Command::SetPeerEdge(id.clone(), edge)),
                            )),
                    );
                }
            }
            banner.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(view().flex_1().child(caption(tip)))
                    .child(action(t.ws_done, Kind::Quiet, move || tour.set(false))),
            )
        }))
        .child(dynamic(move || {
            let s = canvas_state.get();
            let lang = i18n::current(s.language);
            let t = i18n::strings(lang);
            let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
            let has_quick = !s.panels.is_empty()
                || trusted
                    .iter()
                    .any(|d| d.state == rikka_session::State::Connected);
            let card = view()
                .flex_col()
                .w_full()
                .bg(theme::surface())
                .rounded(px(14.))
                .border_1()
                .border_color(theme::card_border())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .pt(px(4.))
                        .child(canvas::shortcuts(&s, t, main_dispatch.clone()))
                        .child(view().flex_1())
                        .child(crate::ui::ghost_button(
                            t.ws_details,
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .rounded(px(8.))
                                .px(px(9.))
                                .h(px(30.))
                                .hover(|v| v.bg(theme::quiet_hover_bg()))
                                .child(crate::ui::glyph(crate::ui::SLIDERS, 14., theme::muted()))
                                .child(
                                    text(t.ws_details)
                                        .text_size(px(12.))
                                        .text_color(theme::ink()),
                                ),
                            move || details.set(true),
                        )),
                );
            if trusted.is_empty() {
                return card.child(
                    view()
                        .h(px(260.))
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(14.))
                        .child(crate::ui::glyph(crate::ui::RADIO, 34., theme::accent()))
                        .child(
                            text(t.ws_no_peers_title)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink())
                                .text_size(px(16.)),
                        )
                        .child(caption(t.dev_searching_line1))
                        .child(action(
                            t.ws_go_pair,
                            Kind::Primary,
                            open_devices_main.clone(),
                        )),
                );
            }
            card.child(canvas.card(
                &s,
                &trusted,
                lang,
                main_dispatch.clone(),
                details,
                panel_editor,
                has_quick,
            ))
            .child(if compact_height() || tour.is_some_and(|t| t.get()) {
                view()
            } else {
                view()
                    .items_center()
                    .pb(px(12.))
                    .px(px(12.))
                    .child(caption(t.ws_subtitle))
            })
        }))
        .child(transfers::strip(live, transfer_dispatch))
        .child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            if !s.devices.iter().any(|d| d.trusted) {
                return view();
            }
            let mut section = section(
                t.ws_monitors,
                panels::quick_bar(&s, t, quick_dispatch.clone(), panel_editor),
            );
            if last_switch.get_untracked() != s.switch_status {
                last_switch.set(s.switch_status);
                if s.switch_status != rikka_session::SwitchStatus::Idle
                    && !nsh_core::element::reduce_motion()
                {
                    let lift = animated_value(2.);
                    crate::ui::spring_bounce(lift, 2., 0., 0.05);
                    section = section.bind_translate_y(&lift);
                }
            }
            section
        }))
        .child(dynamic(move || {
            let s = audio_state.get();
            let t = i18n::strings(i18n::current(s.language));
            if !s.devices.iter().any(|d| d.trusted) {
                return view();
            }
            section(t.ws_audio, audio::card(&s, live, t, audio_dispatch.clone()))
        }))
        .child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            displays::external_bar(&s, t, ext_rev).unwrap_or_else(view)
        }));

    let overview_scroll = scroll().flex_1().child(overview_body);

    view()
        .relative()
        .flex_1()
        .child(dynamic(move || {
            if !details.get() {
                return overview_scroll.clone().into_element();
            }
            let s = state.get();
            let lang = i18n::current(s.language);
            let t = i18n::strings(lang);
            let trusted: Vec<&Device> = s.devices.iter().filter(|d| d.trusted).collect();
            let finder = requested_row
                .get_untracked()
                .map(|_| super::sharing::Finder::mounted(requested_row));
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
            let placement_section = devices::placement(
                &trusted,
                lang,
                details_dispatch.clone(),
                open_devices_details.clone(),
            );
            let mut body = view()
                .flex_col()
                .gap(px(20.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(page_title(t.ws_details))
                        .child(action(t.ws_done, Kind::Primary, move || {
                            requested_row.set(None);
                            details.set(false)
                        })),
                )
                .child(messages)
                .child(canvas::toolbar(&s, t, details_dispatch.clone()))
                .child(super::automation::card(&s, t, details_dispatch.clone()));
            if !s.local_displays.is_empty() {
                body = body.child(displays::section(
                    &s,
                    t,
                    details_dispatch.clone(),
                    panel_editor,
                    ext_rev,
                ));
            }
            if !s.panels.is_empty() {
                let send = details_dispatch.clone();
                body = body.child(group().child(crate::ui::setting_row(
                    t.kvm_shortcut_title,
                    t.kvm_shortcut_desc,
                    crate::pages::files::shortcut_recorder_with(
                        kvm_recording,
                        s.options.kvm_shortcut.clone(),
                        s.os == "macos",
                        t.kvm_shortcut_title,
                        t,
                        move |v| send(Command::SetKvmShortcut(v)),
                    ),
                )));
            }
            body = body.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_devices))
                    .child(placement_section),
            );
            let body = body.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.ws_section_quick))
                    .child(group().child(relay_row(&s, t, details_dispatch.clone()))),
            );
            if let Some(finder) = finder {
                finder.display_page(body)
            } else {
                page_shell(body).into_element()
            }
        }))
        .child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            picker
                .prompt(&s, t, picker_dispatch.clone())
                .unwrap_or_else(|| view().into_element())
        }))
        .child(dynamic(move || {
            let s = state.get();
            let t = i18n::strings(i18n::current(s.language));
            panels::modal_overlay(
                &s,
                t,
                panel_dispatch.clone(),
                panel_editor,
                kvm_recording,
                ext_rev,
            )
            .unwrap_or_else(|| view().into_element())
        }))
}

#[cfg(test)]
mod interaction_tests;
#[cfg(test)]
mod tests;
