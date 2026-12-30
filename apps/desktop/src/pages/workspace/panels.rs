//! Shared monitor pairing, input port wiring, and DDC/CI switching UI.
use super::format_resolution;
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{
        Kind, action, action_button, caption, group, line, menu_picker, modal, segmented_owned,
        toggle_switch,
    },
};
use nsh_core::{element::desktop::MenuItem, prelude::*};
use rikka_session::{
    Command, Device, DisplayInfo, InputStatus, PanelEdit, PanelLink, PanelPlan, Snapshot, State,
    SwitchStatus,
};

#[derive(Clone, Copy)]
pub(super) struct PanelEditor(Signal<Option<String>>);

impl PanelEditor {
    pub(super) fn new() -> Self {
        Self(signal(None))
    }

    pub(super) fn open(self, screen_id: String) {
        self.0.set(Some(screen_id));
        crate::monitors::refresh();
    }

    pub(super) fn close(self) {
        self.0.set(None);
    }

    fn current(self) -> Option<String> {
        self.0.get()
    }
}

pub(super) fn input_label(status: InputStatus, t: &i18n::Strings) -> String {
    use InputStatus::*;
    match status {
        Source(n @ 15..=16) => format!("DP {}", n - 14),
        Source(n @ 17..=18) => format!("HDMI {}", n - 16),
        Source(27) => "USB-C".into(),
        Source(n) => format!("{} 0x{n:02X}", t.port_prefix),
        Unsupported => t.ddc_unsupported.into(),
        NoReply => t.ddc_no_reply.into(),
        Unknown => t.ddc_unknown.into(),
    }
}

struct LinkedPanel<'a> {
    peer: &'a Device,
    plan: &'a PanelPlan,
    link: &'a PanelLink,
    readings: [InputStatus; 2],
    conflict: bool,
    swap: bool,
    generation: Option<u64>,
    permission: Option<bool>,
}

fn find_linked<'a>(s: &'a Snapshot, screen: &'a DisplayInfo) -> Option<LinkedPanel<'a>> {
    for peer in s.devices.iter().filter(|d| d.trusted) {
        let Some(plan) = s.panels.get(&peer.id) else {
            continue;
        };
        let Some(link) = plan.links.iter().find(|l| l.local == screen.id) else {
            continue;
        };
        let remote = peer
            .displays
            .iter()
            .find(|d| d.id == link.remote && peer.state == State::Connected);
        let readings = [
            screen.probe.input,
            remote.map_or(InputStatus::Unknown, |d| d.probe.input),
        ];
        let conflict = !link.elsewhere
            && readings
                .iter()
                .any(|&r| link.wiring.conflicts(r, link.on_peer));
        let swap = peer.state == State::Connected
            && !s.devices.iter().any(|d| d.controlling)
            && plan.can_swap(&s.local_displays, &peer.displays);
        let mismatch = matches!(
            (&screen.probe.fingerprint, remote.and_then(|d| d.probe.fingerprint.as_ref())),
            (Some(a), Some(b)) if a != b
        );
        let generation = s
            .diagnostics
            .get(&peer.id)
            .filter(|_| remote.is_some() && !link.elsewhere && !mismatch)
            .map(|d| d.generation);
        let permission = s
            .grants
            .get(&(peer.id.clone(), link.local.clone()))
            .copied();
        return Some(LinkedPanel {
            peer,
            plan,
            link,
            readings,
            conflict,
            swap,
            generation,
            permission,
        });
    }
    None
}

fn has_peer_displays(s: &Snapshot) -> bool {
    s.devices
        .iter()
        .any(|d| d.trusted && !d.displays.is_empty())
}

fn has_matching_peer<'a>(s: &'a Snapshot, screen: &DisplayInfo) -> Option<&'a Device> {
    s.devices
        .iter()
        .find(|d| d.trusted && s.matching_display(screen, d).is_some())
}

fn dynamic_action(
    label: String,
    kind: Kind,
    disabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    action_button(label, kind, disabled, press)
}

fn short_peer_name(name: &str) -> &str {
    name.strip_suffix(".local").unwrap_or(name)
}

fn switch_button(
    linked: &LinkedPanel<'_>,
    t: &'static i18n::Strings,
    busy: bool,
    dispatch: Dispatcher,
) -> Option<impl IntoElement> {
    let generation = linked.generation?;
    let (Some(here), Some(there)) = (linked.link.wiring.here, linked.link.wiring.there) else {
        return None;
    };
    if linked.permission != Some(true) {
        return None;
    }
    let (device, port) = if linked.link.on_peer {
        (t.panel_here, here)
    } else {
        (short_peer_name(&linked.peer.name), there)
    };
    let label = format!(
        "{} {} · {}",
        t.switch_ddc,
        device,
        input_label(InputStatus::Source(port), t)
    );
    let cmd = Command::Monitor {
        generation,
        peer: linked.peer.id.clone(),
        expected: linked.plan.clone(),
        screen: linked.link.local.clone(),
        grant: None,
    };
    Some(dynamic_action(label, Kind::Primary, busy, move || {
        dispatch(cmd.clone());
    }))
}

/// Compact quick-action bar shown on the main Workspace canvas view when a shared monitor
/// is linked, automatically detected, or ready to be configured.
pub(super) fn quick_bar(
    s: &Snapshot,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
    editor: PanelEditor,
    kvm_recording: Signal<bool>,
) -> Option<View> {
    let busy = s.switch_status == SwitchStatus::Pending;

    // Priority 1: all linked shared monitors -> surface one-click DDC switch or setup shortcut.
    let mut linked_bars: Vec<View> = Vec::new();
    for screen in &s.local_displays {
        let Some(linked) = find_linked(s, screen) else {
            continue;
        };
        let kvm = s.kvm.as_ref().filter(|k| k.screen_id == screen.id);
        let active_owner = if let Some(k) = kvm {
            k.hosts
                .iter()
                .find(|h| h.active)
                .map(|h| {
                    if h.is_local {
                        t.panel_here
                    } else {
                        short_peer_name(&h.name)
                    }
                })
                .unwrap_or(t.panel_here)
        } else if linked.link.elsewhere {
            t.other_device
        } else if linked.link.on_peer {
            linked.peer.name.as_str()
        } else {
            t.panel_here
        };
        let shortcut_suffix = if kvm.is_some() && !s.options.kvm_shortcut.is_empty() {
            format!(
                " · {}",
                crate::pages::files::format_shortcut(&s.options.kvm_shortcut, s.os == "macos")
            )
        } else {
            String::new()
        };
        let sub = format!(
            "{} · {}{}",
            t.shared_monitor_active, active_owner, shortcut_suffix
        );
        let screen_id = screen.id.clone();
        let config_label = if linked.conflict {
            t.check_input
        } else {
            t.ports
        };
        let mut right = view().flex_row().flex_wrap().items_center().gap(px(8.));
        if let Some(k) = kvm.filter(|k| k.hosts.len() >= 3) {
            let mut added_target = false;
            for host in k.hosts.iter().filter(|h| !h.active && h.ready) {
                added_target = true;
                let host_name = if host.is_local {
                    t.panel_here
                } else {
                    short_peer_name(&host.name)
                };
                let label = if let Some(port) = host.port {
                    format!(
                        "{} · {}",
                        host_name,
                        input_label(InputStatus::Source(port), t)
                    )
                } else {
                    host_name.to_owned()
                };
                let target_id = host.id.clone();
                let send = dispatch.clone();
                right = right.child(dynamic_action(label, Kind::Primary, busy, move || {
                    send(Command::CycleKvm(Some(target_id.clone())));
                }));
            }
            if !added_target && linked.permission == Some(false) {
                right = right.child(caption(t.wait_ddc));
            }
        } else if let Some(btn) = switch_button(&linked, t, busy, dispatch.clone()) {
            right = right.child(btn);
        } else if linked.permission == Some(false) {
            right = right.child(caption(t.wait_ddc));
        }
        right = right.child(action(config_label, Kind::Quiet, move || {
            editor.open(screen_id.clone());
        }));
        let shared_tip_open = signal(false);
        let header = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(120.))
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                text(screen.name.clone())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::ink()),
                            )
                            .child(crate::ui::info_tip_button(
                                t.shared_monitor_card_title,
                                shared_tip_open,
                            )),
                    )
                    .child(caption(sub)),
            )
            .child(right);
        let mut card = theme::sheet()
            .w_full()
            .px(px(14.))
            .py(px(10.))
            .flex_col()
            .gap(px(10.))
            .child(header)
            .child(crate::ui::info_tip_box(
                shared_tip_open,
                t.tip_shared_monitor,
            ));
        let kvm_shortcut_send = dispatch.clone();
        card = card.child(line()).child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(120.))
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            text(t.kvm_shortcut_title)
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::ink()),
                        )
                        .child(caption(t.kvm_shortcut_desc)),
                )
                .child(crate::pages::files::shortcut_recorder_with(
                    kvm_recording,
                    s.options.kvm_shortcut.clone(),
                    s.os == "macos",
                    t.kvm_shortcut_title,
                    t,
                    move |combo| kvm_shortcut_send(Command::SetKvmShortcut(combo)),
                )),
        );
        if let Some(k) = kvm.filter(|k| k.single_display) {
            let relay_send = dispatch.clone();
            let relay_tip_open = signal(false);
            card = card.child(line()).child(
                view()
                    .w_full()
                    .flex_col()
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(120.))
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(5.))
                                            .child(
                                                text(t.kvm_auto_relay_title)
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme::ink()),
                                            )
                                            .child(crate::ui::info_tip_button(
                                                t.kvm_auto_relay_title,
                                                relay_tip_open,
                                            )),
                                    )
                                    .child(caption(t.kvm_auto_relay_desc)),
                            )
                            .child(toggle_switch(
                                t.kvm_auto_relay_title,
                                k.auto_relay,
                                move |v| relay_send(Command::SetKvmAutoRelay(v)),
                            )),
                    )
                    .child(crate::ui::info_tip_box(
                        relay_tip_open,
                        t.tip_kvm_auto_relay,
                    )),
            );
        }
        linked_bars.push(card);
    }
    if !linked_bars.is_empty() {
        if linked_bars.len() == 1 {
            return linked_bars.into_iter().next();
        }
        let mut stack = view().w_full().flex_col().gap(px(8.));
        for bar in linked_bars {
            stack = stack.child(bar);
        }
        return Some(stack);
    }

    // Priority 2: unlinked monitor that matches a peer display -> prompt one-step setup.
    for screen in &s.local_displays {
        let Some(peer) = has_matching_peer(s, screen) else {
            continue;
        };
        let screen_id = screen.id.clone();
        let setup_tip_open = signal(false);
        return Some(
            theme::sheet()
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .flex_col()
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(120.))
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.))
                                        .child(
                                            text(format!(
                                                "{} · {}",
                                                t.shared_monitor_banner_setup, screen.name
                                            ))
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink()),
                                        )
                                        .child(crate::ui::info_tip_button(
                                            t.shared_monitor_card_title,
                                            setup_tip_open,
                                        )),
                                )
                                .child(caption(format!("{} ↔ {}", t.panel_here, peer.name))),
                        )
                        .child(action(t.shared_monitor_configure, Kind::Quiet, move || {
                            editor.open(screen_id.clone());
                        })),
                )
                .child(crate::ui::info_tip_box(
                    setup_tip_open,
                    t.tip_shared_monitor,
                )),
        );
    }

    // Priority 3: always surface a compact one-click setup entry when peers are online
    // and at least one local display is present, even when EDID auto-match did not fire.
    let has_online_peer = s
        .devices
        .iter()
        .any(|d| d.trusted && matches!(d.state, rikka_session::State::Connected));
    if has_online_peer
        && let Some(primary) = s
            .local_displays
            .iter()
            .find(|d| d.primary)
            .or_else(|| s.local_displays.first())
    {
        let screen_id = primary.id.clone();
        let fallback_tip_open = signal(false);
        return Some(
            theme::sheet()
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .flex_col()
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(120.))
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.))
                                        .child(
                                            text(t.shared_monitor_card_title)
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::ink()),
                                        )
                                        .child(crate::ui::info_tip_button(
                                            t.shared_monitor_card_title,
                                            fallback_tip_open,
                                        )),
                                )
                                .child(caption(t.shared_monitor_card_desc)),
                        )
                        .child(action(t.shared_monitor_configure, Kind::Quiet, move || {
                            editor.open(screen_id.clone());
                        })),
                )
                .child(crate::ui::info_tip_box(
                    fallback_tip_open,
                    t.tip_shared_monitor,
                )),
        );
    }

    None
}

/// Single entry button per local display row in the Display Settings view.
pub(super) fn trigger(
    s: &Snapshot,
    screen: &DisplayInfo,
    t: &'static i18n::Strings,
    editor: PanelEditor,
) -> Option<impl IntoElement> {
    let linked = find_linked(s, screen);
    if linked.is_none() && !has_peer_displays(s) {
        return None;
    }
    let label = if let Some(info) = linked {
        if info.conflict {
            t.check_input
        } else {
            t.ports
        }
    } else if has_matching_peer(s, screen).is_some() {
        t.panel_match
    } else {
        t.panel_link
    };
    let screen_id = screen.id.clone();
    Some(action(label, Kind::Quiet, move || {
        editor.open(screen_id.clone());
    }))
}

fn peer_display_picker(
    s: &Snapshot,
    screen: &DisplayInfo,
    linked: Option<&LinkedPanel<'_>>,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
) -> impl IntoElement {
    let current_label = match linked {
        Some(info) => {
            let remote_name = info
                .peer
                .displays
                .iter()
                .find(|d| d.id == info.link.remote)
                .map_or(info.link.remote.as_str(), |d| d.name.as_str());
            format!("{} · {}", info.peer.name, remote_name)
        }
        None => t.shared_monitor_none.to_owned(),
    };
    let mut items: Vec<(String, bool, Vec<Command>)> = Vec::new();
    let unlink_cmds = linked
        .map(|info| {
            vec![Command::ConfigurePanel {
                peer: info.peer.id.clone(),
                screen: screen.id.clone(),
                target: None,
            }]
        })
        .unwrap_or_default();
    items.push((
        t.shared_monitor_none.to_owned(),
        linked.is_none(),
        unlink_cmds,
    ));

    for device in s.devices.iter().filter(|d| d.trusted) {
        let matched = s.matching_display(screen, device);
        let plan = s.panels.get(&device.id);
        for remote in &device.displays {
            let existing_other = plan.and_then(|p| {
                p.links
                    .iter()
                    .find(|l| l.remote == remote.id && l.local != screen.id)
                    .map(|l| l.local.clone())
            });
            let selected = linked
                .is_some_and(|info| info.peer.id == device.id && info.link.remote == remote.id);
            let on_peer = linked
                .filter(|info| info.peer.id == device.id)
                .is_some_and(|info| info.link.on_peer);
            let mut label = format!(
                "{} · {} ({})",
                device.name,
                remote.name,
                format_resolution(remote, &device.os)
            );
            if matched.is_some_and(|d| d.id == remote.id) {
                label = format!("{} · {label}", t.shared_monitor_recommended);
            }
            let mut cmds = Vec::new();
            if let Some(other_local) = existing_other {
                cmds.push(Command::ConfigurePanel {
                    peer: device.id.clone(),
                    screen: other_local,
                    target: None,
                });
            }
            if let Some(prev) = linked
                && prev.peer.id != device.id
            {
                cmds.push(Command::ConfigurePanel {
                    peer: prev.peer.id.clone(),
                    screen: screen.id.clone(),
                    target: None,
                });
            }
            cmds.push(Command::ConfigurePanel {
                peer: device.id.clone(),
                screen: screen.id.clone(),
                target: Some((remote.id.clone(), on_peer)),
            });
            items.push((label, selected, cmds));
        }
    }

    view().max_w(px(210.)).child(menu_picker(
        t.shared_monitor_peer,
        current_label,
        move || {
            let menu = items
                .iter()
                .map(|(name, checked, cmds)| {
                    let dispatch = dispatch.clone();
                    let cmds = cmds.clone();
                    MenuItem::new(name.clone())
                        .checked(*checked)
                        .on_select(move || {
                            for cmd in &cmds {
                                dispatch(cmd.clone());
                            }
                        })
                })
                .collect();
            crate::ui::open_popup_menu(menu);
        },
    ))
}

fn owner_segmented(
    local_label: &'static str,
    peer_label: String,
    on_peer: bool,
    on_select: impl Fn(bool) + Clone + 'static,
) -> View {
    segmented_owned(
        &[(local_label.into(), false), (peer_label.into(), true)],
        on_peer,
        on_select,
    )
}

fn port_picker(
    linked: &LinkedPanel<'_>,
    is_remote: bool,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
) -> impl IntoElement {
    let current = if is_remote {
        linked.link.wiring.there
    } else {
        linked.link.wiring.here
    };
    let mut values = vec![15, 16, 17, 18, 27];
    let mut detected = None;
    for reading in linked.readings {
        if let InputStatus::Source(n) = reading
            && n != 0
        {
            if !values.contains(&n) {
                values.push(n);
            }
            if !linked.link.elsewhere
                && is_remote == linked.link.on_peer
                && linked
                    .readings
                    .iter()
                    .all(|r| !matches!(r, InputStatus::Source(v) if *v != n))
            {
                detected = Some(n);
            }
        }
    }
    if let Some(n) = current
        && !values.contains(&n)
    {
        values.push(n);
    }
    let port_name = |p: Option<u16>| {
        p.map_or_else(
            || t.unassigned.to_owned(),
            |n| input_label(InputStatus::Source(n), t),
        )
    };
    let current_label = port_name(current);
    let peer = linked.peer.id.clone();
    let plan = linked.plan.clone();
    let local_id = linked.link.local.clone();
    let base_wiring = linked.link.wiring;
    let accessibility = if is_remote {
        linked.peer.name.clone()
    } else {
        t.panel_here.to_owned()
    };

    let choices: Vec<(String, bool, bool, Command)> = std::iter::once(None)
        .chain(values.into_iter().map(Some))
        .map(|value| {
            let mut w = base_wiring;
            if is_remote {
                w.there = value;
            } else {
                w.here = value;
            }
            let mut label = port_name(value);
            if value.is_some() && value == detected {
                label = format!("{} · {label}", t.detected);
            }
            let cmd = Command::EditPanel {
                peer: peer.clone(),
                expected: plan.clone(),
                edit: PanelEdit::Wiring(local_id.clone(), w),
            };
            (label, value == current, !w.valid(), cmd)
        })
        .collect();

    menu_picker(accessibility, current_label, move || {
        let menu = choices
            .iter()
            .map(|(name, checked, disabled, cmd)| {
                let dispatch = dispatch.clone();
                let cmd = cmd.clone();
                MenuItem::new(name.clone())
                    .checked(*checked)
                    .disabled(*disabled)
                    .on_select(move || dispatch(cmd.clone()))
            })
            .collect();
        crate::ui::open_popup_menu(menu);
    })
}

fn compact_row(
    title: impl Into<SharedString>,
    subtitle: Option<String>,
    control: impl IntoElement,
) -> View {
    let mut left = view()
        .flex_1()
        .min_w(px(100.))
        .flex_col()
        .gap(px(2.))
        .child(
            text(title.into())
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        );
    if let Some(sub) = subtitle
        && !sub.is_empty()
    {
        left = left.child(caption(sub));
    }
    view()
        .w_full()
        .min_h(px(42.))
        .py(px(8.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(left)
        .child(control)
}

/// Centered in-app modal for configuring a shared physical monitor and DDC/CI input switching.
pub(super) fn modal_overlay(
    s: &Snapshot,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
    editor: PanelEditor,
) -> Option<AnyElement> {
    let screen_id = editor.current()?;
    let Some(screen) = s.local_displays.iter().find(|d| d.id == screen_id) else {
        editor.close();
        return None;
    };
    let linked = find_linked(s, screen);
    let busy = s.switch_status == SwitchStatus::Pending;

    let mut body = view().flex_col().gap(px(10.)).child(caption(format!(
        "{} ({})",
        screen.name,
        format_resolution(screen, &s.os)
    )));
    if let Some(notice) = s.notice {
        body = body.child(
            text((t.notice)(notice))
                .text_size(px(12.))
                .text_color(theme::delete_fg()),
        );
    }

    // Section 1: Peer display pairing & active owner
    let mut link_card = group().child(compact_row(
        t.shared_monitor_peer,
        None,
        peer_display_picker(s, screen, linked.as_ref(), t, dispatch.clone()),
    ));
    if let Some(info) = &linked {
        let peer_id = info.peer.id.clone();
        let screen_id_copy = screen.id.clone();
        let remote_id = info.link.remote.clone();
        let send = dispatch.clone();
        link_card = link_card.child(line()).child(compact_row(
            t.shared_monitor_active,
            None,
            owner_segmented(
                t.panel_here,
                short_peer_name(&info.peer.name).to_owned(),
                info.link.on_peer,
                move |on_peer| {
                    send(Command::ConfigurePanel {
                        peer: peer_id.clone(),
                        screen: screen_id_copy.clone(),
                        target: Some((remote_id.clone(), on_peer)),
                    });
                },
            ),
        ));
    }
    body = body.child(link_card);

    // Section 2: Compact side-by-side signal input ports & DDC toggle (fits without scrolling)
    if let Some(info) = &linked {
        let local_probe = format!("{}: {}", t.current_input, input_label(info.readings[0], t));
        let remote_probe = format!("{}: {}", t.current_input, input_label(info.readings[1], t));
        let port_col = |title: String, probe: String, picker: View| {
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .gap(px(4.))
                .child(
                    text(title)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .truncate(),
                )
                .child(caption(probe))
                .child(picker)
        };
        let mut ports_card = group().child(
            view()
                .w_full()
                .py(px(10.))
                .flex_row()
                .items_start()
                .gap(px(12.))
                .child(port_col(
                    t.panel_here.to_owned(),
                    local_probe,
                    view().child(port_picker(info, false, t, dispatch.clone())),
                ))
                .child(port_col(
                    info.peer.name.clone(),
                    remote_probe,
                    view().child(port_picker(info, true, t, dispatch.clone())),
                )),
        );
        if let Some(generation) = info.generation
            && info.link.wiring.here.is_some()
            && info.link.wiring.there.is_some()
        {
            let grant_cmd_peer = info.peer.id.clone();
            let grant_cmd_plan = info.plan.clone();
            let grant_cmd_screen = info.link.local.clone();
            let grant_send = dispatch.clone();
            let grant_sub = match info.permission {
                Some(false) => Some(t.wait_ddc.to_owned()),
                _ => None,
            };
            ports_card = ports_card.child(line()).child(compact_row(
                t.allow_ddc,
                grant_sub,
                toggle_switch(t.allow_ddc, info.permission.is_some(), move |enabled| {
                    if !busy {
                        grant_send(Command::Monitor {
                            generation,
                            peer: grant_cmd_peer.clone(),
                            expected: grant_cmd_plan.clone(),
                            screen: grant_cmd_screen.clone(),
                            grant: Some(enabled),
                        });
                    }
                }),
            ));
        }
        body = body.child(ports_card);
        if info.link.wiring.here.is_none() || info.link.wiring.there.is_none() {
            body = body.child(caption(t.shared_monitor_ports_hint));
        } else if info
            .readings
            .iter()
            .any(|r| matches!(r, InputStatus::NoReply | InputStatus::Unknown))
        {
            body = body.child(caption(t.shared_monitor_noreply_hint));
        }

        if let Some(btn) = switch_button(info, t, busy, dispatch.clone()) {
            body = body.child(view().w_full().flex_row().justify_start().child(btn));
        }
        if let Some(status_msg) = super::switch_message(s, t) {
            body = body.child(caption(status_msg));
        }

        if info.swap {
            let swap_cmd = Command::EditPanel {
                peer: info.peer.id.clone(),
                expected: info.plan.clone(),
                edit: PanelEdit::Swap,
            };
            let send = dispatch.clone();
            body = body.child(view().w_full().flex_row().justify_start().child(action(
                t.swap_split,
                Kind::Quiet,
                move || {
                    send(swap_cmd.clone());
                },
            )));
        }
    }

    let mut actions = view();
    if let Some(info) = &linked {
        let unlink_cmd = Command::ConfigurePanel {
            peer: info.peer.id.clone(),
            screen: screen.id.clone(),
            target: None,
        };
        let send = dispatch.clone();
        actions = actions.child(action(t.panel_unlink, Kind::Delete, move || {
            send(unlink_cmd.clone());
        }));
        actions = actions.child(action(t.shared_monitor_refresh, Kind::Quiet, || {
            crate::monitors::refresh();
        }));
    }
    actions = actions.child(action(t.ws_done, Kind::Primary, move || editor.close()));

    Some(modal(t.shared_monitor_title, body, actions, move || {
        editor.close()
    }))
}
