mod pages;
mod theme;
mod tray;
mod ui;

use nsh_core::{element::desktop::window as app_window, prelude::*};
use orvyn_core::Scene;
use orvyn_session::{Client, Command, State};
use std::sync::{Arc, OnceLock};
use ui::*;

static CLIENT: OnceLock<Client> = OnceLock::new();

pub fn start_network() {
    CLIENT.get_or_init(Client::start);
}

pub fn stop_network() {
    if let Some(c) = CLIENT.get() {
        c.stop()
    }
}

fn default_dispatch() -> pages::devices::Dispatcher {
    Arc::new(|command: Command| {
        if let Some(c) = CLIENT.get() {
            c.send(command)
        }
    })
}

#[native_module("orvyn/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let previewing = signal(false);
    let scene = signal(Scene::Split);
    let window_open = signal(true);
    let state = signal(CLIENT.get().map(Client::snapshot).unwrap_or_default());
    let dispatch = default_dispatch();

    tray::install(state, scene, window_open, dispatch.clone());

    if let Some(mut client) = CLIENT.get().cloned() {
        spawn(async move {
            while let Some(value) = client.changed().await {
                if value
                    .devices
                    .iter()
                    .any(|d| matches!(d.state, State::Confirm(..)))
                {
                    previewing.set(false);
                    window_open.set(true);
                }
                state.set(value)
            }
        });
    }

    app_window()
        .id("main")
        .open(window_open)
        .on_open_change(move |ev| window_open.set(ev.open))
        .content(move || {
            let dispatch = dispatch.clone();
            let sidebar = view()
                .w(px(194.))
                .flex_none()
                .flex_col()
                .p(px(14.))
                .gap(px(5.))
                .bg(theme::sidebar_bg())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(9.))
                        .px(px(9.))
                        .py(px(18.))
                        .child(glyph(BRAND, 24., theme::ink()))
                        .child(
                            text("Orvyn")
                                .text_size(px(21.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::ink()),
                        ),
                )
                .child(
                    view()
                        .flex_col()
                        .gap(px(4.))
                        .child(nav(
                            "设备",
                            DEVICES,
                            move || !previewing.get(),
                            move || previewing.set(false),
                        ))
                        .child(nav(
                            "屏幕布局",
                            LAYOUT,
                            move || previewing.get(),
                            move || previewing.set(true),
                        )),
                )
                .child(view().flex_1())
                .child(line())
                .child(
                    view()
                        .flex_col()
                        .gap(px(5.))
                        .p(px(8.))
                        .child(caption("本机"))
                        .child(
                            text(move || state.get().name)
                                .text_color(theme::ink())
                                .text_size(px(13.)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(6.))
                                .items_center()
                                .child(view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(move || {
                                    if state.get().ready {
                                        theme::status_online()
                                    } else {
                                        theme::status_offline()
                                    }
                                }))
                                .child(
                                    text(move || {
                                        if state.get().ready {
                                            "局域网发现已开启"
                                        } else {
                                            "未就绪"
                                        }
                                    })
                                    .text_size(px(12.))
                                    .text_color(theme::muted()),
                                ),
                        ),
                );

            view()
                .flex_1()
                .flex_row()
                .bg(theme::window_bg())
                .child(sidebar)
                .child(view().w(px(0.5)).bg(theme::sidebar_divider()))
                .child(dynamic(move || {
                    if previewing.get() {
                        pages::preview::page().into_element()
                    } else {
                        pages::devices::page(state, dispatch.clone()).into_element()
                    }
                }))
        })
}
