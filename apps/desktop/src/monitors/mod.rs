//! Physical monitor inventory and guarded input changes. A single worker coalesces refresh requests.
//! No I/O on the UI, session, or input hook threads.
use rikka_session::{InputStatus, Probe};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
    mpsc::{RecvTimeoutError, SyncSender, sync_channel},
};
use std::time::Duration;

static POLL_SHARED_MONITORS: AtomicBool = AtomicBool::new(false);
const SHARED_MONITOR_POLL_INTERVAL: Duration = Duration::from_secs(6);

pub fn set_shared_monitor_polling(enabled: bool) {
    POLL_SHARED_MONITORS.store(enabled, Ordering::Release);
}

pub mod external;
#[cfg(target_os = "macos")]
mod mac;
pub mod profiles;
#[cfg(windows)]
mod windows;

pub fn refresh() {
    let Some(client) = crate::CLIENT.get() else {
        return;
    };
    static REQUEST: OnceLock<SyncSender<()>> = OnceLock::new();
    let tx = REQUEST.get_or_init(|| {
        let (tx, rx) = sync_channel(1);
        std::thread::spawn(move || {
            loop {
                match rx.recv_timeout(SHARED_MONITOR_POLL_INTERVAL) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => {
                        if !POLL_SHARED_MONITORS.load(Ordering::Acquire) {
                            continue;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                let _guard = BUS.lock().unwrap_or_else(|e| e.into_inner());
                #[cfg(target_os = "macos")]
                let results = mac::read();
                #[cfg(windows)]
                let results = windows::read();
                #[cfg(not(any(windows, target_os = "macos")))]
                let results = Vec::new();
                client.send(crate::Command::ProbeResults(results));
            }
        });
        tx
    });
    let _ = tx.try_send(());
}

#[cfg(any(windows, target_os = "macos", test))]
fn base_block(edid: &[u8]) -> Option<&[u8]> {
    let e = edid.get(..128)?;
    if e[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
        || e.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
    {
        return None;
    }
    Some(e)
}

#[cfg(any(windows, test))]
fn model_name(edid: &[u8]) -> Option<String> {
    base_block(edid)?[54..126]
        .as_chunks::<18>()
        .0
        .iter()
        .filter(|d| d[..5] == [0, 0, 0, 0xfc, 0])
        .find_map(|d| {
            let bytes = d[5..].split(|b| matches!(b, 0 | 10 | 13)).next()?;
            let name = std::str::from_utf8(bytes).ok()?.trim();
            (!name.is_empty() && name.bytes().all(|b| (32..127).contains(&b)))
                .then(|| name.to_owned())
        })
}

#[cfg(any(windows, test))]
pub(super) fn generic(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("pnp") || n.starts_with("generic") || n.starts_with("display ") || n.is_empty()
}

#[cfg(any(windows, target_os = "macos", test))]
fn vendor_code(id: u16) -> Option<String> {
    let letters = [(id >> 10) & 31, (id >> 5) & 31, id & 31];
    if id & 0x8000 != 0 || !letters.iter().all(|n| (1..=26).contains(n)) {
        return None;
    }
    Some(
        letters
            .into_iter()
            .map(|n| char::from(b'@' + n as u8))
            .collect(),
    )
}

#[cfg(any(windows, test))]
fn edid_size(edid: &[u8]) -> Option<(u16, u16)> {
    let e = base_block(edid)?;
    for d in e[54..126].as_chunks::<18>().0 {
        if d[0] == 0 && d[1] == 0 {
            continue;
        }
        let w = u16::from(d[12]) | (u16::from(d[14] & 0xf0) << 4);
        let h = u16::from(d[13]) | (u16::from(d[14] & 15) << 8);
        if w >= 30 && h >= 30 {
            return Some((w, h));
        }
    }
    (e[21] > 0 && e[22] > 0).then_some((u16::from(e[21]) * 10, u16::from(e[22]) * 10))
}

#[cfg(any(windows, target_os = "macos", test))]
fn fingerprint(edid: &[u8]) -> Option<String> {
    use ring::digest::{SHA256, digest};
    let e = base_block(edid)?;
    // Inputs can advertise different modes, extension blocks and color data.
    // Only compare vendor/product plus a non-placeholder serial, never the model alone.
    let text = e[54..126]
        .as_chunks::<18>()
        .0
        .iter()
        .find(|d| d[..5] == [0, 0, 0, 255, 0])
        .and_then(|d| d[5..].split(|b| matches!(b, 0 | 10 | 13)).next())
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map(|s| s.trim_matches(|c: char| c.is_whitespace() || c == '\0'))
        .filter(|s| {
            s.len() >= 4
                && s.bytes().all(|b| b.is_ascii_graphic())
                && s.bytes().any(|b| b != s.as_bytes()[0])
        });
    let serial = match text {
        Some(s) => s.to_owned(),
        None => match u32::from_le_bytes(e[12..16].try_into().ok()?) {
            0 | 1 | u32::MAX => return None,
            n => n.to_string(),
        },
    };
    let bytes = [b"rikka-panel-v1".as_slice(), &e[8..12], serial.as_bytes()].concat();
    Some(
        digest(&SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect(),
    )
}

#[cfg(any(windows, target_os = "macos"))]
fn display_id(stable: &str) -> String {
    format!(
        "{:?}",
        nsh_core::desktop::DisplayId::from_name(stable.as_bytes())
    )
}

#[cfg(test)]
#[test]
fn physical_identity_ignores_timing_and_rejects_bad_or_generic_serials() {
    let mut e = [0u8; 128];
    e[1..7].fill(255);
    let seal = |e: &mut [u8; 128]| e[127] = e[..127].iter().fold(0u8, |a, b| a.wrapping_sub(*b));
    seal(&mut e);
    assert_eq!(fingerprint(&e), None);
    assert_eq!(vendor_code(20588).as_deref(), Some("TCL"));
    assert_eq!(vendor_code(0), None);
    e[21] = 70;
    e[22] = 39;
    seal(&mut e);
    assert_eq!(edid_size(&e), Some((700, 390)));
    e[57] = 0xfc;
    e[59..67].copy_from_slice(b"R32U81\n ");
    assert_eq!(model_name(&e), None);
    seal(&mut e);
    assert_eq!(model_name(&e).as_deref(), Some("R32U81"));
    assert!(generic("Generic PnP Monitor"));
    assert!(!generic("TCL R32U81"));
    e[12] = 1;
    seal(&mut e);
    assert_eq!(fingerprint(&e), None);
    e[12] = 76;
    seal(&mut e);
    let id = fingerprint(&e).unwrap();
    e[80] = 1;
    assert_eq!(fingerprint(&e), None);
    seal(&mut e);
    assert_eq!(fingerprint(&e), Some(id.clone()));
    e[12] += 1;
    seal(&mut e);
    assert_ne!(fingerprint(&e), Some(id));
}

static BUS: std::sync::Mutex<()> = std::sync::Mutex::new(());
struct Change<'a> {
    started: std::time::Instant,
    screen: &'a str,
    expected: u16,
    target: u16,
    attempted: bool,
}
impl Change<'_> {
    fn permits(&self, id: &str, status: InputStatus) -> bool {
        self.started.elapsed() < std::time::Duration::from_secs(2)
            && !self.attempted
            && self.screen == id
            && self.expected != self.target
            && self.target != 0
            && self.expected != 0
            && status == InputStatus::Source(self.expected)
    }
}
pub fn switch_input_async(screen: String, expected: u16, target: u16) {
    std::thread::spawn(move || {
        if ddc(&screen, expected, target) {
            refresh();
        }
    });
}

pub fn ddc(screen: &str, expected: u16, target: u16) -> bool {
    // A peer may have just finished another panel and triggered a refresh.
    // Wait briefly on this worker, never queue a delayed hardware change.
    let started = std::time::Instant::now();
    let _guard = loop {
        match BUS.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::WouldBlock)
                if started.elapsed() < std::time::Duration::from_millis(800) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(_) => {
                tracing::warn!(
                    stage = "bus_lock",
                    expected,
                    target,
                    result = false,
                    "DDC bus busy; aborted"
                );
                return false;
            }
        }
    };

    #[cfg(target_os = "macos")]
    use mac::scan;
    #[cfg(windows)]
    use windows::scan;
    #[cfg(any(windows, target_os = "macos"))]
    {
        let mut job = Change {
            started,
            screen,
            expected,
            target,
            attempted: false,
        };
        let results = scan(Some(&mut job));
        let matched_count = results.iter().filter(|(id, _)| id == screen).count();
        let live_status = results
            .iter()
            .find(|(id, _)| id == screen)
            .map(|(_, p)| p.input);
        if expected != target {
            if job.attempted {
                tracing::info!(
                    stage = "write",
                    expected,
                    target,
                    ?live_status,
                    matched_count,
                    result = true,
                    "DDC input switch command sent"
                );
            } else {
                tracing::warn!(
                    stage = "write",
                    expected,
                    target,
                    ?live_status,
                    matched_count,
                    result = false,
                    "DDC input switch skipped by preflight check"
                );
            }
            return job.attempted;
        }
        let verified = matched_count == 1
            && results
                .iter()
                .any(|(id, p)| id == screen && p.input == InputStatus::Source(target));
        if verified {
            tracing::info!(
                stage = "verify",
                expected,
                target,
                ?live_status,
                matched_count,
                result = true,
                "DDC verify read matched"
            );
        } else {
            tracing::debug!(
                stage = "verify",
                expected,
                target,
                ?live_status,
                matched_count,
                result = false,
                "DDC verify read pending"
            );
        }
        verified
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

#[test]
fn source_change_requires_exact_display_and_live_port() {
    let mut job = Change {
        started: std::time::Instant::now(),
        screen: "panel",
        expected: 18,
        target: 15,
        attempted: false,
    };
    assert!(!job.permits("other", InputStatus::Source(18)));
    assert!(!job.permits("panel", InputStatus::Source(17)));
    assert!(!job.permits("panel", InputStatus::NoReply));
    assert!(job.permits("panel", InputStatus::Source(18)));
    job.attempted = true;
    assert!(!job.permits("panel", InputStatus::Source(18)));
}

#[test]
fn edid_fingerprint_stops_at_newline_and_rejects_bad_checksum() {
    let mut edid = [0u8; 128];
    edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    edid[8..12].copy_from_slice(&[0x10, 0xac, 0x34, 0x12]);
    // Descriptor 0: 0xFF serial with '\n' followed by invalid UTF-8 padding bytes.
    edid[54..59].copy_from_slice(&[0, 0, 0, 255, 0]);
    edid[59..68].copy_from_slice(b"SN987654\n");
    edid[68..72].copy_from_slice(&[0xff, 0xfe, 0x80, 0x81]);
    let sum = edid[..127].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    edid[127] = 0u8.wrapping_sub(sum);

    assert!(fingerprint(&edid).is_some());
    // Corrupt checksum must be rejected.
    edid[127] ^= 1;
    assert!(fingerprint(&edid).is_none());
    // Truncated EDID must be rejected without panicking.
    assert!(fingerprint(&edid[..64]).is_none());
}
