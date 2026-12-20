//! Physical cable associations, input ports and DDC permissions.
use super::format_resolution;
use crate::{i18n, pages::devices::Dispatcher, ui::pill};
use nsh_core::prelude::*;
use orvyn_session::{Command, DisplayInfo, Snapshot, State};

pub(super) fn input_label(status: orvyn_session::InputStatus, t: &i18n::Strings) -> String {
    use orvyn_session::InputStatus::*;
    match status {
        Source(n @ 15..=16) => format!("DP {}", n - 14),
        Source(n @ 17..=18) => format!("HDMI {}", n - 16),
        Source(27) => "USB-C".into(),
        Source(n) => format!("VCP 0x{n:02X}"),
        Unsupported => t.ddc_unsupported.into(),
        NoReply => t.ddc_no_reply.into(),
        Unknown => t.ddc_unknown.into(),
    }
}

pub(super) fn wiring_menu(
    s: &Snapshot,
    screen: &DisplayInfo,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
) -> Option<impl IntoElement> {
    use nsh_core::element::desktop::{MenuItem, popup_menu};
    use orvyn_session::{InputStatus, PanelEdit};
    let mut groups = vec![];
    let mut conflict = false;
    for dev in &s.devices {
        let Some(plan) = s.panels.get(&dev.id) else {
            continue;
        };
        let Some(link) = plan.links.iter().find(|l| l.local == screen.id) else {
            continue;
        };
        let remote = dev
            .displays
            .iter()
            .find(|d| d.id == link.remote && dev.state == State::Connected);
        let readings = [
            screen.probe.input,
            remote.map_or(InputStatus::Unknown, |d| d.probe.input),
        ];
        conflict |= !link.elsewhere
            && readings
                .iter()
                .any(|&r| link.wiring.conflicts(r, link.on_peer));
        let swap = dev.state == State::Connected
            && !s.devices.iter().any(|d| d.controlling)
            && plan.can_swap(&s.local_displays, &dev.displays);
        let mismatch = matches!(
            (&screen.probe.fingerprint,remote.and_then(|d|d.probe.fingerprint.as_ref())),
            (Some(a),Some(b)) if a!=b
        );
        let connection = s
            .diagnostics
            .get(&dev.id)
            .filter(|_| remote.is_some() && !link.elsewhere && !mismatch)
            .map(|d| d.generation);
        let permission = s.grants.get(&(dev.id.clone(), link.local.clone())).copied();
        groups.push((
            dev.id.clone(),
            dev.name.clone(),
            plan.clone(),
            link.clone(),
            readings,
            (swap, connection, permission),
        ));
    }
    if groups.is_empty() {
        return None;
    }
    let busy = s.switch_status == orvyn_session::SwitchStatus::Pending;
    let label = if conflict { t.check_input } else { t.ports };
    Some(
        nsh_base::button()
            .accessibility_label(t.ports)
            .on_press(move || {
                let mut menu = vec![];
                for (peer, name, plan, link, readings, (swap, online, permission)) in &groups {
                    let item = |label: String, edit: PanelEdit| {
                        let cmd = Command::EditPanel {
                            peer: peer.clone(),
                            expected: plan.clone(),
                            edit,
                        };
                        let send = dispatch.clone();
                        MenuItem::new(label).on_select(move || send(cmd.clone()))
                    };
                    let mut ports = vec![];
                    for (i, port) in [link.wiring.here, link.wiring.there]
                        .into_iter()
                        .enumerate()
                    {
                        let mut values = vec![15, 16, 17, 18, 27];
                        let mut detected = None;
                        for reading in readings {
                            if let InputStatus::Source(n) = *reading
                                && n != 0
                            {
                                if !values.contains(&n) {
                                    values.push(n);
                                }
                                if !link.elsewhere
                                    && (i == 1) == link.on_peer
                                    && readings
                                        .iter()
                                        .all(|r| !matches!(r,InputStatus::Source(v) if *v!=n))
                                {
                                    detected = Some(n);
                                }
                            }
                        }
                        if let Some(n) = port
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
                        let choices = std::iter::once(None)
                            .chain(values.into_iter().map(Some))
                            .map(|value| {
                                let mut w = link.wiring;
                                if i == 0 {
                                    w.here = value
                                } else {
                                    w.there = value
                                }
                                let mut text = port_name(value);
                                if value.is_some() && value == detected {
                                    text = format!("{} · {text}", t.detected)
                                }
                                item(text, PanelEdit::Wiring(link.local.clone(), w))
                                    .checked(value == port)
                                    .disabled(!w.valid())
                            });
                        let device = if i == 0 { t.panel_here } else { name.as_str() };
                        ports.push(MenuItem::submenu(
                            format!("{} · {}", device, port_name(port)),
                            choices,
                        ));
                    }
                    if let Some(generation) = online
                        && let (Some(here), Some(there)) = (link.wiring.here, link.wiring.there)
                    {
                        let control = |label: String, grant: Option<bool>| {
                            let cmd = Command::Monitor {
                                generation: *generation,
                                peer: peer.clone(),
                                expected: plan.clone(),
                                screen: link.local.clone(),
                                grant,
                            };
                            let send = dispatch.clone();
                            MenuItem::new(label).on_select(move || send(cmd.clone()))
                        };
                        ports.push(MenuItem::separator());
                        ports.push(
                            control(t.allow_ddc.into(), Some(permission.is_none()))
                                .checked(permission.is_some())
                                .disabled(busy),
                        );
                        if let Some(ready) = permission {
                            let (device, port) = if link.on_peer {
                                (t.panel_here, here)
                            } else {
                                (name.as_str(), there)
                            };
                            let label = if *ready {
                                format!(
                                    "{} {} · {}",
                                    t.switch_ddc,
                                    device,
                                    input_label(InputStatus::Source(port), t)
                                )
                            } else {
                                t.wait_ddc.into()
                            };
                            ports.push(control(label, None).disabled(busy || !*ready));
                        }
                    }
                    if *swap {
                        ports.push(MenuItem::separator());
                        ports.push(item(t.swap_split.into(), PanelEdit::Swap));
                    }
                    if groups.len() == 1 {
                        menu.extend(ports)
                    } else {
                        menu.push(MenuItem::submenu(name.clone(), ports))
                    }
                }
                drop(popup_menu(menu));
            })
            .child(pill(format!("{label}  ⌄"))),
    )
}

pub(super) fn panel_menu(
    s: &Snapshot,
    screen: &DisplayInfo,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
) -> Option<impl IntoElement> {
    use nsh_core::element::desktop::{MenuItem, popup_menu};
    let mut choices = vec![];
    let current = s.panel(&screen.id);
    let mut label = t.panel_link.to_owned();
    for device in s.devices.iter().filter(|d| d.trusted) {
        let matched = s.matching_display(screen, device);
        let plan = s.panels.get(&device.id);
        let linked = plan.and_then(|p| p.links.iter().find(|l| l.local == screen.id));
        for (index, remote) in device.displays.iter().enumerate() {
            if plan.is_some_and(|p| {
                p.links
                    .iter()
                    .any(|l| l.remote == remote.id && l.local != screen.id)
            }) {
                continue;
            }
            let suggested = matched.is_some_and(|d| d.id == remote.id);

            if suggested && current.is_none() {
                label = t.panel_match.to_owned()
            }
            for on_peer in [false, true] {
                let selected = linked
                    .is_some_and(|l| !l.elsewhere && l.remote == remote.id && l.on_peer == on_peer);
                let owner = if on_peer {
                    device.name.as_str()
                } else {
                    t.panel_here
                };
                let name = format!(
                    "{} · {} {} ({})  →  {}",
                    device.name,
                    index + 1,
                    remote.name,
                    format_resolution(remote, &device.os),
                    owner
                );
                choices.push((
                    if suggested {
                        format!("{} · {name}", t.panel_match)
                    } else {
                        name
                    },
                    selected,
                    Command::ConfigurePanel {
                        peer: device.id.clone(),
                        screen: screen.id.clone(),
                        target: Some((remote.id.clone(), on_peer)),
                    },
                ));
            }
        }
        if linked.is_some() {
            choices.push((
                format!("{} · {}", t.panel_unlink, device.name),
                false,
                Command::ConfigurePanel {
                    peer: device.id.clone(),
                    screen: screen.id.clone(),
                    target: None,
                },
            ));
        }
    }
    if let Some((d, l)) = current {
        label = if l.elsewhere {
            t.other_device.into()
        } else if l.on_peer {
            d.name.clone()
        } else {
            t.panel_here.into()
        };
    }
    if choices.is_empty() {
        return None;
    }
    Some(
        nsh_base::button()
            .accessibility_label(t.panel_link)
            .on_press(move || {
                let menu = choices
                    .iter()
                    .map(|(name, checked, cmd)| {
                        let dispatch = dispatch.clone();
                        let cmd = cmd.clone();
                        MenuItem::new(name.clone())
                            .checked(*checked)
                            .on_select(move || dispatch(cmd.clone()))
                    })
                    .collect();
                drop(popup_menu(menu));
            })
            .child(pill(format!("{label}  ⌄"))),
    )
}
