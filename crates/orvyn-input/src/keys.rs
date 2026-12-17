// Physical PC set-1 scan codes on the wire. Bit 8 denotes an E0 prefix.
// Only the intersection of supported keys is accepted.
use crate::{Result, protocol::KEY_DOWN};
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
pub fn apple(scan: i32) -> Option<u16> {
    MAP.iter()
        .find(|&&(s, _)| i32::from(s) == scan)
        .map(|&(_, a)| a)
}
#[cfg(any(target_os = "macos", test))]
pub fn scan(apple: u16) -> Option<i32> {
    MAP.iter()
        .find(|&&(_, a)| a == apple)
        .map(|&(s, _)| i32::from(s))
}
// Only suppress releases for keys pressed during this focus. For example,
// a Shift held before crossing must still be released on the local desktop.
#[derive(Default)]
pub struct Captured {
    pressed: [u64; 8],
    #[cfg(any(windows, test))]
    mac_shortcuts: bool,
}

#[cfg(any(windows, test))]
impl Captured {
    pub fn windows_key(&mut self, scan: i32, down: bool, mac_shortcuts: bool) -> Option<i32> {
        apple(scan)?;
        // Keep one bijection throughout a chord, including repeats and releases.
        if self.pressed == [0; 8] {
            self.mac_shortcuts = mac_shortcuts;
        }
        if !self.forward(scan, down, false) {
            return None;
        }
        Some(if self.mac_shortcuts {
            match scan {
                29 => 0x15b,
                0x15b => 29,
                0x11d => 0x15c,
                0x15c => 0x11d,
                _ => scan,
            }
        } else {
            scan
        })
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
}
impl Captured {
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
impl Held {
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
    for &(pc, mac) in MAP {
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
