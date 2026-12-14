//! Shared desktop controls. Sizes follow the Kanso desktop scale.
use nsh_base::button;
use nsh_core::{element::ImageSrc, prelude::*};
pub fn adaptive(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).into(),
        dark: rgb(dark).into(),
    }
}
pub fn ink() -> AdaptiveColor {
    adaptive(0x1c1c1e, 0xf5f5f7)
}
pub fn muted() -> AdaptiveColor {
    adaptive(0x65656b, 0xaeaeb2)
}
pub fn blue() -> AdaptiveColor {
    adaptive(0x0069df, 0x409cff)
}
pub fn line() -> View {
    view()
        .w_full()
        .h(px(0.5))
        .flex_none()
        .bg(adaptive(0xdcdce1, 0x414145))
}
pub fn group() -> View {
    view()
        .w_full()
        .rounded(px(14.))
        .bg(adaptive(0xffffff, 0x28282b))
        .px(px(16.))
        .flex_col()
}
pub fn caption(label: impl Into<SharedString>) -> impl IntoElement {
    text(label.into()).text_size(px(12.)).text_color(muted())
}
pub fn heading(label: &'static str) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink())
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
        Kind::Primary => (adaptive(0x006cde, 0x0a70df), adaptive(0xffffff, 0xffffff)),
        Kind::Quiet => (adaptive(0xebedf2, 0x3b3b40), blue()),
        Kind::Delete => (adaptive(0xffefee, 0x492729), adaptive(0xc02920, 0xff786d)),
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
        adaptive(0x28b55a, 0x30d158)
    } else {
        adaptive(0xaeaeb2, 0x84848a)
    })
}
pub fn nav(
    label: &'static str,
    mark: &'static str,
    selected: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut b = button()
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
        .active(|s| s.opacity(0.72));
    if selected {
        b = b.bg(adaptive(0xd5e6fc, 0x243f61));
    } else {
        b = b.hover(|s| s.bg(adaptive(0xe1e3e9, 0x39393d)));
    }
    b.child(glyph(mark, 18., blue())).child(
        text(label)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink()),
    )
}
