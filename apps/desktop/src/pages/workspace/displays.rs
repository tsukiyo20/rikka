//! Local display visibility, ownership and DDC status.
use super::{format_resolution, os_label};
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, group, line, pill, section_label},
};
use nsh_core::prelude::*;
use rikka_session::{Command, InputStatus, Snapshot, State};

use super::panels::{input_label, panel_menu, wiring_menu};
pub(super) fn section(s: &Snapshot, t: &'static i18n::Strings, dispatch: Dispatcher) -> View {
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
            _ if !matches!(disp.probe.input, InputStatus::Source(1..=255)) => t.ws_uncertain.into(),
            _ => t.ws_routed.into(),
        };
        sub.push_str(&format!(" · DDC {}", input_label(disp.probe.input, t)));
        if let Some((dev, link)) = panel {
            let remote = dev.displays.iter().find(|d| d.id == link.remote);
            let status = if dev.state == State::Connected {
                remote
                    .map(|d| input_label(d.probe.input, t))
                    .unwrap_or_else(|| t.ddc_unknown.into())
            } else {
                t.ddc_unknown.into()
            };
            sub.push_str(&format!(" · {} {status}", os_label(&dev.os)));
        }
        let mut controls = view().flex_row().gap(px(6.)).items_center();
        if let Some(menu) = wiring_menu(s, disp, t, dispatch.clone()) {
            controls = controls.child(menu);
        }
        if let Some(menu) = panel_menu(s, disp, t, dispatch.clone()) {
            controls = controls.child(menu)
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
                .child(
                    view()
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
                        .child(caption(sub)),
                )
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
        .child(
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .child(section_label(t.ws_section_local_displays))
                .child(action(t.ddc_refresh, Kind::Quiet, crate::monitors::refresh)),
        )
        .child(disp_group)
        .child(caption(t.ws_local_displays_hint))
}
