//! Read-only physical monitor inventory. A single worker coalesces refresh requests.
//! No I/O on the UI, session, or input hook threads.
use orvyn_session::{InputStatus, Probe};
use std::sync::{
    OnceLock,
    mpsc::{SyncSender, sync_channel},
};

#[cfg(target_os = "macos")]
mod mac;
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
            while rx.recv().is_ok() {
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
fn fingerprint(edid: &[u8]) -> Option<String> {
    use ring::digest::{SHA256, digest};
    let e = edid.get(..128)?;
    if e[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
        || e.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
    {
        return None;
    }
    // Inputs can advertise different modes, extension blocks and color data.
    // Only compare vendor/product plus a non-placeholder serial, never the model alone.
    let text = e[54..126]
        .as_chunks::<18>()
        .0
        .iter()
        .find(|d| d[..5] == [0, 0, 0, 255, 0])
        .and_then(|d| std::str::from_utf8(&d[5..]).ok())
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
    let bytes = [b"orvyn-panel-v1".as_slice(), &e[8..12], serial.as_bytes()].concat();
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
