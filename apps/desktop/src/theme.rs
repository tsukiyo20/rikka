//! Centralized semantic color tokens for the Apple-style desktop UI.
use nsh_core::prelude::*;

fn adaptive(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).into(),
        dark: rgb(dark).into(),
    }
}

pub fn window_bg() -> AdaptiveColor {
    adaptive(0xf5f5f7, 0x1c1c1e)
}

pub fn sidebar_bg() -> AdaptiveColor {
    adaptive(0xebeef3, 0x222225)
}

pub fn sidebar_divider() -> AdaptiveColor {
    adaptive(0xd8d9de, 0x333338)
}

pub fn surface() -> AdaptiveColor {
    adaptive(0xffffff, 0x28282c)
}

pub fn card_border() -> AdaptiveColor {
    adaptive(0xe3e4e9, 0x38383d)
}

pub fn divider() -> AdaptiveColor {
    adaptive(0xe6e7ec, 0x3a3a3f)
}

pub fn ink() -> AdaptiveColor {
    adaptive(0x1c1c1e, 0xf5f5f7)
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
    adaptive(0xebedf2, 0x3a3a3f)
}

pub fn delete_bg() -> AdaptiveColor {
    adaptive(0xffefee, 0x492729)
}

pub fn delete_fg() -> AdaptiveColor {
    adaptive(0xd70015, 0xff6961)
}

pub fn nav_selected_bg() -> AdaptiveColor {
    adaptive(0xdbe8fc, 0x253d5c)
}

pub fn status_online() -> AdaptiveColor {
    adaptive(0x34c759, 0x30d158)
}

pub fn status_offline() -> AdaptiveColor {
    adaptive(0xaeaeb2, 0x636366)
}

pub fn switch_on() -> AdaptiveColor {
    adaptive(0x34c759, 0x30d158)
}

pub fn switch_off() -> AdaptiveColor {
    adaptive(0xd2d3d8, 0x46464c)
}

pub fn segment_track() -> AdaptiveColor {
    adaptive(0xe6e7ec, 0x2e2e33)
}

pub fn segment_thumb() -> AdaptiveColor {
    adaptive(0xffffff, 0x48484e)
}

pub fn pin_bg() -> AdaptiveColor {
    adaptive(0xf3f4f8, 0x202024)
}

pub fn remote_tint() -> AdaptiveColor {
    adaptive(0xe1f6ef, 0x193b36)
}
