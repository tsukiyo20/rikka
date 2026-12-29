//! The background path owns advisory metadata only. Manual checks always use
//! the installer's fresh, independently verified manifest.
use nsh_core::{
    element::{Owner, Spawned, blocking, global, network, set_timeout, wake_count},
    prelude::*,
};
use rikka_session::{FilePhase, Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(all(target_os = "macos", feature = "mac-split"))]
mod split;
#[cfg(all(target_os = "macos", feature = "mac-split"))]
pub(crate) use split::{Action, Status, apply, install_remote, mirror, status};
const INTERVAL: u64 = 24 * 3600;
const LATER: u64 = 24 * 3600;
const START: u64 = 30;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
struct Saved {
    disabled: bool,
    build: String,
    beta: bool,
    success: Option<u64>,
    offer: Option<String>,
    later: Option<(String, u64)>,
}

impl Saved {
    fn load(path: &std::path::Path) -> Self {
        std::fs::read(path)
            .ok()
            .filter(|bytes| bytes.len() <= 8192)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    fn save(&self, path: &std::path::Path) -> io::Result<()> {
        let root = path.parent().ok_or(io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(root)?;
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.persist(path)?;
        Ok(())
    }
}

fn path() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join(rikka_session::application_id())
            .join("update-schedule.json"),
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Default, Clone)]
struct Schedule {
    saved: Saved,
    ready: bool,
    online: bool,
    due: u64,
    failures: u8,
    generation: u64,
    running: bool,
    manual_channel: Option<bool>,
    save_failed: bool,
}

impl Schedule {
    fn observe(&mut self, beta: bool, online: bool, time: u64) {
        let first = !self.ready;
        let changed = self.saved.beta != beta;
        if first || changed {
            self.ready = true;
            self.generation += 1;
            self.failures = 0;
            if changed
                || self.saved.build != VERSION
                || self.saved.success.is_some_and(|v| v > time)
            {
                self.saved.build = VERSION.into();
                self.saved.beta = beta;
                self.saved.success = None;
                self.saved.offer = None;
            }
            self.due = if first {
                self.saved
                    .success
                    .map_or(0, |t| t + INTERVAL)
                    .max(time + START)
            } else {
                time
            };
        } else if online && !self.online && self.failures > 0 {
            self.due = time;
        }
        self.online = online;
        if self
            .saved
            .later
            .as_ref()
            .is_some_and(|(_, until)| *until <= time || *until > time + LATER)
        {
            self.saved.later = None;
        }
        // Don't strand a timer after a backwards wall-clock correction.
        if self.due > time + INTERVAL {
            self.due = time + START;
        }
    }

    fn deadline(&self, blocked: bool) -> Option<u64> {
        if !self.ready || self.saved.disabled {
            return None;
        }
        let check = (!blocked && self.online && !self.running).then_some(self.due);
        let reminder = self.saved.later.as_ref().map(|(_, until)| *until);
        check.into_iter().chain(reminder).min()
    }

    fn begin(&mut self, time: u64, blocked: bool) -> Option<(u64, bool)> {
        if !self.ready
            || self.saved.disabled
            || !self.online
            || self.running
            || blocked
            || time < self.due
        {
            return None;
        }
        self.running = true;
        Some((self.generation, self.saved.beta))
    }

    fn finish(&mut self, generation: u64, result: Result<Option<String>, ()>, time: u64) {
        self.running = false;
        if self.generation != generation {
            return;
        }
        match result {
            Ok(version) => {
                self.saved.success = Some(time);
                self.saved.offer = version;
                self.failures = 0;
                self.due = time + INTERVAL;
            }
            Err(()) => {
                self.due = time
                    + match self.failures {
                        0 => 300,
                        1 => 1800,
                        _ => 7200,
                    };
                self.failures = self.failures.saturating_add(1);
            }
        }
    }

    fn enable(&mut self, enabled: bool, time: u64) {
        self.generation += 1;
        self.saved.disabled = !enabled;
        self.failures = 0;
        self.due = time;
        if !enabled {
            self.saved.offer = None;
            self.saved.success = None;
        }
    }

    fn visible(&self) -> Option<String> {
        self.saved.offer.clone().filter(|v| {
            self.ready
                && !self.saved.disabled
                && !self.saved.later.as_ref().is_some_and(|(id, _)| id == v)
        })
    }
}

fn store(mut next: Schedule) {
    let slot = global::<Schedule>();
    if slot.with_untracked(|old| old.saved != next.saved) || next.save_failed {
        next.save_failed = path().is_none_or(|p| next.saved.save(&p).is_err());
        if next.save_failed {
            tracing::warn!("could not persist automatic update settings");
        }
    }
    let badge = global::<Badge>();
    let visible = next.visible();
    if badge.with_untracked(|b| b.0 != visible) {
        badge.set(Badge(visible));
    }
    slot.set(next);
}

#[derive(Clone, Default)]
struct Badge(Option<String>);

pub(crate) fn notice() -> Option<String> {
    global::<Badge>().get().0
}

pub(super) fn preferences() -> (bool, bool, Option<String>) {
    let s = global::<Schedule>().get();
    (!s.saved.disabled, s.save_failed, s.saved.offer)
}

pub(super) fn toggle(enabled: bool) {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if split::send(Action::Toggle(enabled)) {
        return;
    }
    let mut s = global::<Schedule>().get_untracked();
    s.enable(enabled, now());
    store(s);
}

pub(super) fn manual(beta: bool) {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if split::send(Action::Manual(beta)) {
        return;
    }
    // Manual requests take priority over any already dispatched metadata read.
    global::<Schedule>().update(|s| {
        s.generation += 1;
        s.manual_channel = Some(beta);
    });
}

pub(super) fn current(beta: bool) {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if split::send(Action::Current(beta)) {
        return;
    }
    let mut s = global::<Schedule>().get_untracked();
    if s.saved.beta == beta && s.manual_channel == Some(beta) && !s.saved.disabled {
        s.saved.later = None;
        s.finish(s.generation, Ok(None), now());
        store(s);
    }
}

pub(super) fn later(version: &str) {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if split::send(Action::Later(version.to_owned())) {
        return;
    }
    let mut s = global::<Schedule>().get_untracked();
    if s.manual_channel != Some(s.saved.beta) || s.saved.disabled {
        return;
    }
    s.defer(version, now());
    store(s);
}

impl Schedule {
    fn defer(&mut self, version: &str, time: u64) {
        self.saved.offer = Some(version.to_owned());
        self.saved.success = Some(time);
        self.saved.later = Some((version.to_owned(), time + LATER));
        self.due = time + INTERVAL;
        self.failures = 0;
    }
}

fn blocked() -> bool {
    let local = super::progress::busy().is_some() || super::recovery::pending();
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    let local = local || split::busy();
    local
}
fn tick() {
    let slot = global::<Schedule>();
    let mut s = slot.get_untracked();
    let time = now();
    if s.saved
        .later
        .as_ref()
        .is_some_and(|(_, until)| *until <= time)
    {
        s.saved.later = None;
    }
    let blocked = blocked();
    let job = s.begin(time, blocked);
    store(s);
    let Some((generation, beta)) = job else {
        return;
    };
    Owner::detached().run(|| {
        spawn(async move {
            let result = blocking(move || super::feed::latest(beta)).await;
            let checked = match result {
                Ok(Ok(offer)) => Ok(offer),
                _ => {
                    tracing::warn!(beta, "background update metadata unavailable");
                    Err(())
                }
            };
            let mut s = slot.get_untracked();
            s.finish(generation, checked, now());
            store(s);
        })
    });
}

pub(super) fn start(beta: bool) {
    let mut s = global::<Schedule>().get_untracked();
    s.observe(beta, s.online, now());
    store(s);
}

pub(crate) fn install(state: Signal<Snapshot>) {
    if !super::available() {
        return;
    }
    let slot = global::<Schedule>();
    let saved = path().map(|p| Saved::load(&p)).unwrap_or_default();
    slot.set(Schedule {
        saved,
        ..Default::default()
    });
    #[cfg(windows)]
    windows_reconnect();
    let inputs =
        computed(move || state.with(|s| (s.beta_updates && super::channels(), s.lan_available)));
    effect(move || {
        let (beta, lan) = inputs.get();
        let net = network();
        let _ = wake_count();
        let online = if net.kind == nsh_core::platform::NetworkKind::Unknown {
            lan != Some(false)
        } else {
            net.online()
        };
        let mut s = slot.get_untracked();
        // Startup recovery suppresses the initial check, but dismissing its
        // banner must still leave the scheduler armed.
        if s.ready || super::recovery::pending() {
            s.observe(beta, online, now());
        } else {
            s.online = online;
        }
        store(s);
    });
    install_alarm(tick);
}

fn install_alarm(callback: impl Fn() + Copy + 'static) {
    let slot = global::<Schedule>();
    // Arm one timer, replacing it on wake, connectivity, channel or busy changes.
    // No periodic polling or background task when automatic checks are disabled.
    let alarm = std::cell::RefCell::new(None::<Spawned<()>>);
    effect(move || {
        if let Some(timer) = alarm.take() {
            timer.cancel();
        }
        let s = slot.get();
        let blocked = blocked();
        if let Some(deadline) = s.deadline(blocked) {
            let delay = Duration::from_secs(deadline.saturating_sub(now()));
            alarm.replace(Some(set_timeout(delay, callback)));
        }
    });
}

// Windows does not expose connection changes through NSH's network() yet.
// Do not treat a failed Windows connectivity probe as permission to block
// scheduled checks. Only use the positive transition as a retry hint.
#[cfg(windows)]
fn windows_reconnect() {
    use windows::Networking::Connectivity::{
        NetworkConnectivityLevel, NetworkInformation as NetworkInfo,
        NetworkStatusChangedEventHandler,
    };
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let handler = NetworkStatusChangedEventHandler::new(move |_| {
        let online = NetworkInfo::GetInternetConnectionProfile()
            .and_then(|p| p.GetNetworkConnectivityLevel())
            .is_ok_and(|level| level == NetworkConnectivityLevel::InternetAccess);
        tx.send_if_modified(|old| {
            let changed = *old != online;
            *old = online;
            changed
        });
        Ok(())
    });
    let Ok(token) = NetworkInfo::NetworkStatusChanged(&handler) else {
        return;
    };
    nsh_core::element::cleanup(move || {
        let _ = NetworkInfo::RemoveNetworkStatusChanged(token);
    });
    spawn(async move {
        while rx.changed().await.is_ok() {
            if *rx.borrow_and_update() {
                let mut s = global::<Schedule>().get_untracked();
                if s.ready && !s.saved.disabled && (!s.online || s.failures > 0) {
                    s.online = true;
                    if s.failures > 0 {
                        s.due = now();
                    }
                    store(s);
                }
            }
        }
    });
}

fn active(phase: &FilePhase) -> bool {
    matches!(
        phase,
        FilePhase::Preparing | FilePhase::Sending | FilePhase::Receiving | FilePhase::Verifying
    )
}

pub(super) fn transferring() -> bool {
    crate::CLIENT.get().is_some_and(|client| {
        client
            .snapshot()
            .transfers
            .values()
            .any(|f| active(&f.phase))
    })
}

pub(super) async fn can_restart(t: &crate::i18n::Strings) -> bool {
    if transferring() {
        transfer_notice(t).await;
        return false;
    }
    true
}

pub(super) async fn transfer_notice(t: &crate::i18n::Strings) {
    super::recovery::dismiss();
    super::progress::prompt(t.file_files.into(), t.update_transfer.into(), t, false).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ready() -> Schedule {
        let mut s = Schedule::default();
        s.observe(false, true, 100);
        s
    }

    #[component]
    fn ReminderFixture() -> impl IntoElement {
        let slot = global::<Schedule>();
        let count = signal(0);
        install_alarm(move || {
            count.update(|n| *n += 1);
            let mut s = slot.get_untracked();
            s.running = true;
            s.saved.offer = Some("2.0".into());
            // Only exercise reactive state, never write actual preferences.
            slot.set(s.clone());
            store(s);
        });
        nsh_core::element::desktop::window()
            .id("main")
            .content(move || {
                view()
                    .child(crate::ui::action(
                        "Due",
                        crate::ui::Kind::Quiet,
                        move || {
                            let mut s = ready();
                            s.due = now();
                            slot.set(s);
                        },
                    ))
                    .child(dynamic(move || {
                        text(format!("{}:{}", count.get(), notice().unwrap_or_default()))
                    }))
                    .child(super::super::progress::strip())
                    .child(crate::ui::modal_host())
            })
    }

    #[test]
    fn due_alarm_updates_only_badge_without_foreground_progress() {
        use nsh_testing::{Headless, windowed_root};
        let mut app = Headless::start(nsh_engine::EngineConfig::new(windowed_root::<
            ReminderFixture,
        >()))
        .unwrap();
        app.wait_for("Due").unwrap();
        app.press("Due").unwrap();
        app.wait_for("1:2.0").unwrap();
    }

    #[test]
    fn silent_failure_preserves_offer_and_manual_check_supersedes_stale_result() {
        let mut s = ready();
        s.saved.offer = Some("2.0".into());
        let (g, _) = s.begin(130, false).unwrap();
        s.finish(g, Err(()), 130);
        assert_eq!(s.visible().as_deref(), Some("2.0"));
        let (g, _) = s.begin(430, false).unwrap();
        s.generation += 1;
        s.defer("2.1", 431);
        s.finish(g, Ok(None), 432);
        assert_eq!(s.saved.offer.as_deref(), Some("2.1"));
        assert!(s.visible().is_none());
    }

    #[test]
    fn startup_sleep_and_busy_checks_coalesce() {
        let mut s = ready();
        assert_eq!(s.deadline(false), Some(130));
        assert!(s.begin(129, false).is_none());
        assert!(s.begin(130, true).is_none());
        let (g, beta) = s.begin(130, false).unwrap();
        assert!(!beta);
        assert!(s.begin(131, false).is_none());
        assert!(s.deadline(false).is_none());
        s.finish(g, Ok(None), 132);
        s.observe(false, true, 132 + 12 * 3600);
        assert!(s.begin(132 + 12 * 3600, false).is_none());
        assert_eq!(INTERVAL, 86400);
        assert_eq!(s.deadline(false), Some(132 + INTERVAL));
        s.observe(false, true, 132 + 2 * INTERVAL);
        assert!(s.begin(132 + 2 * INTERVAL, false).is_some());
        assert!(s.begin(132 + 2 * INTERVAL, false).is_none());
    }

    #[test]
    fn retries_back_off_until_success_or_recovery() {
        let mut s = ready();
        let mut time = 130;
        for delay in [300, 1800, 7200, 7200] {
            let (g, _) = s.begin(time, false).unwrap();
            s.finish(g, Err(()), time);
            time += delay;
            assert_eq!(s.deadline(false), Some(time));
            assert!(s.begin(time - 1, false).is_none());
        }
        s.observe(false, false, time - 50);
        assert_eq!(s.deadline(false), None);
        s.observe(false, true, time - 40);
        let (g, _) = s.begin(time - 40, false).unwrap();
        s.finish(g, Ok(None), time - 40);
        s.observe(false, false, time - 30);
        s.observe(false, true, time - 20);
        assert_eq!(s.deadline(false), Some(time - 40 + INTERVAL));
    }

    #[test]
    fn stale_checks_cannot_overwrite_a_channel_change_or_opt_out() {
        let mut s = ready();
        let (g, _) = s.begin(130, false).unwrap();
        s.observe(true, true, 131);
        s.finish(g, Ok(Some("stable".into())), 132);
        assert_eq!(s.visible(), None);
        let (g, beta) = s.begin(132, false).unwrap();
        assert!(beta);
        s.enable(false, 133);
        s.finish(g, Ok(Some("beta".into())), 134);
        assert_eq!(s.visible(), None);
        assert_eq!(s.deadline(false), None);
        s.observe(false, true, 135);
        assert!(s.begin(135, false).is_none());
        s.enable(true, 136);
        assert!(s.begin(136, false).is_some());
    }

    #[test]
    fn later_is_persistent_expires_and_does_not_hide_newer_versions() {
        let mut s = ready();
        s.defer("2.0", 150);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("schedule.json");
        s.saved.save(&path).unwrap();
        let mut restarted = Schedule {
            saved: Saved::load(&path),
            ..Default::default()
        };
        restarted.observe(false, true, 200);
        assert_eq!(restarted.visible(), None);
        assert_eq!(restarted.deadline(false), Some(150 + INTERVAL));
        assert_eq!(restarted.deadline(true), Some(150 + LATER));
        restarted.observe(false, true, 150 + LATER);
        assert_eq!(restarted.visible().as_deref(), Some("2.0"));
        s.observe(true, true, 151);
        let (g, _) = s.begin(151, false).unwrap();
        s.finish(g, Ok(Some("2.1".into())), 151);
        assert_eq!(s.visible().as_deref(), Some("2.1"));
        s.enable(false, 60000);
        s.saved.save(&path).unwrap();
        assert!(Saved::load(&path).disabled);
    }

    #[test]
    fn new_build_and_clock_rollback_discard_stale_badges() {
        for (build, time) in [("old", 300), (VERSION, 1)] {
            let mut s = Schedule {
                saved: Saved {
                    build: build.into(),
                    success: Some(200),
                    offer: Some("2".into()),
                    ..Default::default()
                },
                ..Default::default()
            };
            s.observe(false, true, time);
            assert_eq!(s.visible(), None);
            assert_eq!(s.deadline(false), Some(time + START));
        }
    }

    #[test]
    fn protect_transfers_during_preparation_copy_and_verification() {
        use FilePhase::*;
        for phase in [Preparing, Sending, Receiving, Verifying] {
            assert!(active(&phase));
        }
        for phase in [Failed, Done, Copied, Deferred] {
            assert!(!active(&phase));
        }
    }
}
