//! Shared desktop controls. Sizes follow the Kanso desktop scale.
use crate::theme;
use nsh_base::button;
use nsh_core::{element::ImageSrc, prelude::*};

pub fn line() -> View {
    view().w_full().h(px(0.5)).flex_none().bg(theme::divider())
}

pub fn group() -> View {
    view()
        .w_full()
        .rounded(px(14.))
        .bg(theme::surface())
        .px(px(16.))
        .flex_col()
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
        .text_size(px(15.))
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
        Kind::Quiet => (theme::quiet_bg(), theme::accent()),
        Kind::Delete => (theme::delete_bg(), theme::delete_fg()),
    };
    button()
        .accessibility_label(label)
        .on_press(press)
        .flex_none()
        .min_h(px(30.))
        .px(px(14.))
        .rounded(px(20.))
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
                .text_size(px(13.))
                .text_color(fg),
        )
}

pub const BRAND: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="butt"><path d="M11.4 4.4a6.6 6.6 0 0 0 0 13.2"/><path d="M12.6 6.4a6.6 6.6 0 0 1 0 13.2"/></svg>"#;
pub const DEVICES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="2" y="4" width="20" height="14" rx="2.5"/><path d="M12 18v3M7 21h10"/></svg>"#;
pub const LAYOUT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2" y="4" width="20" height="16" rx="3"/><path d="M12 4v16"/></svg>"#;
pub const RADIO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.8"><circle cx="12" cy="12" r="1.8" fill="currentColor"/><path d="M8 8a6 6 0 0 0 0 8M16 8a6 6 0 0 1 0 8M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"/></svg>"#;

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
        .h(px(36.))
        .px(px(11.))
        .gap(px(9.))
        .items_center()
        .rounded(px(9.))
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
        .child(glyph(mark, 18., theme::accent()))
        .child(
            text(label)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        )
}
