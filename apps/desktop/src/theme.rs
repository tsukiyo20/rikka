//! Centralized semantic color tokens for the Apple-style desktop UI.
use nsh_core::prelude::*;

fn adaptive(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).into(),
        dark: rgb(dark).into(),
    }
}

pub fn window_bg() -> AdaptiveColor {
    adaptive(0xf5f5f7, 0x1e1e1e)
}

pub fn sidebar_bg() -> AdaptiveColor {
    adaptive(0xffffff, 0x1c1c1e).opacity(0.22)
}

pub fn main_pane_bg() -> AdaptiveColor {
    adaptive(0xffffff, 0x1e1e1e).opacity(0.93)
}

pub fn main_pane_border() -> AdaptiveColor {
    adaptive(0x000000, 0xffffff).opacity(0.08)
}

pub fn surface() -> AdaptiveColor {
    adaptive(0xffffff, 0x28282a)
}

pub fn card_border() -> AdaptiveColor {
    adaptive(0xe5e5ea, 0x3a3a3c)
}

pub fn divider() -> AdaptiveColor {
    adaptive(0xe5e5ea, 0x38383a)
}

pub fn ink() -> AdaptiveColor {
    adaptive(0x1d1d1f, 0xf5f5f7)
}

pub fn muted() -> AdaptiveColor {
    adaptive(0x6e6e73, 0x98989d)
}

pub fn accent() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff)
}

pub fn accent_tint() -> AdaptiveColor {
    adaptive(0xe9f3ff, 0x1e354d)
}

pub fn primary_bg() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff)
}

pub fn primary_fg() -> AdaptiveColor {
    adaptive(0xffffff, 0xffffff)
}

pub fn quiet_bg() -> AdaptiveColor {
    adaptive(0xececef, 0x363638)
}

pub fn delete_bg() -> AdaptiveColor {
    adaptive(0xffefee, 0x492729)
}

pub fn delete_fg() -> AdaptiveColor {
    adaptive(0xd70015, 0xff6961)
}

pub fn nav_selected_bg() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff).opacity(0.18)
}

pub fn status_online() -> AdaptiveColor {
    adaptive(0x34c759, 0x30d158)
}

pub fn status_offline() -> AdaptiveColor {
    adaptive(0xaeaeb2, 0x636366)
}

pub fn switch_on() -> AdaptiveColor {
    accent()
}

pub fn seam_glow() -> AdaptiveColor {
    adaptive(0x007aff, 0x5ac8fa)
}

pub fn switch_off() -> AdaptiveColor {
    adaptive(0xd2d3d8, 0x48484a)
}

pub fn segment_track() -> AdaptiveColor {
    adaptive(0xe5e5ea, 0x2c2c2e)
}

pub fn segment_thumb() -> AdaptiveColor {
    adaptive(0xffffff, 0x48484a)
}

pub fn pin_bg() -> AdaptiveColor {
    adaptive(0xf2f2f7, 0x2c2c2e)
}

/// Quiet solid surface for content cards and grouped settings.
pub fn sheet() -> View {
    view()
        .rounded(px(12.))
        .bg(surface())
        .border_1()
        .border_color(card_border())
}
