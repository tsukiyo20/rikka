//! Peer placement controls and input relay selection.
use super::os_label;
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, group, heading, line, pill, segmented, setting_row},
};
use nsh_core::prelude::*;
use rikka_session::{Command, Device, Edge, Snapshot, State};

pub(super) fn relay_row(
    s: &Snapshot,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
) -> impl IntoElement {
    use nsh_core::element::desktop::{MenuItem, popup_menu};
    let mut options = vec![(None, t.relay_off.to_owned())];
    options.extend(
        s.devices
            .iter()
            .filter(|d| d.trusted)
            .map(|d| (Some(d.id.clone()), d.name.clone())),
    );
    let selected = s.relay.clone();
    let label = options
        .iter()
        .find(|(id, _)| id == &selected)
        .map(|(_, name)| name.as_str())
        .unwrap_or(t.relay_off);
    let title = format!("{label}  ⌄");
    setting_row(
        t.relay_target,
        t.relay_hint,
        nsh_base::button()
            .accessibility_label(t.relay_target)
            .on_press(move || {
                let menu = options
                    .iter()
                    .map(|(id, name)| {
                        let target = id.clone();
                        let send = dispatch.clone();
                        MenuItem::new(name.clone())
                            .checked(id == &selected)
                            .on_select(move || send(Command::SetRelay(target.clone())))
                    })
                    .collect();
                drop(popup_menu(menu));
            })
            .child(pill(title)),
    )
}

pub(super) fn placement(
    trusted: &[&Device],
    positions: &std::collections::BTreeMap<String, (i32, i32)>,
    lang: i18n::Lang,
    dispatch: Dispatcher,
    open_devices: impl Fn() + 'static,
) -> View {
    let t = i18n::strings(lang);
    if trusted.is_empty() {
        group().child(
            view()
                .py(px(20.))
                .flex_col()
                .items_center()
                .gap(px(10.))
                .child(heading(t.ws_no_peers_title))
                .child(caption(t.ws_no_peers_desc))
                .child(action(t.ws_go_pair, Kind::Primary, open_devices)),
        )
    } else {
        let mut list = group();
        for (idx, d) in trusted.iter().enumerate() {
            if idx > 0 {
                list = list.child(line());
            }
            let id_edge = d.id.clone();
            let id_hide = d.id.clone();
            let edge_dispatch = dispatch.clone();
            let hide_dispatch = dispatch.clone();
            let next_hidden = !d.hidden;
            let pos_text = match d.pos.and_then(|_| positions.get(&d.id)) {
                Some((x, y)) => format!(" · ({x}, {y})"),
                None => String::new(),
            };
            let sub = format!(
                "{} · {}{}",
                os_label(&d.os),
                if d.hidden {
                    t.ws_hide.to_owned()
                } else {
                    format!("{}{pos_text}", i18n::edge_label(lang, d.edge))
                },
                if !matches!(d.state, State::Connected) {
                    format!(" · {}", t.dev_status_offline)
                } else {
                    String::new()
                }
            );
            list = list.child(
                view()
                    .w_full()
                    .min_h(px(48.))
                    .py(px(10.))
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                text(d.name.clone())
                                    .truncate()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink()),
                            )
                            .child(caption(sub))
                            .child(view().flex_col().children(d.displays.iter().map(|screen| {
                                caption(format!(
                                    "{} · {}{}",
                                    screen.name,
                                    super::format_resolution(screen, &d.os),
                                    super::dimensions(screen)
                                ))
                            }))),
                    )
                    .child(segmented(
                        &[
                            (i18n::edge_short(lang, Edge::Left), Edge::Left),
                            (i18n::edge_short(lang, Edge::Right), Edge::Right),
                            (i18n::edge_short(lang, Edge::Top), Edge::Top),
                            (i18n::edge_short(lang, Edge::Bottom), Edge::Bottom),
                        ],
                        d.edge,
                        move |edge| edge_dispatch(Command::SetPeerEdge(id_edge.clone(), edge)),
                    ))
                    .child(action(
                        if d.hidden { t.ws_show } else { t.ws_hide },
                        Kind::Quiet,
                        move || hide_dispatch(Command::SetPeerHidden(id_hide.clone(), next_hidden)),
                    )),
            );
        }
        list
    }
}
