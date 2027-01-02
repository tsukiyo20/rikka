//! Centralized semantic color tokens for authentic native macOS frosted desktop UI.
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
    adaptive(0xf5f5f7, 0x1e1e1e)
}

/// Cool wash over the system sidebar backdrop for consistent text contrast.
pub fn sidebar_bg() -> AdaptiveColor {
    adaptive_alpha(0xf3f5ff, 0.40, 0x10131e, 0.54)
}

/// Clean native SplitView content surface with subtle translucency.
pub fn main_pane_bg() -> AdaptiveColor {
    adaptive_alpha(0xf6f6f8, 0.90, 0x1e1e20, 0.90)
}

pub fn main_pane_border() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.08, 0xffffff, 0.08)
}

/// Native macOS System Settings grouped inset surface (flat, crisp, no web drop-shadows).
pub fn surface() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.72, 0xffffff, 0.055)
}

/// Opaque surface for modals and floating overlays so underlying text never bleeds through.
pub fn modal_bg() -> AdaptiveColor {
    adaptive(0xffffff, 0x26262a)
}

/// High-opacity surface for bottom status and updater banners.
pub fn banner_bg() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.96, 0x26262a, 0.96)
}

pub fn card_border() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.075, 0xffffff, 0.085)
}

pub fn divider() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.065, 0xffffff, 0.07)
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
    adaptive_alpha(0x007aff, 0.11, 0x0a84ff, 0.17)
}

pub fn primary_bg() -> AdaptiveColor {
    adaptive(0x007aff, 0x0a84ff)
}

pub fn primary_fg() -> AdaptiveColor {
    adaptive(0xffffff, 0xffffff)
}

pub fn quiet_bg() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.055, 0xffffff, 0.09)
}

pub fn quiet_hover_bg() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.095, 0xffffff, 0.14)
}

pub fn delete_bg() -> AdaptiveColor {
    adaptive_alpha(0xff3b30, 0.11, 0xff453a, 0.17)
}

pub fn delete_fg() -> AdaptiveColor {
    adaptive(0xd70015, 0xff6961)
}

/// Native macOS vibrancy sidebar selection pill: borderless, shadowless, soft translucent tint.
pub fn nav_pill_bg() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.075, 0xffffff, 0.12)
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
    adaptive_alpha(0x000000, 0.16, 0xffffff, 0.18)
}

pub fn segment_track() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.06, 0xffffff, 0.08)
}

pub fn segment_thumb() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.90, 0xffffff, 0.16)
}

pub fn pin_bg() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.045, 0xffffff, 0.07)
}

/// Visible keyboard focus ring color (WCAG-compliant contrast in light & dark).
pub fn focus_ring() -> AdaptiveColor {
    adaptive_alpha(0x007aff, 0.55, 0x0a84ff, 0.65)
}

/// Backdrop scrim behind modal sheets.
pub fn scrim() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.36, 0x000000, 0.48)
}

/// Non-zero transparent alpha required by Win32 layered windows to receive pointer hits.
pub fn hit_test_clear() -> Rgba {
    rgba(0x0000_0001)
}

/// Deep obsidian base for Rikka Island (stays obsidian in both light and dark modes).
pub fn island_bg() -> AdaptiveColor {
    adaptive_alpha(0x0a0a0d, 0.96, 0x0a0a0d, 0.96)
}

/// Subtle inner glass rim around the obsidian Rikka Island capsule.
pub fn island_border() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.14, 0xffffff, 0.14)
}

/// Frosted dark inner slot surface inside Rikka Island.
pub fn island_slot_bg() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.07, 0xffffff, 0.07)
}

/// Elevated dark inner pill surface for interactive chips inside Rikka Island.
pub fn island_slot_hover() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.14, 0xffffff, 0.14)
}

/// Hairline divider/border inside Rikka Island.
pub fn island_slot_border() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.10, 0xffffff, 0.10)
}

/// Luminous accent fill when files hover over an island peer drop slot.
pub fn island_drop_active() -> AdaptiveColor {
    adaptive_alpha(0x0a84ff, 0.26, 0x0a84ff, 0.26)
}

/// Primary crisp foreground text on obsidian Rikka Island.
pub fn island_ink() -> AdaptiveColor {
    adaptive(0xf5f5f7, 0xf5f5f7)
}

/// Secondary muted text on obsidian Rikka Island.
pub fn island_muted() -> AdaptiveColor {
    adaptive_alpha(0xf5f5f7, 0.62, 0xf5f5f7, 0.62)
}

/// Accent blue optimized for dark obsidian contrast.
pub fn island_accent() -> AdaptiveColor {
    adaptive(0x0a84ff, 0x0a84ff)
}

/// Progress track on obsidian Rikka Island.
pub fn island_track() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.15, 0xffffff, 0.15)
}

/// Live audio / active green indicator on obsidian Rikka Island.
pub fn island_green() -> AdaptiveColor {
    adaptive(0x30d158, 0x30d158)
}

/// Active green tint for audio quick-control pill on obsidian Rikka Island.
pub fn island_green_tint() -> AdaptiveColor {
    adaptive_alpha(0x30d158, 0.20, 0x30d158, 0.20)
}

/// Paused / warning red tint on obsidian Rikka Island.
pub fn island_danger_bg() -> AdaptiveColor {
    adaptive_alpha(0xff453a, 0.22, 0xff453a, 0.22)
}

/// Paused / warning red foreground on obsidian Rikka Island.
pub fn island_danger_fg() -> AdaptiveColor {
    adaptive(0xff6961, 0xff6961)
}

/// Warm amber gold for the GitHub Star highlight badge.
pub fn star_gold() -> AdaptiveColor {
    adaptive(0xd97706, 0xffc107)
}

/// Subtle warm gold tint behind the GitHub Star badge.
pub fn star_gold_tint() -> AdaptiveColor {
    adaptive_alpha(0xf59e0b, 0.14, 0xffc107, 0.18)
}

pub struct CanvasPalette {
    pub start: AdaptiveColor,
    pub end: AdaptiveColor,
    pub border: AdaptiveColor,
    pub top_border: AdaptiveColor,
    pub watermark: AdaptiveColor,
}

/// Adaptive matte hardware palette by OS for workspace display tiles.
pub fn canvas_palette(os: &str) -> CanvasPalette {
    match os {
        "macos" => CanvasPalette {
            start: adaptive(0xf3f5f9, 0x2f333b),
            end: adaptive(0xe5eaf2, 0x23262c),
            border: adaptive_alpha(0x000000, 0.09, 0xffffff, 0.11),
            top_border: adaptive_alpha(0xffffff, 0.90, 0xffffff, 0.22),
            watermark: adaptive_alpha(0x1d1d1f, 0.06, 0xffffff, 0.08),
        },
        "windows" => CanvasPalette {
            start: adaptive(0xedf4fc, 0x243042),
            end: adaptive(0xdce9f9, 0x1b2433),
            border: adaptive_alpha(0x007aff, 0.16, 0x5ac8fa, 0.22),
            top_border: adaptive_alpha(0xffffff, 0.90, 0xa0d7ff, 0.26),
            watermark: adaptive_alpha(0x0067c0, 0.07, 0xffffff, 0.08),
        },
        _ => CanvasPalette {
            start: adaptive(0xf0f3f6, 0x292d33),
            end: adaptive(0xe2e7ec, 0x1f2227),
            border: adaptive_alpha(0x000000, 0.09, 0xffffff, 0.11),
            top_border: adaptive_alpha(0xffffff, 0.90, 0xffffff, 0.20),
            watermark: adaptive_alpha(0x1d1d1f, 0.06, 0xffffff, 0.08),
        },
    }
}

/// Clean native macOS grouped card surface without heavy web shadows.
pub fn sheet() -> View {
    view()
        .rounded(px(10.))
        .bg(surface())
        .border_1()
        .border_color(card_border())
}

pub fn peer_sheet() -> AdaptiveColor {
    adaptive_alpha(0xfafaff, 0.45, 0x24252c, 0.54)
}
pub fn tile_badge() -> AdaptiveColor {
    adaptive_alpha(0x101218, 0.68, 0x101218, 0.72)
}
pub fn tile_badge_border() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.27, 0xffffff, 0.27)
}
pub fn tile_badge_border_hover() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.67, 0xffffff, 0.67)
}
pub fn tile_glass_card() -> AdaptiveColor {
    adaptive_alpha(0x101218, 0.58, 0x101218, 0.58)
}
pub fn tile_glass_border() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.15, 0xffffff, 0.15)
}
pub fn tile_vignette_top() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.08, 0x000000, 0.08)
}
pub fn tile_vignette_bottom() -> AdaptiveColor {
    adaptive_alpha(0x000000, 0.18, 0x000000, 0.18)
}
pub fn tile_ink() -> AdaptiveColor {
    adaptive(0xffffff, 0xffffff)
}
pub fn tile_sub_ink() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.86, 0xffffff, 0.86)
}
pub fn hud_pill_bg() -> AdaptiveColor {
    adaptive_alpha(0x121216, 0.73, 0x121216, 0.73)
}
pub fn hud_pill_border() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.14, 0xffffff, 0.14)
}
pub fn hud_icon() -> AdaptiveColor {
    adaptive_alpha(0xf5f5f7, 0.84, 0xf5f5f7, 0.84)
}
pub fn hud_ink() -> AdaptiveColor {
    adaptive_alpha(0xf5f5f7, 0.92, 0xf5f5f7, 0.92)
}
pub fn hud_track() -> AdaptiveColor {
    adaptive_alpha(0xffffff, 0.16, 0xffffff, 0.16)
}

pub fn clear() -> AdaptiveColor {
    adaptive_alpha(0, 0., 0, 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modal_and_banner_surfaces_stay_opaque_in_light_and_dark_modes() {
        let modal = modal_bg();
        assert!(
            modal.light.a >= 0.99 && modal.dark.a >= 0.99,
            "modal_bg must be opaque so underlying text never bleeds through"
        );
        let banner = banner_bg();
        assert!(
            banner.light.a >= 0.95 && banner.dark.a >= 0.95,
            "banner_bg must remain high-opacity for legibility"
        );
    }
}
