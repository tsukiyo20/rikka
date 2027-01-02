//! Local display visibility, ownership and DDC status.
use super::{format_resolution, os_label};
use crate::{
    i18n,
    monitors::external::{self, DeviceIcon, ExternalDevice},
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, ghost_button, glyph, group, line, pill, section_label},
};
use nsh_core::prelude::*;
use rikka_session::{Command, InputStatus, Snapshot, State};

use super::panels::{PanelEditor, input_label_for_display, trigger};
use nsh_core::element::desktop::MenuItem;
fn external_chip(
    dev: ExternalDevice,
    port_label: String,
    current_port: u16,
    t: &'static i18n::Strings,
) -> impl IntoElement {
    let active = dev.port == current_port;
    let screen_id = dev.display_id.clone();
    let target_port = dev.port;
    let icon_fg = if active {
        theme::accent()
    } else {
        theme::ink()
    };
    let label = dev.label.clone();
    let confirm_msg = format!("{label} · {port_label}\n{}", t.ws_source_note);
    ghost_button(
        label.clone(),
        view()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .px(px(11.))
            .py(px(6.))
            .rounded(px(999.))
            .bg(if active {
                theme::accent_tint()
            } else {
                theme::surface()
            })
            .border_1()
            .border_color(if active {
                theme::accent()
            } else {
                theme::card_border()
            })
            .child(glyph(dev.icon.svg(), 15., icon_fg))
            .child(
                text(label)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active {
                        theme::accent()
                    } else {
                        theme::ink()
                    }),
            )
            .child(
                text(port_label)
                    .text_size(px(11.))
                    .text_color(theme::muted()),
            ),
        move || {
            if !active {
                let (screen_id, confirm_msg) = (screen_id.clone(), confirm_msg.clone());
                spawn(async move {
                    if crate::ui::confirm_dialog(
                        t.ws_confirm.into(),
                        confirm_msg,
                        t.ws_switch,
                        Some(t.dev_cancel),
                        Kind::Primary,
                    )
                    .await
                    {
                        crate::monitors::switch_input_async(screen_id, current_port, target_port);
                    }
                });
            }
        },
    )
}

/// Compact Workspace home strip for one-click switching to tagged external consoles/devices
/// (e.g. Nintendo Switch 2, PlayStation 5). Hidden completely when no external devices are tagged.
pub(super) fn external_bar(
    s: &Snapshot,
    t: &'static i18n::Strings,
    ext_rev: Signal<u64>,
) -> Option<View> {
    let _ = ext_rev.get();
    let mut chips = Vec::new();
    for disp in &s.local_displays {
        let InputStatus::Source(current_port @ 1..=255) = disp.probe.input else {
            continue;
        };
        for dev in external::for_display(&disp.id) {
            let port_label = input_label_for_display(disp, InputStatus::Source(dev.port), t);
            chips.push(external_chip(dev, port_label, current_port, t));
        }
    }
    if chips.is_empty() {
        return None;
    }
    let mut row = view().flex_row().flex_wrap().items_center().gap(px(8.));
    for chip in chips {
        row = row.child(chip);
    }
    Some(
        view()
            .w_full()
            .flex_col()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(12.))
            .bg(theme::surface())
            .border_1()
            .border_color(theme::card_border())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(glyph(crate::ui::MONITOR_SWITCH, 14., theme::muted()))
                    .child(
                        text(t.ext_devices_title)
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::muted()),
                    ),
            )
            .child(row),
    )
}

pub(super) fn section(
    s: &Snapshot,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
    editor: PanelEditor,
    ext_rev: Signal<u64>,
) -> View {
    let _ = ext_rev.get();
    let visible_count = s.local_displays.iter().filter(|d| !d.hidden).count();
    let mut disp_group = group();
    for (idx, disp) in s.local_displays.iter().enumerate() {
        if idx > 0 {
            disp_group = disp_group.child(line());
        }
        let disp_id = disp.id.clone();
        let next_hidden = !disp.hidden;
        let disp_dispatch = dispatch.clone();
        let can_hide = disp.hidden || visible_count > 1;
        let mut sub = format!(
            "{}{}",
            format_resolution(disp, &s.os),
            if disp.primary {
                format!(" · {}", t.ws_primary_display)
            } else {
                String::new()
            }
        );
        sub.push_str(&super::dimensions(disp));
        let panel = s.panel(&disp.id);
        let inferred = s
            .inferred_inputs
            .get(&disp.id)
            .and_then(|id| s.devices.iter().find(|dev| dev.id == *id))
            .and_then(|dev| s.matching_display(disp, dev).map(|remote| (dev, remote)));
        let status = match (panel, inferred) {
            (Some((dev, link)), _) if link.on_peer => format!("{} {}", t.panel_inactive, dev.name),
            (Some((_, link)), _) if link.elsewhere => {
                format!("{} {}", t.panel_inactive, t.other_device)
            }
            (_, Some((dev, _))) => format!("{} {}", t.ws_inferred, dev.name),
            (Some((_, link)), _) if link.other_input_selected(disp.probe.input) => {
                if disp.hidden {
                    t.ws_other_input.into()
                } else {
                    t.ws_uncertain.into()
                }
            }
            _ if disp.hidden => t.ws_excluded.into(),
            (None, _)
                if disp.probe.input == InputStatus::NoReply
                    && s.devices.iter().any(|dev| {
                        dev.trusted
                            && dev.state != State::Connected
                            && s.matching_display(disp, dev).is_some()
                    }) =>
            {
                t.ws_shared_unknown.into()
            }
            (Some(_), _) if !matches!(disp.probe.input, InputStatus::Source(1..=255)) => {
                t.ws_uncertain.into()
            }
            (Some(_), _) => t.panel_here.into(),
            _ => t.ws_routed.into(),
        };
        if matches!(disp.probe.input, InputStatus::Source(1..=255)) {
            sub.push_str(&format!(
                " · {}",
                input_label_for_display(disp, disp.probe.input, t)
            ));
        }
        if let Some((dev, link)) = panel
            && dev.state == State::Connected
            && let Some(remote) = dev.displays.iter().find(|d| d.id == link.remote)
            && matches!(remote.probe.input, InputStatus::Source(1..=255))
        {
            sub.push_str(&format!(
                " · {} {}",
                os_label(&dev.os),
                input_label_for_display(remote, remote.probe.input, t)
            ));
        }
        let mut controls = view().flex_row().gap(px(6.)).items_center();
        let tagged = external::for_display(&disp.id);
        if let InputStatus::Source(current_port @ 1..=255) = disp.probe.input {
            let screen_id = disp.id.clone();
            let inputs = crate::monitors::profiles::known_inputs_for(
                disp.probe.vendor.as_deref(),
                disp.probe.model.as_deref().or(Some(disp.name.as_str())),
            );
            controls = controls.child(action(t.switch_input, Kind::Quiet, move || {
                let mut items: Vec<MenuItem> = inputs
                    .iter()
                    .map(|(code, label)| {
                        let code = *code;
                        let screen_id = screen_id.clone();
                        let display_label = match external::get(&screen_id, code) {
                            Some(ext) => format!("{} · {label}", ext.label),
                            None => label.clone(),
                        };
                        MenuItem::new(display_label)
                            .checked(code == current_port)
                            .disabled(code == current_port)
                            .on_select(move || {
                                crate::monitors::switch_input_async(
                                    screen_id.clone(),
                                    current_port,
                                    code,
                                );
                            })
                    })
                    .collect();
                items.push(MenuItem::separator());
                let tag_submenus: Vec<MenuItem> = inputs
                    .iter()
                    .map(|(code, label)| {
                        let code = *code;
                        let existing = external::get(&screen_id, code);
                        let mut presets: Vec<MenuItem> = DeviceIcon::ALL
                            .iter()
                            .map(|&icon| {
                                let screen_id = screen_id.clone();
                                MenuItem::new(icon.default_label())
                                    .checked(existing.as_ref().is_some_and(|e| e.icon == icon))
                                    .on_select(move || {
                                        external::set(screen_id.clone(), code, icon, None);
                                        ext_rev.update(|v| *v = v.wrapping_add(1));
                                    })
                            })
                            .collect();
                        if existing.is_some() {
                            let screen_id = screen_id.clone();
                            presets.push(MenuItem::separator());
                            presets.push(MenuItem::new(t.ext_clear_tag).on_select(move || {
                                external::clear(&screen_id, code);
                                ext_rev.update(|v| *v = v.wrapping_add(1));
                            }));
                        }
                        MenuItem::submenu(label.clone(), presets)
                    })
                    .collect();
                items.push(MenuItem::submenu(t.ext_tag_port, tag_submenus));
                crate::ui::open_popup_menu(items);
            }));
        }
        if let Some(btn) = trigger(s, disp, t, editor) {
            controls = controls.child(btn);
        }
        let mut info_col = view()
            .flex_1()
            .flex_col()
            .gap(px(2.))
            .child(
                text(disp.name.clone())
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if disp.hidden {
                        theme::muted()
                    } else {
                        theme::ink()
                    }),
            )
            .child(caption(status))
            .child(caption(sub));
        if !tagged.is_empty()
            && let InputStatus::Source(current_port @ 1..=255) = disp.probe.input
        {
            let mut chip_row = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .pt(px(6.));
            for dev in tagged {
                let port_label = input_label_for_display(disp, InputStatus::Source(dev.port), t);
                chip_row = chip_row.child(external_chip(dev, port_label, current_port, t));
            }
            info_col = info_col.child(chip_row);
        }
        disp_group = disp_group.child(
            view()
                .w_full()
                .min_h(px(44.))
                .py(px(8.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(info_col)
                .child(if panel.is_some() {
                    controls.into_element()
                } else if let Some((dev, remote)) = inferred {
                    let peer = dev.id.clone();
                    let target = remote.id.clone();
                    controls
                        .child(action(t.ws_confirm_owner, Kind::Quiet, move || {
                            disp_dispatch(Command::ConfigurePanel {
                                peer: peer.clone(),
                                screen: disp_id.clone(),
                                target: Some((target.clone(), true)),
                            })
                        }))
                        .into_element()
                } else if can_hide {
                    controls
                        .child(action(
                            if disp.hidden {
                                t.ws_show_display
                            } else {
                                t.ws_hide_display
                            },
                            Kind::Quiet,
                            move || {
                                disp_dispatch(Command::SetDisplayHidden {
                                    peer_id: None,
                                    display_id: disp_id.clone(),
                                    hidden: next_hidden,
                                })
                            },
                        ))
                        .into_element()
                } else {
                    controls.child(pill(t.ws_keep_primary)).into_element()
                }),
        );
    }
    view()
        .flex_col()
        .gap(px(8.))
        .child(section_label(t.ws_section_local_displays))
        .child(disp_group)
        .child(caption(t.ws_local_displays_hint))
}
