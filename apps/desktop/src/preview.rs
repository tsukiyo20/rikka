use crate::theme;
use nsh_base::button;
use nsh_core::prelude::*;
use orvyn_core::{Host, Scene};

pub fn preview() -> impl IntoElement {
    let scene = signal(Scene::Split);
    let display = move |index: usize| {
        view()
            .flex_1()
            .h(px(132.0))
            .rounded(px(14.0))
            .items_center()
            .justify_center()
            .gap_2()
            .bg(theme::surface())
            .child(
                text(if index == 0 {
                    "显示器 A"
                } else {
                    "显示器 B"
                })
                .text_color(theme::muted()),
            )
            .child(
                text(move || match scene.get().displays()[index] {
                    Host::Mac => "Mac",
                    Host::Windows => "Windows",
                })
                .text_size(px(24.0))
                .text_color(theme::ink()),
            )
    };
    let choice = move |label: &'static str, target: Scene| {
        button()
            .accessibility_label(label)
            .on_press(move || scene.set(target))
            .px_4()
            .py_3()
            .rounded(px(10.0))
            .items_center()
            .justify_center()
            .transition_colors()
            .duration(120.)
            .hover(|s| s.opacity(0.86))
            .active(|s| s.opacity(0.7))
            .bg(move || {
                if scene.get() == target {
                    theme::primary_bg()
                } else {
                    theme::quiet_bg()
                }
            })
            .child(
                text(label)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(13.0))
                    .text_color(move || {
                        if scene.get() == target {
                            theme::primary_fg()
                        } else {
                            theme::ink()
                        }
                    }),
            )
    };
    view()
        .flex_1()
        .p_6()
        .justify_center()
        .gap_4()
        .bg(theme::window_bg())
        .text_color(theme::ink())
        .child(
            text("Orvyn")
                .text_size(px(30.0))
                .font_weight(FontWeight::BOLD)
                .text_color(theme::ink()),
        )
        .child(text("双屏布局预览 · 仅模拟，未连接设备").text_color(theme::muted()))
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
}
