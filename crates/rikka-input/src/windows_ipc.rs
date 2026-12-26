//! Fixed-size local IPC packet format between the user-session desktop app
//! and the optional Windows SYSTEM input helper service.

pub const SERVICE_NAME: &str = "RikkaInputService";
pub const PIPE_NAME: &str = r"\\.\pipe\RikkaInputService";
pub const CAPTURE_CONTROL_PIPE: &str = r"\\.\pipe\RikkaInputCaptureControl";
pub const CAPTURE_EVENTS_PIPE: &str = r"\\.\pipe\RikkaInputCaptureEvents";
pub const PACKET_SIZE: usize = 24;

const MAGIC: u32 = 0x5249_4B31; // "RIK1"
const CAPTURE_EVT_MAGIC: u32 = 0x5249_4B32; // "RIK2"
const CAPTURE_CTL_MAGIC: u32 = 0x5249_4B33; // "RIK3"
const KIND_MOUSE: u8 = 1;
const KIND_KEYBOARD: u8 = 2;
const KIND_WAKE_DISPLAY: u8 = 3;
const KIND_PING: u8 = 4;

/// A single strictly-typed input operation forwarded to the SYSTEM input worker.
///
/// The worker intentionally accepts only primitive mouse/keyboard injection and
/// display-wake events — never shell commands, file paths, or arbitrary payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperPacket {
    Mouse {
        flags: u32,
        dx: i32,
        dy: i32,
        data: i32,
    },
    Keyboard {
        vk: u16,
        scan: u16,
        flags: u32,
    },
    WakeDisplay,
    Ping,
}

impl HelperPacket {
    pub fn encode(self) -> [u8; PACKET_SIZE] {
        let mut buf = [0u8; PACKET_SIZE];
        let (kind, flags, a, b, data) = match self {
            Self::Mouse {
                flags,
                dx,
                dy,
                data,
            } => (KIND_MOUSE, flags, dx, dy, data),
            Self::Keyboard { vk, scan, flags } => {
                (KIND_KEYBOARD, flags, i32::from(vk), i32::from(scan), 0)
            }
            Self::WakeDisplay => (KIND_WAKE_DISPLAY, 0, 0, 0, 0),
            Self::Ping => (KIND_PING, 0, 0, 0, 0),
        };
        buf[0] = kind;
        buf[4..8].copy_from_slice(&flags.to_le_bytes());
        buf[8..12].copy_from_slice(&a.to_le_bytes());
        buf[12..16].copy_from_slice(&b.to_le_bytes());
        buf[16..20].copy_from_slice(&data.to_le_bytes());
        buf[20..24].copy_from_slice(&MAGIC.to_le_bytes());
        buf
    }

    pub fn decode(buf: &[u8; PACKET_SIZE]) -> Option<Self> {
        let magic = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        if magic != MAGIC {
            return None;
        }
        let flags = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let a = i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let b = i32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
        let data = i32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
        match buf[0] {
            KIND_MOUSE => Some(Self::Mouse {
                flags,
                dx: a,
                dy: b,
                data,
            }),
            KIND_KEYBOARD => {
                let vk = u16::try_from(a).ok()?;
                let scan = u16::try_from(b).ok()?;
                Some(Self::Keyboard { vk, scan, flags })
            }
            KIND_WAKE_DISPLAY => Some(Self::WakeDisplay),
            KIND_PING => Some(Self::Ping),
            _ => None,
        }
    }
}

/// Low-level input event streamed from the SYSTEM capture worker to the
/// normal-integrity desktop app over `\\.\pipe\RikkaInputCapture`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureEvent {
    MouseMove {
        x: i32,
        y: i32,
        epoch: u32,
    },
    MouseButton {
        button: u8,
        down: bool,
    },
    MouseWheel {
        horizontal: bool,
        delta: i32,
    },
    Key {
        scan: u16,
        vk: u16,
        flags: u32,
        down: bool,
    },
}

const EVT_MOUSE_MOVE: u8 = 1;
const EVT_MOUSE_BUTTON: u8 = 2;
const EVT_MOUSE_WHEEL: u8 = 3;
const EVT_KEY: u8 = 4;

impl CaptureEvent {
    pub fn encode(self) -> [u8; PACKET_SIZE] {
        let mut buf = [0u8; PACKET_SIZE];
        match self {
            Self::MouseMove { x, y, epoch } => {
                buf[0] = EVT_MOUSE_MOVE;
                buf[8..12].copy_from_slice(&x.to_le_bytes());
                buf[12..16].copy_from_slice(&y.to_le_bytes());
                buf[16..20].copy_from_slice(&epoch.to_le_bytes());
            }
            Self::MouseButton { button, down } => {
                buf[0] = EVT_MOUSE_BUTTON;
                buf[1] = button;
                buf[2] = u8::from(down);
            }
            Self::MouseWheel { horizontal, delta } => {
                buf[0] = EVT_MOUSE_WHEEL;
                buf[1] = u8::from(horizontal);
                buf[8..12].copy_from_slice(&delta.to_le_bytes());
            }
            Self::Key {
                scan,
                vk,
                flags,
                down,
            } => {
                buf[0] = EVT_KEY;
                buf[1] = u8::from(down);
                buf[4..8].copy_from_slice(&flags.to_le_bytes());
                buf[8..10].copy_from_slice(&scan.to_le_bytes());
                buf[10..12].copy_from_slice(&vk.to_le_bytes());
            }
        }
        buf[20..24].copy_from_slice(&CAPTURE_EVT_MAGIC.to_le_bytes());
        buf
    }

    pub fn decode(buf: &[u8; PACKET_SIZE]) -> Option<Self> {
        let magic = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        if magic != CAPTURE_EVT_MAGIC {
            return None;
        }
        match buf[0] {
            EVT_MOUSE_MOVE => Some(Self::MouseMove {
                x: i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
                y: i32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
                epoch: u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]),
            }),
            EVT_MOUSE_BUTTON => {
                let button = buf[1];
                if button > 4 || buf[2] > 1 {
                    return None;
                }
                Some(Self::MouseButton {
                    button,
                    down: buf[2] != 0,
                })
            }
            EVT_MOUSE_WHEEL => {
                if buf[1] > 1 {
                    return None;
                }
                Some(Self::MouseWheel {
                    horizontal: buf[1] != 0,
                    delta: i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
                })
            }
            EVT_KEY => {
                if buf[1] > 1 {
                    return None;
                }
                Some(Self::Key {
                    down: buf[1] != 0,
                    flags: u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]),
                    scan: u16::from_le_bytes([buf[8], buf[9]]),
                    vk: u16::from_le_bytes([buf[10], buf[11]]),
                })
            }
            _ => None,
        }
    }
}

/// Control state pushed from the desktop app to the SYSTEM capture worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureControl {
    SetState {
        remote: bool,
        grab_keyboard: bool,
        pin_cursor: bool,
        pass_release: bool,
        watch_local_keys: bool,
        anchor_x: i32,
        anchor_y: i32,
        epoch: u32,
    },
    SetCursorPos {
        x: i32,
        y: i32,
    },
    Heartbeat,
}

const CTL_SET_STATE: u8 = 1;
const CTL_SET_CURSOR_POS: u8 = 2;
const CTL_HEARTBEAT: u8 = 3;

impl CaptureControl {
    pub fn encode(self) -> [u8; PACKET_SIZE] {
        let mut buf = [0u8; PACKET_SIZE];
        match self {
            Self::SetState {
                remote,
                grab_keyboard,
                pin_cursor,
                pass_release,
                watch_local_keys,
                anchor_x,
                anchor_y,
                epoch,
            } => {
                buf[0] = CTL_SET_STATE;
                buf[1] = u8::from(remote);
                buf[2] = u8::from(grab_keyboard);
                buf[3] = u8::from(pin_cursor);
                buf[4] = u8::from(watch_local_keys);
                buf[5] = u8::from(pass_release);
                buf[8..12].copy_from_slice(&anchor_x.to_le_bytes());
                buf[12..16].copy_from_slice(&anchor_y.to_le_bytes());
                buf[16..20].copy_from_slice(&epoch.to_le_bytes());
            }
            Self::SetCursorPos { x, y } => {
                buf[0] = CTL_SET_CURSOR_POS;
                buf[8..12].copy_from_slice(&x.to_le_bytes());
                buf[12..16].copy_from_slice(&y.to_le_bytes());
            }
            Self::Heartbeat => {
                buf[0] = CTL_HEARTBEAT;
            }
        }
        buf[20..24].copy_from_slice(&CAPTURE_CTL_MAGIC.to_le_bytes());
        buf
    }

    pub fn decode(buf: &[u8; PACKET_SIZE]) -> Option<Self> {
        let magic = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        if magic != CAPTURE_CTL_MAGIC {
            return None;
        }
        match buf[0] {
            CTL_SET_STATE => {
                if buf[1] > 1 || buf[2] > 1 || buf[3] > 1 || buf[4] > 1 || buf[5] > 1 {
                    return None;
                }
                Some(Self::SetState {
                    remote: buf[1] != 0,
                    grab_keyboard: buf[2] != 0,
                    pin_cursor: buf[3] != 0,
                    pass_release: buf[5] != 0,
                    watch_local_keys: buf[4] != 0,
                    anchor_x: i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
                    anchor_y: i32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
                    epoch: u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]),
                })
            }
            CTL_SET_CURSOR_POS => Some(Self::SetCursorPos {
                x: i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]),
                y: i32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]),
            }),
            CTL_HEARTBEAT => Some(Self::Heartbeat),
            _ => None,
        }
    }
}

// Movement may be superseded. Losing a transition must tear down the
// input epoch so the receiver releases any keys still held.
#[cfg(any(windows, test))]
pub(crate) fn queue_event(
    tx: &std::sync::mpsc::SyncSender<CaptureEvent>,
    event: CaptureEvent,
) -> bool {
    use std::sync::mpsc::TrySendError;
    matches!(
        tx.try_send(event),
        Ok(()) | Err(TrySendError::Full(CaptureEvent::MouseMove { .. }))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_queue_invalidates_a_lost_release_but_not_motion() {
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        let m = CaptureEvent::MouseMove {
            x: 1,
            y: 1,
            epoch: 0,
        };
        assert!(queue_event(&tx, m));
        assert!(queue_event(&tx, m));
        assert!(!queue_event(
            &tx,
            CaptureEvent::MouseButton {
                button: 0,
                down: false
            }
        ));
        assert!(!queue_event(
            &tx,
            CaptureEvent::Key {
                scan: 29,
                vk: 17,
                flags: 0,
                down: false
            }
        ));
    }
    #[test]
    fn roundtrips_all_packet_variants() {
        let samples = [
            HelperPacket::Mouse {
                flags: 0x8001,
                dx: -120,
                dy: 32768,
                data: -120,
            },
            HelperPacket::Keyboard {
                vk: 0x41,
                scan: 0x1E,
                flags: 0x0002,
            },
            HelperPacket::WakeDisplay,
            HelperPacket::Ping,
        ];
        for packet in samples {
            let encoded = packet.encode();
            assert_eq!(HelperPacket::decode(&encoded), Some(packet));
        }
    }

    #[test]
    fn rejects_invalid_magic_kind_or_out_of_range_key() {
        let mut bad_magic = HelperPacket::Ping.encode();
        bad_magic[23] ^= 0xFF;
        assert_eq!(HelperPacket::decode(&bad_magic), None);

        let mut bad_kind = HelperPacket::Ping.encode();
        bad_kind[0] = 99;
        assert_eq!(HelperPacket::decode(&bad_kind), None);

        let mut bad_vk = HelperPacket::Keyboard {
            vk: 0,
            scan: 0,
            flags: 0,
        }
        .encode();
        bad_vk[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(HelperPacket::decode(&bad_vk), None);
    }

    #[test]
    fn roundtrips_capture_events_and_controls() {
        let events = [
            CaptureEvent::MouseMove {
                x: -320,
                y: 1080,
                epoch: 42,
            },
            CaptureEvent::MouseButton {
                button: 4,
                down: true,
            },
            CaptureEvent::MouseWheel {
                horizontal: true,
                delta: -120,
            },
            CaptureEvent::Key {
                scan: 0x1E,
                vk: 0x41,
                flags: 0x80,
                down: false,
            },
        ];
        for ev in events {
            assert_eq!(CaptureEvent::decode(&ev.encode()), Some(ev));
        }

        let controls = [
            CaptureControl::SetState {
                remote: true,
                grab_keyboard: true,
                pin_cursor: true,
                pass_release: false,
                watch_local_keys: false,
                anchor_x: 960,
                anchor_y: 540,
                epoch: 7,
            },
            CaptureControl::SetState {
                remote: false,
                grab_keyboard: false,
                pin_cursor: false,
                pass_release: true,
                watch_local_keys: true,
                anchor_x: 0,
                anchor_y: 0,
                epoch: 8,
            },
            CaptureControl::SetCursorPos { x: 100, y: 200 },
            CaptureControl::Heartbeat,
        ];
        for ctl in controls {
            assert_eq!(CaptureControl::decode(&ctl.encode()), Some(ctl));
        }

        let mut bad_btn = CaptureEvent::MouseButton {
            button: 0,
            down: true,
        }
        .encode();
        bad_btn[1] = 9;
        assert_eq!(CaptureEvent::decode(&bad_btn), None);
    }
}
