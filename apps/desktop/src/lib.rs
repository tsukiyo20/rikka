use nsh_base::theme;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;
use orvyn_core::{Host, Scene};

#[native_module("orvyn/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let scene = signal(Scene::Split);
    let content = move || {
        let display = move |index: usize| {
            view()
                .flex_1()
                .h(px(132.0))
                .rounded(px(14.0))
                .items_center()
                .justify_center()
                .gap_2()
                .bg(move || theme().secondary)
                .child(
                    text(if index == 0 {
                        "显示器 A"
                    } else {
                        "显示器 B"
                    })
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || match scene.get().displays()[index] {
                        Host::Mac => "Mac",
                        Host::Windows => "Windows",
                    })
                    .text_size(px(24.0)),
                )
        };
        let choice = move |label: &'static str, target: Scene| {
            view()
                .px_4()
                .py_3()
                .rounded(px(10.0))
                .bg(move || {
                    if scene.get() == target {
                        theme().primary
                    } else {
                        theme().secondary
                    }
                })
                .on_press(move || scene.set(target))
                .child(text(label).text_color(move || {
                    if scene.get() == target {
                        theme().primary_foreground
                    } else {
                        theme().secondary_foreground
                    }
                }))
        };
        view()
            .flex_1()
            .p_6()
            .justify_center()
            .gap_4()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(text("Orvyn").text_size(px(30.0)))
            .child(
                text("双屏布局预览 · 仅模拟，未连接设备")
                    .text_color(move || theme().muted_foreground),
            )
            .child(
                view()
                    .flex_row()
                    .gap_3()
                    .child(display(0))
                    .child(display(1)),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .justify_center()
                    .child(choice("各用一屏", Scene::Split))
                    .child(choice("Mac 双屏", Scene::Both(Host::Mac)))
                    .child(choice("Windows 双屏", Scene::Both(Host::Windows))),
            )
    };
    app_window().id("main").content(content)
}
