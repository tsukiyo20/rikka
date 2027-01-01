// Physical PC set-1 scan codes on the wire. Bit 8 denotes an E0 prefix.
// Only the intersection of supported keys is accepted.
use crate::{Result, protocol::KEY_DOWN};
use std::collections::BTreeMap;

/// Parsed global focus-switch shortcut so active remote capture can release
/// focus back to the local computer even when OS global hotkeys are swallowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchChord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub scan: i32,
}

impl SwitchChord {
    pub fn parse(binding: &str) -> Option<Self> {
        let mut chord = Self {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            scan: 0,
        };
        for raw in binding.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            let token = raw.to_ascii_lowercase();
            match token.as_str() {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" => chord.alt = true,
                "shift" => chord.shift = true,
                "cmd" | "command" | "meta" | "super" | "win" => chord.meta = true,
                other => {
                    let scan = match other {
                        "a" => 0x1e,
                        "b" => 0x30,
                        "c" => 0x2e,
                        "d" => 0x20,
                        "e" => 0x12,
                        "f" => 0x21,
                        "g" => 0x22,
                        "h" => 0x23,
                        "i" => 0x17,
                        "j" => 0x24,
                        "k" => 0x25,
                        "l" => 0x26,
                        "m" => 0x32,
                        "n" => 0x31,
                        "o" => 0x18,
                        "p" => 0x19,
                        "q" => 0x10,
                        "r" => 0x13,
                        "s" => 0x1f,
                        "t" => 0x14,
                        "u" => 0x16,
                        "v" => 0x2f,
                        "w" => 0x11,
                        "x" => 0x2d,
                        "y" => 0x15,
                        "z" => 0x2c,
                        "1" => 0x02,
                        "2" => 0x03,
                        "3" => 0x04,
                        "4" => 0x05,
                        "5" => 0x06,
                        "6" => 0x07,
                        "7" => 0x08,
                        "8" => 0x09,
                        "9" => 0x0a,
                        "0" => 0x0b,
                        "f1" => 0x3b,
                        "f2" => 0x3c,
                        "f3" => 0x3d,
                        "f4" => 0x3e,
                        "f5" => 0x3f,
                        "f6" => 0x40,
                        "f7" => 0x41,
                        "f8" => 0x42,
                        "f9" => 0x43,
                        "f10" => 0x44,
                        "f11" => 0x57,
                        "f12" => 0x58,
                        "space" => 0x39,
                        "tab" => 0x0f,
                        "enter" | "return" => 0x1c,
                        "escape" | "esc" => 0x01,
                        "backspace" => 0x0e,
                        "up" | "arrowup" => 0x148,
                        "down" | "arrowdown" => 0x150,
                        "left" | "arrowleft" => 0x14b,
                        "right" | "arrowright" => 0x14d,
                        _ => return None,
                    };
                    if chord.scan != 0 {
                        return None;
                    }
                    chord.scan = scan;
                }
            }
        }
        (chord.scan != 0 && (chord.ctrl || chord.alt || chord.shift || chord.meta)).then_some(chord)
    }
}

/// Logical key identifiers supported by user-defined custom key remapping.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum RemapKey {
    Ctrl,
    Alt,
    Meta,
    Shift,
    CapsLock,
    Escape,
    /// Any standard PC set-1 scan code (bit 8 = E0 prefix), enabling full-keyboard
    /// remapping and independent left/right modifier rules.
    Scan(i32),
}

impl RemapKey {
    pub const ALL: [Self; 6] = [
        Self::CapsLock,
        Self::Escape,
        Self::Ctrl,
        Self::Alt,
        Self::Meta,
        Self::Shift,
    ];

    /// Canonical `RemapKey` for a PC set-1 scan code.
    pub fn from_scan(scan: i32) -> Self {
        match scan {
            CAPS => Self::CapsLock,
            1 => Self::Escape,
            other => Self::Scan(other),
        }
    }

    /// Returns whether this remap key is valid and supported for remapping.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Scan(scan) => is_remappable_scan(scan),
            _ => true,
        }
    }

    /// Returns `Some(is_right)` if `scan` matches this logical key.
    pub fn matches_scan(self, scan: i32) -> Option<bool> {
        match (self, scan) {
            (Self::Ctrl, 29) => Some(false),
            (Self::Ctrl, 0x11d) => Some(true),
            (Self::Alt, 56) => Some(false),
            (Self::Alt, 0x138) => Some(true),
            (Self::Meta, 0x15b) => Some(false),
            (Self::Meta, 0x15c) => Some(true),
            (Self::Shift, 42) => Some(false),
            (Self::Shift, 54) => Some(true),
            (Self::CapsLock, CAPS) => Some(false),
            (Self::Escape, 1) => Some(false),
            (Self::Scan(target), s) if target == s => Some(false),
            _ => None,
        }
    }

    pub fn to_scan(self, right: bool) -> i32 {
        match self {
            Self::Ctrl => {
                if right {
                    0x11d
                } else {
                    29
                }
            }
            Self::Alt => {
                if right {
                    0x138
                } else {
                    56
                }
            }
            Self::Meta => {
                if right {
                    0x15c
                } else {
                    0x15b
                }
            }
            Self::Shift => {
                if right {
                    54
                } else {
                    42
                }
            }
            Self::CapsLock => CAPS,
            Self::Escape => 1,
            Self::Scan(scan) => scan,
        }
    }
}

/// Returns whether `scan` is a portable PC set-1 scan code that can be safely remapped.
pub fn is_remappable_scan(scan: i32) -> bool {
    scan != FN && supported(scan, true)
}

/// A single user-configured key remapping rule (`from` -> `to`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KeyRemap {
    pub from: RemapKey,
    pub to: RemapKey,
}

/// Apply the first matching user remap rule, preserving left/right handedness.
pub fn apply_remaps(scan: i32, remaps: &[KeyRemap]) -> i32 {
    for rule in remaps {
        if rule.from != rule.to
            && let Some(right) = rule.from.matches_scan(scan)
        {
            return rule.to.to_scan(right);
        }
    }
    scan
}
const MAP: &[(u16, u16)] = &[
    // PC scan, Apple virtual key
    (1, 53), // Escape
    (2, 18),
    (3, 19),
    (4, 20),
    (5, 21),
    (6, 23),
    (7, 22),
    (8, 26),
    (9, 28),
    (10, 25),
    (11, 29),
    (12, 27),
    (13, 24),
    (14, 51),
    (15, 48),
    (16, 12),
    (17, 13),
    (18, 14),
    (19, 15),
    (20, 17),
    (21, 16),
    (22, 32),
    (23, 34),
    (24, 31),
    (25, 35),
    (26, 33),
    (27, 30),
    (28, 36),
    (29, 59),
    (30, 0),
    (31, 1),
    (32, 2),
    (33, 3),
    (34, 5),
    (35, 4),
    (36, 38),
    (37, 40),
    (38, 37),
    (39, 41),
    (40, 39),
    (41, 50),
    (42, 56),
    (43, 42),
    (44, 6),
    (45, 7),
    (46, 8),
    (47, 9),
    (48, 11),
    (49, 45),
    (50, 46),
    (51, 43),
    (52, 47),
    (53, 44),
    (54, 60),
    (55, 67),
    (56, 58),
    (57, 49),
    (59, 122),
    (60, 120),
    (61, 99),
    (62, 118),
    (63, 96),
    (64, 97),
    (65, 98),
    (66, 100),
    (67, 101),
    (68, 109),
    (87, 103),
    (88, 111),
    (71, 89),
    (72, 91),
    (73, 92),
    (74, 78),
    (75, 86),
    (76, 87),
    (77, 88),
    (78, 69),
    (79, 83),
    (80, 84),
    (81, 85),
    (82, 82),
    (83, 65),
    (0x11c, 76),
    (0x11d, 62),
    (0x135, 75),
    (0x138, 61),
    (0x147, 115),
    (0x148, 126),
    (0x149, 116),
    (0x14b, 123),
    (0x14d, 124),
    (0x14f, 119),
    (0x150, 125),
    (0x151, 121),
    (0x153, 117),
    (0x15b, 55),
    (0x15c, 54),
];
// Additional set-1 keys. Fn has no portable PC scan, reserve a wire-only value.
pub const FN: i32 = 0x1ff;
pub const CAPS: i32 = 58;
const EXTRA: &[(u16, u16)] = &[
    (CAPS as u16, 57),
    (FN as u16, 63),
    (0x145, 71),
    (0x152, 114),
    (0x15d, 110), // Num Lock/Clear, Insert/Help, Menu
    (0x56, 10),
    (0x7d, 93),
    (0x73, 94),
    (0x7e, 95),
    (0x70, 104),
    (0x7b, 102), // ISO and JIS
    (0x59, 81),  // keypad equals
    (0x64, 105),
    (0x65, 107),
    (0x66, 113),
    (0x67, 106),
    (0x68, 64),
    (0x69, 79),
    (0x6a, 80),
    (0x6b, 90), // F13–F20
];
// PC scan, Windows virtual key, NX auxiliary key type.
pub const MEDIA: &[(i32, u16, u16)] = &[
    (0x120, 0xad, 7),
    (0x12e, 0xae, 1),
    (0x130, 0xaf, 0),
    (0x122, 0xb3, 16),
    (0x119, 0xb0, 17),
    (0x110, 0xb1, 18),
];

pub fn supported(scan: i32, extended: bool) -> bool {
    if !extended {
        return MAP.iter().any(|&(s, _)| scan == i32::from(s));
    }
    apple(scan).is_some()
        || MEDIA.iter().any(|&(s, _, _)| s == scan)
        || matches!(scan, 0x137 | 0x46 | 0x1fe | 0x124 | 0x6c..=0x6e | 0x76)
}

// Use VKs for keys whose hardware scan is absent or ambiguous (Pause vs Num Lock).
#[cfg(any(windows, test))]
const WINDOWS: &[(i32, u16)] = &[
    (CAPS, 0x14),
    (0x145, 0x90),
    (0x137, 0x2c),
    (0x46, 0x91),
    (0x1fe, 0x13),
    (0x124, 0xb2),
    (0x15d, 0x5d),
    (0x152, 0x2d),
    (0x64, 0x7c),
    (0x65, 0x7d),
    (0x66, 0x7e),
    (0x67, 0x7f),
    (0x68, 0x80),
    (0x69, 0x81),
    (0x6a, 0x82),
    (0x6b, 0x83),
    (0x6c, 0x84),
    (0x6d, 0x85),
    (0x6e, 0x86),
    (0x76, 0x87),
];
#[cfg(any(windows, test))]
pub fn windows_vk(scan: i32) -> Option<u16> {
    MEDIA
        .iter()
        .find(|m| m.0 == scan)
        .map(|m| m.1)
        .or_else(|| WINDOWS.iter().find(|m| m.0 == scan).map(|m| m.1))
}
#[cfg(any(windows, test))]
pub fn windows_scan(raw: i32, vk: u16, peer_mac: bool, extended: bool) -> Option<i32> {
    // Keypad zero also reports VK_INSERT with Num Lock off.
    if raw == 82 && vk == 0x2d {
        return Some(raw);
    }
    let scan = MEDIA
        .iter()
        .find(|m| m.1 == vk)
        .map(|m| m.0)
        .or_else(|| WINDOWS.iter().find(|m| m.1 == vk).map(|m| m.0))
        .unwrap_or(raw);
    if !supported(scan, extended) || matches!(scan, FN | 0x1fe) && vk != 0x13 {
        return None;
    }
    if peer_mac {
        return match scan {
            0x137 => Some(0x64),
            0x46 => Some(0x65),
            0x1fe => Some(0x66),
            0x124 | 0x6c..=0x6e | 0x76 => None,
            _ => Some(scan),
        };
    }
    Some(scan)
}

#[test]
fn windows_extended_and_legacy() {
    for (scan, vk) in WINDOWS
        .iter()
        .copied()
        .chain(MEDIA.iter().map(|m| (m.0, m.1)))
    {
        assert_eq!(windows_scan(0, vk, false, true), Some(scan));
        assert_eq!(windows_vk(scan), Some(vk));
        assert_eq!(windows_scan(0, vk, false, false), None);
    }
    assert_eq!(windows_scan(0x45, 0x13, true, true), Some(0x66));
    assert_eq!(windows_scan(0x45, 0x90, true, true), Some(0x145));
    assert_eq!(windows_scan(0, 0xb2, true, true), None);
    assert_eq!(windows_scan(0, 0x87, true, true), None);
    assert_eq!(windows_scan(1, 0x1b, true, false), Some(1));
    assert_eq!(windows_scan(82, 0x2d, true, true), Some(82));
    assert!(!supported(0x1fd, true));
}

pub fn apple(scan: i32) -> Option<u16> {
    MAP.iter()
        .chain(EXTRA)
        .find(|&&(s, _)| i32::from(s) == scan)
        .map(|&(_, a)| a)
}
#[cfg(any(target_os = "macos", test))]
pub fn mac_scan(code: u16, extended: bool) -> Option<i32> {
    let scan = match code {
        72 => 0x130,
        73 => 0x12e,
        74 => 0x120,
        _ => scan(code)?,
    };
    supported(scan, extended).then_some(scan)
}
#[cfg(any(target_os = "macos", test))]
pub fn scan(apple: u16) -> Option<i32> {
    MAP.iter()
        .chain(EXTRA)
        .find(|&&(_, a)| a == apple)
        .map(|&(s, _)| i32::from(s))
}
// Only suppress releases for keys pressed during this focus. For example,
// a Shift held before crossing must still be released on the local desktop.
#[derive(Default)]
pub struct Captured {
    pressed: [u64; 8],
    game_chord: bool,
    forwarded_g: bool,
    #[cfg(any(target_os = "macos", test))]
    navigation: [Option<i32>; 5],
    #[cfg(target_os = "macos")]
    pub function_down: bool,
    mac_shortcuts: bool,
    custom_remapped: BTreeMap<i32, i32>,
}

impl Captured {
    /// Apply custom user key remaps while guaranteeing that a held key always
    /// releases the exact wire scan code that was originally pressed.
    pub fn apply_custom_remap(&mut self, scan: i32, down: bool, remaps: &[KeyRemap]) -> i32 {
        if down {
            let mapped = apply_remaps(scan, remaps);
            if mapped != scan {
                self.custom_remapped.insert(scan, mapped);
            } else {
                self.custom_remapped.remove(&scan);
            }
            mapped
        } else {
            self.custom_remapped
                .remove(&scan)
                .unwrap_or_else(|| apply_remaps(scan, remaps))
        }
    }
    #[cfg(any(target_os = "macos", test))]
    pub fn mac_key(
        &mut self,
        scan: i32,
        down: bool,
        repeat: bool,
        mac_shortcuts: bool,
    ) -> Option<i32> {
        // Keep one bijection throughout a chord, including repeats and releases.
        if self.pressed == [0; 8] {
            self.mac_shortcuts = mac_shortcuts;
        }
        if !self.forward(scan, down, repeat) {
            return None;
        }
        Some(if self.mac_shortcuts {
            Self::remap_mac_shortcut(scan)
        } else {
            scan
        })
    }

    #[cfg(any(windows, test))]
    pub fn windows_key(&mut self, scan: i32, down: bool, mac_shortcuts: bool) -> Option<i32> {
        supported(scan, true).then_some(())?;
        // Keep one bijection throughout a chord, including repeats and releases.
        if self.pressed == [0; 8] {
            self.mac_shortcuts = mac_shortcuts;
        }
        if !self.forward(scan, down, false) {
            return None;
        }
        Some(if self.mac_shortcuts {
            Self::remap_mac_shortcut(scan)
        } else {
            scan
        })
    }

    fn remap_mac_shortcut(scan: i32) -> i32 {
        match scan {
            29 => 0x15b,
            0x15b => 29,
            0x11d => 0x15c,
            0x15c => 0x11d,
            _ => scan,
        }
    }
}

#[test]
fn shortcuts_follow_the_entire_chord() {
    let mut c = Captured::default();
    for (pc, mac) in [
        (29, 55),
        (0x11d, 54),
        (0x15b, 59),
        (0x15c, 62),
        (1, 53),
        (56, 58),
        (46, 8),
    ] {
        let mapped = scan(mac);
        assert_eq!(c.windows_key(pc, true, true), mapped);
        assert_eq!(c.windows_key(pc, true, false), mapped);
        assert_eq!(c.windows_key(pc, false, false), mapped);
        assert_eq!(c.windows_key(pc, true, false), Some(pc));
        assert_eq!(c.windows_key(pc, false, true), Some(pc));
    }
    // Bidirectional macOS -> Windows Cmd <-> Ctrl remap holds across the entire chord.
    assert_eq!(c.mac_key(0x15b, true, false, true), Some(29));
    assert_eq!(c.mac_key(0x15b, true, true, false), Some(29));
    assert_eq!(c.mac_key(0x15b, false, false, false), Some(29));
    assert_eq!(c.mac_key(29, true, false, true), Some(0x15b));
    assert_eq!(c.mac_key(29, false, false, true), Some(0x15b));
}

#[test]
fn drain_pressed_releases_held_keys_and_resets_state() {
    let mut c = Captured::default();
    assert!(c.forward(30, true, false));
    assert!(c.forward(31, true, false));
    let mut drained = c.drain_pressed();
    drained.sort_unstable();
    assert_eq!(drained, vec![30, 31]);
    assert!(c.drain_pressed().is_empty());
    // Releasing previously drained keys must not be treated as still captured.
    assert!(!c.forward(30, false, false));

    // Remapped Windows Ctrl -> Cmd must drain as Cmd (0x15b), not raw Ctrl (29).
    let mut win = Captured::default();
    assert_eq!(win.windows_key(29, true, true), Some(0x15b));
    assert_eq!(win.drain_pressed(), vec![0x15b]);

    // Remapped macOS Fn+Backspace -> Delete must drain as Delete (0x153), not raw Backspace (14).
    let mut mac = Captured::default();
    assert!(mac.forward(14, true, false));
    assert_eq!(mac.navigation(14, true, true), 0x153);
    assert_eq!(mac.drain_pressed(), vec![0x153]);
}
impl Captured {
    #[cfg(any(target_os = "macos", test))]
    const NAV: [(i32, i32); 5] = [
        (14, 0x153),
        (0x14b, 0x147),
        (0x14d, 0x14f),
        (0x148, 0x149),
        (0x150, 0x151),
    ];

    pub fn drain_pressed(&mut self) -> Vec<i32> {
        let mut keys = Vec::new();
        for (word_idx, word) in self.pressed.iter_mut().enumerate() {
            let mut bits = *word;
            *word = 0;
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let mut scan = (word_idx * 64 + bit) as i32;
                if self.mac_shortcuts {
                    scan = Self::remap_mac_shortcut(scan);
                }
                #[cfg(any(target_os = "macos", test))]
                if let Some(i) = Self::NAV.iter().position(|m| m.0 == scan)
                    && let Some(remapped) = self.navigation[i].take()
                {
                    scan = remapped;
                }
                if let Some(remapped) = self.custom_remapped.remove(&scan) {
                    scan = remapped;
                }
                keys.push(scan);
            }
        }
        self.mac_shortcuts = false;
        self.game_chord = false;
        self.forwarded_g = false;
        self.custom_remapped.clear();
        #[cfg(any(target_os = "macos", test))]
        {
            self.navigation = [None; 5];
        }
        keys
    }

    #[cfg(any(target_os = "macos", test))]
    pub fn navigation(&mut self, scan: i32, down: bool, function: bool) -> i32 {
        let Some(i) = Self::NAV.iter().position(|m| m.0 == scan) else {
            return scan;
        };
        let slot = &mut self.navigation[i];
        if down {
            *slot.get_or_insert(if function { Self::NAV[i].1 } else { scan })
        } else {
            slot.take().unwrap_or(scan)
        }
    }
    pub fn matches_switch(&self, scan: i32, down: bool, chord: SwitchChord) -> bool {
        if !down || scan != chord.scan {
            return false;
        }
        let pressed = |key: usize| self.pressed[key / 64] & (1 << (key % 64)) != 0;
        let ctrl = pressed(0x1d) || pressed(0x11d);
        let alt = pressed(0x38) || pressed(0x138);
        let shift = pressed(0x2a) || pressed(0x36);
        let meta = pressed(0x15b) || pressed(0x15c);
        ctrl == chord.ctrl && alt == chord.alt && shift == chord.shift && meta == chord.meta
    }

    // Test physical modifiers even when Windows shortcut remapping is enabled.
    pub fn game_key(&mut self, scan: i32, down: bool, enabled: bool) -> Option<bool> {
        if scan != 34 {
            return None;
        }
        if self.forwarded_g {
            self.forwarded_g = down;
            return None;
        }
        if self.game_chord {
            self.game_chord = down;
            return Some(false);
        }
        let pressed = |key: usize| self.pressed[key / 64] & (1 << (key % 64)) != 0;
        if enabled && down && (pressed(29) || pressed(0x11d)) && (pressed(42) || pressed(54)) {
            self.game_chord = true;
            return Some(true);
        }
        self.forwarded_g = down;
        None
    }
    pub fn forward(&mut self, scan: i32, down: bool, repeat: bool) -> bool {
        let Some(slot) = self.pressed.get_mut((scan as usize) >> 6) else {
            return false;
        };
        let bit = 1u64 << (scan & 63);
        if down && !repeat {
            *slot |= bit;
        }
        let owned = *slot & bit != 0;
        if !down {
            *slot &= !bit;
        }
        owned
    }
}

#[cfg(test)]
#[test]
fn local_press_keeps_its_release() {
    let mut c = Captured::default();
    assert!(!c.forward(42, true, true));
    assert!(!c.forward(42, false, false));
    assert!(c.forward(42, true, false));
    assert!(c.forward(42, true, true));
    assert!(c.forward(42, false, false));
    assert!(!c.forward(42, false, false));
}

#[derive(Default)]
pub struct Held(Vec<i32>);
#[test]
fn fn_navigation_keeps_release_after_fn_up() {
    let mut keys = Captured::default();
    for (input, translated) in [
        (14, 0x153),
        (0x14b, 0x147),
        (0x14d, 0x14f),
        (0x148, 0x149),
        (0x150, 0x151),
    ] {
        assert_eq!(keys.navigation(input, true, true), translated);
        assert_eq!(keys.navigation(input, true, false), translated);
        assert_eq!(keys.navigation(input, false, false), translated);
        assert_eq!(keys.navigation(input, true, false), input);
        assert_eq!(keys.navigation(input, false, true), input);
    }
    for &(pc, mac) in EXTRA {
        assert_eq!(mac_scan(mac, false), None);
        assert_eq!(mac_scan(mac, true), Some(pc.into()));
    }
}
impl Held {
    #[cfg(target_os = "macos")]
    pub fn contains(&self, key: i32) -> bool {
        self.0.contains(&key)
    }
    pub fn transition(
        &mut self,
        kind: u8,
        key: i32,
        mut send: impl FnMut(i32, bool) -> Result<()>,
    ) -> Result<()> {
        let down = kind == KEY_DOWN;
        let pos = self.0.iter().position(|&v| v == key);
        if !down && pos.is_none() {
            return Ok(());
        }
        send(key, down)?;
        match (pos, down) {
            (None, true) => self.0.push(key),
            (Some(i), false) => {
                self.0.remove(i);
            }
            _ => {}
        }
        Ok(())
    }
    pub fn release(&mut self, mut send: impl FnMut(i32, bool) -> Result<()>) -> Result<()> {
        while let Some(&key) = self.0.last() {
            send(key, false)?;
            self.0.pop();
        }
        Ok(())
    }
}
#[cfg(test)]
#[test]
fn mapping_and_repeat_cleanup() {
    for &(pc, mac) in MAP.iter().chain(EXTRA) {
        assert_eq!(scan(mac), Some(pc.into()));
        assert_eq!(apple(pc.into()), Some(mac));
    }
    assert_eq!(scan(53), Some(1));
    assert_eq!(apple(1), Some(53));
    let mut keys = Held::default();
    for k in [42, 30, 30] {
        keys.transition(KEY_DOWN, k, |_, _| Ok(())).unwrap();
    }
    let mut released = vec![];
    keys.release(|k, down| {
        assert!(!down);
        released.push(k);
        Ok(())
    })
    .unwrap();
    assert_eq!(released, [30, 42]);
}
#[test]
fn game_chord_requires_permission_and_preserves_escape() {
    let mut c = Captured::default();
    assert!(c.forward(29, true, false) && c.forward(54, true, false));
    assert_eq!(c.game_key(1, true, true), None);
    assert_eq!(c.game_key(34, true, false), None);
    // Enabling a shortcut mid-repeat must never swallow the original key-up.
    assert_eq!(c.game_key(34, true, true), None);
    assert_eq!(c.game_key(34, false, true), None);
    assert_eq!(c.game_key(34, true, true), Some(true));
    assert_eq!(c.game_key(34, true, true), Some(false));
    assert_eq!(c.game_key(34, false, false), Some(false));
    assert!(c.forward(29, false, false));
    assert_eq!(c.game_key(34, true, true), None);
}

#[test]
fn custom_key_remaps_preserve_handedness_and_prevent_stuck_releases() {
    let rules = vec![
        KeyRemap {
            from: RemapKey::CapsLock,
            to: RemapKey::Escape,
        },
        KeyRemap {
            from: RemapKey::Alt,
            to: RemapKey::Meta,
        },
    ];
    assert_eq!(apply_remaps(CAPS, &rules), 1);
    assert_eq!(apply_remaps(56, &rules), 0x15b); // Left Alt -> Left Meta
    assert_eq!(apply_remaps(0x138, &rules), 0x15c); // Right Alt -> Right Meta

    let mut c = Captured::default();
    assert_eq!(c.apply_custom_remap(56, true, &rules), 0x15b);
    // Even if user clears remap rules mid-press, releasing physical Left Alt
    // must still release Left Meta (0x15b) so no key is ever left stuck.
    assert_eq!(c.apply_custom_remap(56, false, &[]), 0x15b);
}

#[test]
fn scan_remaps_support_independent_left_right_modifiers_and_arbitrary_keys() {
    let rules = vec![
        KeyRemap {
            from: RemapKey::Scan(0x138), // Right Alt/Option
            to: RemapKey::Scan(0x11d),   // Right Ctrl
        },
        KeyRemap {
            from: RemapKey::Scan(30), // A
            to: RemapKey::Scan(48),   // B
        },
    ];
    // Right Alt remaps to Right Ctrl, while Left Alt stays untouched.
    assert_eq!(apply_remaps(0x138, &rules), 0x11d);
    assert_eq!(apply_remaps(56, &rules), 56);
    // Standard typing key remaps cleanly.
    assert_eq!(apply_remaps(30, &rules), 48);
    assert!(is_remappable_scan(30));
    assert!(!is_remappable_scan(FN));
}

impl Captured {
    pub(crate) fn held(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.function_down {
            return true;
        }
        self.pressed.iter().any(|&word| word != 0)
    }
}
