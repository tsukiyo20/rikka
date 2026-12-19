//! Shared Apple-style desktop controls built on nsh-base primitives.
use crate::theme;
use nsh_base::{button, switch};
use nsh_core::{element::ImageSrc, prelude::*};

pub fn line() -> View {
    view().w_full().h(px(0.5)).flex_none().bg(theme::divider())
}

pub fn group() -> View {
    view()
        .w_full()
        .rounded(px(12.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::card_border())
        .px(px(16.))
        .flex_col()
}

pub fn page_shell(content: View) -> impl IntoElement {
    scroll().flex_1().child(
        view().w_full().items_center().child(
            content
                .w_full()
                .max_w(px(640.))
                .p(px(28.))
                .flex_col()
                .gap(px(20.)),
        ),
    )
}

pub fn page_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_color(theme::ink())
        .text_size(px(22.))
        .font_weight(FontWeight::BOLD)
}

pub fn section_label(label: &'static str) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::muted())
        .text_size(px(12.))
}

pub fn caption(label: impl Into<SharedString>) -> impl IntoElement {
    text(label.into())
        .text_size(px(12.))
        .text_color(theme::muted())
}

pub fn heading(label: &'static str) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::ink())
        .text_size(px(14.))
}

pub fn setting_row(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    control: impl IntoElement,
) -> View {
    view()
        .w_full()
        .min_h(px(48.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            view()
                .flex_1()
                .min_w(px(140.))
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink()),
                )
                .child(caption(subtitle)),
        )
        .child(control)
}

pub fn toggle_switch(
    label: &'static str,
    checked: bool,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    switch()
        .accessibility_label(label)
        .checked(checked)
        .on_change(move |next: &bool| on_change(*next))
        .w(px(42.))
        .h(px(24.))
        .rounded(px(12.))
        .p(px(2.))
        .flex_row()
        .items_center()
        .justify_start()
        .transition_colors()
        .duration(140.)
        .bg(if checked {
            theme::switch_on()
        } else {
            theme::switch_off()
        })
        .child(view().w(px(if checked { 18. } else { 0. })))
        .child(
            view()
                .w(px(20.))
                .h(px(20.))
                .rounded(px(10.))
                .bg(theme::primary_fg()),
        )
}

pub fn segmented<T: Copy + PartialEq + 'static>(
    items: &[(&'static str, T)],
    selected: T,
    on_select: impl Fn(T) + Clone + 'static,
) -> View {
    let mut track = view()
        .flex_row()
        .items_center()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(theme::segment_track());
    for &(label, value) in items {
        let is_active = value == selected;
        let on_select = on_select.clone();
        let mut item = button()
            .accessibility_label(label)
            .on_press(move || on_select(value))
            .h(px(26.))
            .px(px(11.))
            .rounded(px(6.))
            .items_center()
            .justify_center()
            .transition_colors()
            .duration(120.)
            .active(|s| s.opacity(0.75));
        if is_active {
            item = item
                .bg(theme::segment_thumb())
                .border_1()
                .border_color(theme::card_border());
        } else {
            item = item.hover(|s| s.opacity(0.8));
        }
        track = track.child(
            item.child(
                text(label)
                    .text_size(px(12.5))
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_active {
                        theme::ink()
                    } else {
                        theme::muted()
                    }),
            ),
        );
    }
    track
}

pub fn pin_code(code: &str) -> View {
    let mut row = view().flex_row().items_center().gap(px(6.));
    for (i, ch) in code.chars().enumerate() {
        if i == 3 {
            row = row.child(view().w(px(8.)));
        }
        row = row.child(
            view()
                .w(px(34.))
                .h(px(42.))
                .rounded(px(9.))
                .bg(theme::pin_bg())
                .border_1()
                .border_color(theme::card_border())
                .items_center()
                .justify_center()
                .child(
                    text(ch.to_string())
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink()),
                ),
        );
    }
    row
}

#[derive(Clone, Copy)]
pub enum Kind {
    Primary,
    Quiet,
    Delete,
}

pub fn action(label: &'static str, kind: Kind, press: impl Fn() + 'static) -> impl IntoElement {
    let (fill, fg) = match kind {
        Kind::Primary => (theme::primary_bg(), theme::primary_fg()),
        Kind::Quiet => (theme::quiet_bg(), theme::ink()),
        Kind::Delete => (theme::delete_bg(), theme::delete_fg()),
    };
    button()
        .accessibility_label(label)
        .on_press(press)
        .flex_none()
        .min_h(px(28.))
        .px(px(13.))
        .rounded(px(7.))
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(120.)
        .bg(fill)
        .hover(|s| s.opacity(0.86))
        .active(|s| s.opacity(0.7))
        .child(
            text(label)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(fg),
        )
}

pub const BRAND: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="butt"><path d="M11.4 4.4a6.6 6.6 0 0 0 0 13.2"/><path d="M12.6 6.4a6.6 6.6 0 0 1 0 13.2"/></svg>"#;
pub const DEVICES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="2" y="4" width="20" height="14" rx="2.5"/><path d="M12 18v3M7 21h10"/></svg>"#;
pub const LAYOUT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2" y="4" width="20" height="16" rx="3"/><path d="M12 4v16"/></svg>"#;
pub const SHARING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M9 8l-4 4 4 4"/><path d="M15 8l4 4-4 4"/></svg>"#;
pub const FILES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M2 7V5a2 2 0 0 1 2-2h5l3 3h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V7Z"/><path d="M9 13h6m-3-3 3 3-3 3"/></svg>"#;
pub const SLIDERS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></svg>"#;
pub const RADIO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.8"><circle cx="12" cy="12" r="1.8" fill="currentColor"/><path d="M8 8a6 6 0 0 0 0 8M16 8a6 6 0 0 1 0 8M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"/></svg>"#;

pub fn pill(label: impl Into<SharedString>) -> View {
    view()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(theme::quiet_bg())
        .border_1()
        .border_color(theme::card_border())
        .child(
            text(label.into())
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::muted()),
        )
}

pub fn glyph(mark: &'static str, size: f32, fg: AdaptiveColor) -> Svg {
    svg(ImageSrc::svg_markup(mark))
        .w(px(size))
        .h(px(size))
        .text_color(fg)
}

pub fn dot(online: bool) -> View {
    view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(if online {
        theme::status_online()
    } else {
        theme::status_offline()
    })
}

pub fn nav(
    label: &'static str,
    mark: &'static str,
    selected: impl Fn() -> bool + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .on_press(press)
        .flex_row()
        .h(px(34.))
        .px(px(10.))
        .gap(px(9.))
        .items_center()
        .rounded(px(8.))
        .transition_colors()
        .duration(120.)
        .bg(move || {
            if selected() {
                theme::nav_selected_bg()
            } else {
                theme::sidebar_bg()
            }
        })
        .hover(|s| s.opacity(0.86))
        .active(|s| s.opacity(0.72))
        .child(glyph(mark, 17., theme::accent()))
        .child(
            text(label)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        )
}

pub fn choice_menu<T: Copy + PartialEq + 'static, const N: usize>(
    title: &'static str,
    choices: [(&'static str, T); N],
    value: T,
    select: impl Fn(T) + 'static,
) -> impl IntoElement {
    use nsh_core::element::desktop::{MenuItem, popup_menu};
    let label = choices
        .iter()
        .find(|(_, v)| *v == value)
        .map_or("—", |(label, _)| *label);
    let select = std::rc::Rc::new(select);
    button()
        .accessibility_label(title)
        .on_press(move || {
            let menu = choices
                .iter()
                .map(|&(name, v)| {
                    let select = select.clone();
                    MenuItem::new(name)
                        .checked(v == value)
                        .on_select(move || select(v))
                })
                .collect();
            drop(popup_menu(menu))
        })
        .child(pill(format!("{label}  ⌄")))
}
