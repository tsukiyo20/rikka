//! Built-in OS-matched Apple-native adaptive hardware surfaces and subtle
//! etched system icon watermarks. Uses `currentColor` + `AdaptiveColor` so both
//! surface gradients and emblems adapt cleanly across light and dark modes, and
//! `preserveAspectRatio="xMidYMid meet"` so landscape and portrait tiles never distort.
use crate::theme::CanvasPalette as Palette;

/// Adaptive matte hardware palette by OS.
pub fn palette(os: &str) -> Palette {
    crate::theme::canvas_palette(os)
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
