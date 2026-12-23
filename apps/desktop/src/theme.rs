//! Centralized semantic color tokens for the macOS frosted matte glass desktop UI.
use nsh_core::prelude::*;

fn adaptive(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).into(),
        dark: rgb(dark).into(),
    }
}

fn adaptive_alpha(light: u32, light_a: f32, dark: u32, dark_a: f32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).alpha(light_a).into(),
        dark: rgb(dark).alpha(dark_a).into(),
    }
}

pub fn window_bg() -> AdaptiveColor {
    adaptive(0xecedf0, 0x161618)
}

/// High-translucency veil over the native window vibrancy (`Backdrop::Sidebar`).
pub fn sidebar_bg() -> AdaptiveColor {
    adaptive_alpha(0xf7f8fa, 0.14, 0x1a1a1d, 0.18)
}

/// Subtle frosted neutral canvas behind floating cards.
pub fn main_pane_bg() -> AdaptiveColor {
    adaptive_alpha(0xf5f6f8, 0.86, 0x17171a, 0.88)
}

pub fn main_pane_border() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.07, 0xffffff, 0.07)
}

/// Matte frosted surface for content cards and grouped settings.
pub fn surface() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.88, 0x242428, 0.88)
}

pub fn card_border() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.07, 0xffffff, 0.075)
}

pub fn divider() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.06, 0xffffff, 0.065)
}

pub fn ink() -> AdaptiveColor {
    adaptive(0x141518, 0xf5f5f7)
}

pub fn muted() -> AdaptiveColor {
    adaptive(0x6b7280, 0x98989f)
}

pub fn accent() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff)
}

pub fn accent_tint() -> AdaptiveColor {
    adaptive_alpha(0x007aff, 0.10, 0x0a84ff, 0.16)
}

pub fn primary_bg() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff)
}

pub fn primary_fg() -> AdaptiveColor {
    adaptive(0xffffff, 0xffffff)
}

pub fn quiet_bg() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.055, 0xffffff, 0.08)
}

pub fn quiet_hover_bg() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.095, 0xffffff, 0.13)
}

pub fn delete_bg() -> AdaptiveColor {
    adaptive_alpha(0xff3b30, 0.10, 0xff453a, 0.16)
}

pub fn delete_fg() -> AdaptiveColor {
    adaptive(0xd70015, 0xff6961)
}

/// Matte frosted capsule behind the active sidebar item.
pub fn nav_pill_bg() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.78, 0xffffff, 0.11)
}

pub fn nav_pill_border() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.06, 0xffffff, 0.09)
}

/// Recessed matte stage for the 2D topology canvas.
pub fn stage_bg() -> AdaptiveColor {
    adaptive_alpha(0xeceff4, 0.68, 0x111114, 0.65)
}

pub fn stage_dot() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.10, 0xffffff, 0.08)
}

/// Floating frosted capsule dock at the bottom of the Workspace.
pub fn dock_bg() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.84, 0x26262c, 0.84)
}

pub fn dropzone_bg() -> AdaptiveColor {
    adaptive_alpha(0x007aff, 0.04, 0x0a84ff, 0.08)
}

pub fn dropzone_border() -> AdaptiveColor {
    adaptive_alpha(0x007aff, 0.24, 0x0a84ff, 0.34)
}

pub fn status_online() -> AdaptiveColor {
    adaptive(0x28c840, 0x30d158)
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
    adaptive_alpha(0x0f172a, 0.16, 0xffffff, 0.18)
}

pub fn segment_track() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.06, 0xffffff, 0.08)
}

pub fn segment_thumb() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.92, 0xffffff, 0.14)
}

pub fn pin_bg() -> AdaptiveColor {
    adaptive_alpha(0x0f172a, 0.04, 0xffffff, 0.06)
}

/// Elevated matte frosted surface for content cards and grouped settings.
pub fn sheet() -> View {
    view()
        .rounded(px(13.))
        .bg(surface())
        .border_1()
        .border_color(card_border())
        .shadow_sm()
}
