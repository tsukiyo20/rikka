//! Built-in OS-matched Apple-native adaptive hardware surfaces and subtle
//! etched system icon watermarks. Uses `currentColor` + `AdaptiveColor` so both
//! surface gradients and emblems adapt cleanly across light and dark modes, and
//! `preserveAspectRatio="xMidYMid meet"` so landscape and portrait tiles never distort.
use nsh_core::prelude::*;

fn adaptive(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).into(),
        dark: rgb(dark).into(),
    }
}

pub struct Palette {
    pub start: AdaptiveColor,
    pub end: AdaptiveColor,
    pub border: AdaptiveColor,
    pub top_border: AdaptiveColor,
    pub watermark: AdaptiveColor,
}

/// Adaptive matte hardware palette by OS.
pub fn palette(os: &str) -> Palette {
    match os {
        "macos" => Palette {
            start: adaptive(0xf3f5f9, 0x2f333b),
            end: adaptive(0xe5eaf2, 0x23262c),
            border: AdaptiveColor {
                light: rgb(0x000000).alpha(0.09).into(),
                dark: rgb(0xffffff).alpha(0.11).into(),
            },
            top_border: AdaptiveColor {
                light: rgb(0xffffff).alpha(0.90).into(),
                dark: rgb(0xffffff).alpha(0.22).into(),
            },
            watermark: AdaptiveColor {
                light: rgb(0x1d1d1f).alpha(0.06).into(),
                dark: rgb(0xffffff).alpha(0.08).into(),
            },
        },
        "windows" => Palette {
            start: adaptive(0xedf4fc, 0x243042),
            end: adaptive(0xdce9f9, 0x1b2433),
            border: AdaptiveColor {
                light: rgb(0x007aff).alpha(0.16).into(),
                dark: rgb(0x5ac8fa).alpha(0.22).into(),
            },
            top_border: AdaptiveColor {
                light: rgb(0xffffff).alpha(0.90).into(),
                dark: rgb(0xa0d7ff).alpha(0.26).into(),
            },
            watermark: AdaptiveColor {
                light: rgb(0x0067c0).alpha(0.07).into(),
                dark: rgb(0xffffff).alpha(0.08).into(),
            },
        },
        _ => Palette {
            start: adaptive(0xf0f3f6, 0x292d33),
            end: adaptive(0xe2e7ec, 0x1f2227),
            border: AdaptiveColor {
                light: rgb(0x000000).alpha(0.09).into(),
                dark: rgb(0xffffff).alpha(0.11).into(),
            },
            top_border: AdaptiveColor {
                light: rgb(0xffffff).alpha(0.90).into(),
                dark: rgb(0xffffff).alpha(0.20).into(),
            },
            watermark: AdaptiveColor {
                light: rgb(0x1d1d1f).alpha(0.06).into(),
                dark: rgb(0xffffff).alpha(0.08).into(),
            },
        },
    }
}

/// Centered system emblem watermark SVG colored via `currentColor`.
pub fn icon(os: &str) -> &'static str {
    match os {
        "macos" => MACOS_APPLE,
        "windows" => WINDOWS_GRID,
        _ => LINUX_TUX,
    }
}

const MACOS_APPLE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" preserveAspectRatio="xMidYMid meet">
  <g fill="currentColor">
    <path d="M126 30 C118 31 108 37 103 45 C98 52 96 62 97 70 C106 70 116 65 121 57 C127 49 129 39 126 30 Z"/>
    <path d="M150 107 C150 91 162 82 163 81 C155 70 143 68 139 68 C128 67 118 74 113 74 C107 74 99 68 90 68 C78 68 67 75 61 86 C48 108 58 141 70 159 C76 168 83 178 93 177 C102 177 106 171 117 171 C128 171 131 177 141 177 C151 177 157 168 163 159 C170 149 173 139 173 138 C173 138 150 129 150 107 Z"/>
  </g>
</svg>"##;

const WINDOWS_GRID: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" preserveAspectRatio="xMidYMid meet">
  <g fill="currentColor">
    <rect x="38" y="38" width="58" height="58" rx="6"/>
    <rect x="104" y="38" width="58" height="58" rx="6"/>
    <rect x="38" y="104" width="58" height="58" rx="6"/>
    <rect x="104" y="104" width="58" height="58" rx="6"/>
  </g>
</svg>"##;

const LINUX_TUX: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" preserveAspectRatio="xMidYMid meet">
  <g fill="currentColor">
    <path d="M100 28 C82 28 70 41 70 59 C70 69 72 77 66 88 C55 106 49 124 53 142 C56 155 67 162 80 163 C85 169 92 172 100 172 C108 172 115 169 120 163 C133 162 144 155 147 142 C151 124 145 106 134 88 C128 77 130 69 130 59 C130 41 118 28 100 28 Z M100 94 C115 94 125 112 125 133 C125 148 114 157 100 157 C86 157 75 148 75 133 C75 112 85 94 100 94 Z"/>
  </g>
</svg>"##;
