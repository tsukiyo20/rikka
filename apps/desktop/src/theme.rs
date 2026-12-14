//! Centralized semantic color tokens for the desktop UI.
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
    adaptive(0xd6d7dc, 0x343438)
}

pub fn surface() -> AdaptiveColor {
    adaptive(0xffffff, 0x28282b)
}

pub fn divider() -> AdaptiveColor {
    adaptive(0xdcdce1, 0x414145)
}

pub fn ink() -> AdaptiveColor {
    adaptive(0x1c1c1e, 0xf5f5f7)
}

pub fn muted() -> AdaptiveColor {
    adaptive(0x65656b, 0xaeaeb2)
}

pub fn accent() -> AdaptiveColor {
    adaptive(0x0069df, 0x409cff)
}

pub fn accent_tint() -> AdaptiveColor {
    adaptive(0xe9f2ff, 0x203850)
}

pub fn primary_bg() -> AdaptiveColor {
    adaptive(0x006cde, 0x0a70df)
}

pub fn primary_fg() -> AdaptiveColor {
    adaptive(0xffffff, 0xffffff)
}

pub fn quiet_bg() -> AdaptiveColor {
    adaptive(0xebedf2, 0x3b3b40)
}

pub fn delete_bg() -> AdaptiveColor {
    adaptive(0xffefee, 0x492729)
}

pub fn delete_fg() -> AdaptiveColor {
    adaptive(0xc02920, 0xff786d)
}

pub fn nav_selected_bg() -> AdaptiveColor {
    adaptive(0xd5e6fc, 0x243f61)
}

pub fn nav_hover_bg() -> AdaptiveColor {
    adaptive(0xe1e3e9, 0x39393d)
}

pub fn status_online() -> AdaptiveColor {
    adaptive(0x28b55a, 0x30d158)
}

pub fn status_offline() -> AdaptiveColor {
    adaptive(0xaeaeb2, 0x84848a)
}
