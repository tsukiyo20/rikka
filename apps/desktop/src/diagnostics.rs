//! Session-only, allow-listed telemetry. Never retain a Snapshot or arbitrary error text.
use crate::{
    i18n::Strings,
    ui::{Kind, action, setting_row},
};
use nsh_core::{
    element::{Owner, blocking, reveal_path},
    file_dialog::{FileDialog, FileFilter},
    prelude::*,
};
use rikka_session::{FilePhase, ShareState, Snapshot, State};
use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::{self, Write as _},
    path::Path,
    sync::{LazyLock, Mutex},
    time::Instant,
};

const LIMIT: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Health {
    ready: bool,
    lan: Option<bool>,
    mdns: bool,
    network_denied: bool,
    paired: usize,
    connected: usize,
    displays: usize,
    input: &'static str,
    keyboard: bool,
    paused: bool,
    permission_warning: bool,
    transfers: usize,
    failures: usize,
    disk_full: bool,
    stopped: bool,
    recovery: bool,
}
impl From<&Snapshot> for Health {
    fn from(s: &Snapshot) -> Self {
        Self {
            ready: s.ready,
            lan: s.lan_available,
            mdns: s.discovery_running,
            network_denied: s.network_denied,
            paired: s.devices.iter().filter(|d| d.trusted).count(),
            connected: s
                .devices
                .iter()
                .filter(|d| d.state == State::Connected)
                .count(),
            displays: s.local_displays.len(),
            input: match s.share_state {
                ShareState::Idle => "idle",
                ShareState::Active(_) => "active",
                ShareState::Paused => "paused",
                ShareState::Unavailable(_) => "unavailable",
            },
            keyboard: s.keyboard,
            paused: s.options.all_paused,
            permission_warning: s.permissions_unsaved || s.review_permissions,
            transfers: s.transfers.len(),
            failures: s
                .transfers
                .values()
                .filter(|f| f.phase == FilePhase::Failed)
                .count(),
            disk_full: s.transfers.values().any(|f| f.disk_full),
            stopped: s.service_stopped,
            recovery: s.recovery,
        }
    }
}

struct History {
    start: Instant,
    last: Option<Health>,
    last_incident: u64,
    entries: VecDeque<(u64, String)>,
    peak_rtt: u32,
    peak_loss: u32,
    peak_inject: u32,
}
impl History {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            last: None,
            last_incident: 0,
            entries: VecDeque::new(),
            peak_rtt: 0,
            peak_loss: 0,
            peak_inject: 0,
        }
    }
    fn record(&mut self, event: String) {
        if self.entries.len() == LIMIT {
            self.entries.pop_front();
        }
        self.entries
            .push_back((self.start.elapsed().as_secs(), event));
    }
    fn observe(&mut self, s: &Snapshot) {
        for d in &s.devices {
            self.peak_rtt = self.peak_rtt.max(d.rtt_ms.unwrap_or(0));
        }
        for d in s.diagnostics.values() {
            self.peak_loss = self.peak_loss.max(d.loss_permille);
            self.peak_inject = self.peak_inject.max(d.peak_inject_us);
        }
        for &(seq, event) in &s.incidents {
            if seq > self.last_incident {
                self.record(format!("{event:?}"));
                self.last_incident = seq;
            }
        }
        let health = Health::from(s);
        if self.last.replace(health) != Some(health) {
            self.record(format!("{health:?}"));
        }
    }
    fn report(&self, s: &Snapshot) -> String {
        let mut text = format!(
            "Rikka {} {} {}\nuptime_s={} elevated={} beta={} rate_cap_hz={} peak_rtt_ms={} peak_loss_permille={} peak_inject_us={}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.start.elapsed().as_secs(),
            crate::elevated::is_elevated(),
            s.beta_updates,
            s.share_config.hz,
            self.peak_rtt,
            self.peak_loss,
            self.peak_inject
        );
        for (i, d) in s
            .devices
            .iter()
            .filter(|d| d.state == State::Connected)
            .enumerate()
        {
            let _ = writeln!(
                text,
                "peer={} rtt_ms={:?} jitter_ms={} effective_hz={} loss_permille={:?}",
                i + 1,
                d.rtt_ms,
                d.jitter_ms,
                d.effective_hz,
                s.diagnostics.get(&d.id).map(|v| v.loss_permille)
            );
        }
        for (elapsed, event) in &self.entries {
            let _ = writeln!(text, "+{elapsed}s {event}");
        }
        text
    }
}
static LOG: LazyLock<Mutex<History>> = LazyLock::new(|| Mutex::new(History::new()));
pub fn observe(s: &Snapshot) {
    LOG.lock().unwrap().observe(s);
}
#[cfg(feature = "release-updates")]
pub fn update(stage: &'static str) {
    tracing::info!(stage, "updater stage");
    LOG.lock().unwrap().record(format!("update {stage}"));
}

fn ensure_log_extension(path: &Path) -> std::path::PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("log"))
    {
        path.to_path_buf()
    } else {
        let mut os = path.as_os_str().to_os_string();
        os.push(".log");
        std::path::PathBuf::from(os)
    }
}

fn save(path: &Path, report: &str) -> io::Result<std::path::PathBuf> {
    let target = ensure_log_extension(path);
    let mut tmp =
        tempfile::NamedTempFile::new_in(target.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(report.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(&target)?;
    Ok(target)
}
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Export {
    #[default]
    Idle,
    Busy,
    Saved(std::path::PathBuf),
    Failed,
}

pub fn export_state() -> Signal<Export> {
    signal(Export::Idle)
}

pub fn row(t: &'static Strings, state: Signal<Snapshot>, status: Signal<Export>) -> View {
    let current = status.get();
    let hint = match &current {
        Export::Idle => t.diag_hint,
        Export::Busy => "…",
        Export::Saved(_) => t.diag_saved,
        Export::Failed => t.diag_error,
    };
    let mut controls = view().flex_row().items_center().gap(px(8.));
    if let Export::Saved(saved_path) = current {
        controls = controls.child(action(t.file_reveal, Kind::Quiet, move || {
            drop(reveal_path(&saved_path));
        }));
    }
    controls = controls.child(action(t.diag_export, Kind::Quiet, move || {
        if matches!(status.get_untracked(), Export::Busy) {
            return;
        }
        status.set(Export::Busy);
        let mut report = LOG.lock().unwrap().report(&state.get_untracked());
        Owner::detached().run(|| {
            spawn(async move {
                let result = match FileDialog::new()
                    .file_name("Rikka-diagnostics.log")
                    .filter(FileFilter::new("Log", ["log"]))
                    .save_file()
                    .await
                {
                    Ok(Some(path)) => match blocking(move || {
                        let full = crate::logging::full_logs();
                        if !full.is_empty() {
                            report.push_str("\n--- full log ---\n");
                            report.push_str(&full);
                        }
                        let bytes = report.len();
                        save(&path, &report).map(|saved| (saved, bytes))
                    })
                    .await
                    {
                        Ok(Ok((saved, bytes))) => {
                            tracing::info!(
                                path = %saved.display(),
                                bytes,
                                "exported diagnostics report"
                            );
                            Export::Saved(saved)
                        }
                        Ok(Err(err)) => {
                            tracing::warn!(error = %err, "failed to write diagnostics report");
                            Export::Failed
                        }
                        Err(err) => {
                            tracing::warn!(error = ?err, "diagnostics export worker failed");
                            Export::Failed
                        }
                    },
                    Ok(None) => {
                        tracing::info!("diagnostics report export cancelled");
                        Export::Idle
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "diagnostics save dialog failed");
                        Export::Failed
                    }
                };
                status.set(result);
            })
        });
    }));
    setting_row(t.diag_log, hint, controls)
}

#[test]
fn reports_exclude_identifiers_free_text_and_file_names() {
    let mut s = Snapshot {
        name: "PRIVATE".into(),
        notice: Some(rikka_session::SessionNotice::TrustNotSaved),
        share_state: ShareState::Unavailable(rikka_session::InputFailure::Capture),
        incidents: vec![(1, rikka_session::SessionIncident::Retrying)],
        ..Default::default()
    };
    s.diagnostics.insert(
        "PRIVATE".into(),
        rikka_session::Diagnostics {
            path: "192.168.1.2".into(),
            ..Default::default()
        },
    );
    s.transfers.insert(
        "PRIVATE".into(),
        rikka_session::Transfer {
            name: "PRIVATE.pdf".into(),
            ..Default::default()
        },
    );
    let mut log = History::new();
    for _ in 0..256 {
        log.observe(&s);
    }
    assert_eq!(log.entries.len(), 2);
    assert!(log.report(&s).contains("Retrying"));
    for _ in 0..256 {
        s.ready = !s.ready;
        log.observe(&s);
    }
    assert_eq!(log.entries.len(), LIMIT);
    let out = log.report(&s);
    assert!(!out.contains("PRIVATE") && !out.contains("192.168"));
    let dir = tempfile::tempdir().unwrap();
    // Extensionless names (common in Windows save dialogs) auto-append `.log`.
    let no_ext = dir.path().join("Rikka-diagnostics");
    save(&no_ext, &out).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("Rikka-diagnostics.log")).unwrap(),
        out
    );
    // Non-.log extensions never overwrite the original path; they append `.log`.
    let other = dir.path().join("data.sqlite");
    save(&other, &out).unwrap();
    assert!(!other.exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("data.sqlite.log")).unwrap(),
        out
    );
    let file = dir.path().join("rikka.log");
    save(&file, &out).unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), out);
}
