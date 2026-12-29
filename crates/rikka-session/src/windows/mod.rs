//! Local window placement. No window identifiers enter a peer announcement.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Weak;

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod platform;
#[cfg(windows)]
#[path = "win.rs"]
mod platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum WindowAction {
    Remember,
    Restore,
    Forget,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum WindowStatus {
    #[default]
    Idle,
    Busy,
    Saved(usize),
    Restored {
        matched: usize,
        total: usize,
    },
    Permission,
    Unavailable,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Frame {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Saved {
    app: String,
    instance: u64,
    display: Id,
    relative: Frame,
    width: i32,
    height: i32,
}
struct Window<T> {
    app: String,
    instance: u64,
    frame: Frame,
    handle: T,
}

fn app_key(name: &str) -> String {
    hex::encode(ring::digest::digest(&ring::digest::SHA256, name.as_bytes()))
}

impl Frame {
    fn overlap(self, d: &DisplayInfo) -> i64 {
        let axis = |a: i32, w: i32, b: i32, h: i32| {
            ((i64::from(a) + i64::from(w)).min(i64::from(b) + i64::from(h)) - i64::from(a.max(b)))
                .max(0)
        };
        axis(self.x, self.w, d.x, d.width) * axis(self.y, self.h, d.y, d.height)
    }
}
impl Saved {
    fn capture<T>(w: &Window<T>, screens: &[DisplayInfo]) -> Option<Self> {
        let f = w.frame;
        if !(64..=131072).contains(&f.w) || !(32..=131072).contains(&f.h) {
            return None;
        }
        // Include excluded outputs in this comparison. A small overlap with a
        // visible neighbour must not capture a window on an invisible desktop.
        let d = screens.iter().max_by_key(|d| f.overlap(d))?;
        if d.hidden || f.overlap(d) == 0 {
            return None;
        }
        Some(Self {
            app: w.app.clone(),
            instance: w.instance,
            display: d.id.clone(),
            relative: Frame {
                x: f.x - d.x,
                y: f.y - d.y,
                ..f
            },
            width: d.width,
            height: d.height,
        })
    }
    fn target(&self, screens: &[DisplayInfo]) -> Option<Frame> {
        let d = screens.iter().find(|d| d.id == self.display && !d.hidden)?;
        let axis = |offset: i32, size: i32, old: i32, start: i32, span: i32| {
            if old <= 0 || span <= 0 || size <= 0 {
                return None;
            }
            let scale = |v: i32| (f64::from(v) * f64::from(span) / f64::from(old)).round() as i32;
            let size = scale(size).clamp(1, span);
            Some((start + scale(offset).clamp(0, span - size), size))
        };
        let f = self.relative;
        let (x, w) = axis(f.x, f.w, self.width, d.x, d.width)?;
        let (y, h) = axis(f.y, f.h, self.height, d.y, d.height)?;
        Some(Frame { x, y, w, h })
    }
}

enum Outcome {
    Captured(Vec<Saved>),
    Status(WindowStatus),
}
fn arrange<T>(
    windows: Vec<Window<T>>,
    work: &Work,
    mut place: impl FnMut(&T, Frame) -> bool,
) -> Outcome {
    let Some(saved) = &work.saved else {
        let records: Vec<_> = windows
            .iter()
            .filter_map(|w| Saved::capture(w, &work.screens))
            .collect();
        return if records.is_empty() || records.len() > 256 {
            Outcome::Status(WindowStatus::Unavailable)
        } else {
            Outcome::Captured(records)
        };
    };
    let mut matched = 0;
    for record in saved {
        if work.cancelled() {
            return Outcome::Status(WindowStatus::Cancelled);
        }
        let Some(target) = record.target(&work.screens) else {
            continue;
        };
        let mut candidates = windows.iter().filter(|w| w.app == record.app);
        let Some(first) = candidates.next() else {
            continue;
        };
        // A relaunched app gets a new window ID. Only fall back to app
        // identity if the association is unambiguous in both directions.
        let window = if candidates.next().is_none()
            && saved.iter().filter(|r| r.app == record.app).count() == 1
        {
            // If the process is still alive but its original window has
            // closed, a different document is not a relaunch.
            if record.instance != 0
                && first.instance != 0
                && record.instance != first.instance
                && (record.instance >> 32) == (first.instance >> 32)
            {
                continue;
            }
            first
        } else {
            let mut exact = windows.iter().filter(|w| {
                record.instance != 0 && w.app == record.app && w.instance == record.instance
            });
            let Some(w) = exact.next() else { continue };
            if exact.next().is_some() {
                continue;
            }
            w
        };
        if window.frame == target || place(&window.handle, target) {
            matched += 1
        }
    }
    Outcome::Status(WindowStatus::Restored {
        matched,
        total: saved.len(),
    })
}

struct Work {
    screens: Vec<DisplayInfo>,
    saved: Option<Vec<Saved>>,
    delay: Duration,
    active: Weak<()>,
}
impl Work {
    fn cancelled(&self) -> bool {
        self.active.upgrade().is_none()
    }
    fn run(self) -> Outcome {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        if self.cancelled() {
            return Outcome::Status(WindowStatus::Cancelled);
        }
        #[cfg(any(windows, target_os = "macos"))]
        return platform::run(&self);
        #[cfg(not(any(windows, target_os = "macos")))]
        Outcome::Status(WindowStatus::Unavailable)
    }
}

pub(super) struct Completed(u64, Outcome);

#[derive(Clone, Debug, PartialEq, Eq)]
enum PendingTarget {
    Preset(String),
    KvmCapture,
    KvmRestore,
}

struct Pending {
    id: u64,
    target: PendingTarget,
    screens: Vec<DisplayInfo>,
    _active: Arc<()>,
}
struct KvmSnapshot {
    screens: Vec<DisplayInfo>,
    windows: Vec<Saved>,
}
pub(super) struct Manager {
    runner: fn(Work) -> Outcome,
    pending: Option<Pending>,
    kvm_saved: Option<KvmSnapshot>,
    kvm_restore_armed: Option<Instant>,
    pub status: WindowStatus,
}
impl Default for Manager {
    fn default() -> Self {
        Self {
            runner: Work::run,
            pending: None,
            kvm_saved: None,
            kvm_restore_armed: None,
            status: WindowStatus::Idle,
        }
    }
}
impl Manager {
    pub fn check(&mut self, screens: &[DisplayInfo], presets: &[String], busy: bool) {
        if let Some(p) = &self.pending {
            let invalid = match &p.target {
                PendingTarget::Preset(name) => {
                    busy || !presets.contains(name) || !same_screens(&p.screens, screens)
                }
                // Capture runs concurrently with an outgoing DDC switch before HPD fires.
                PendingTarget::KvmCapture => false,
                PendingTarget::KvmRestore => busy || !same_screens(&p.screens, screens),
            };
            if invalid {
                self.pending = None;
                self.status = WindowStatus::Cancelled
            }
        }
    }
}
fn same_screens(a: &[DisplayInfo], b: &[DisplayInfo]) -> bool {
    a.len() == b.len()
        && a.iter().all(|d| {
            b.iter()
                .any(|e| d.id == e.id && d.hidden == e.hidden && d.rect() == e.rect())
        })
}
impl Hub {
    pub(super) fn window_command(
        &mut self,
        local: &Local,
        name: String,
        action: WindowAction,
        tasks: &mut JoinSet<Event>,
    ) {
        self.windows.pending = None;
        self.windows.status = WindowStatus::Idle;
        let Some(p) = self.vault.presets.get(&name) else {
            return;
        };
        if action == WindowAction::Forget {
            let mut next = self.vault.clone();
            next.presets.get_mut(&name).unwrap().windows.clear();
            if self.persist(next).is_err() {
                self.windows.status = WindowStatus::Unavailable
            }
            return;
        }
        if action == WindowAction::Restore && p.windows.is_empty() {
            return;
        }
        let screens = self.snapshot(local).local_displays;
        if screens.iter().all(|s| s.hidden) || self.scene.is_some() || self.switch_job.is_some() {
            self.windows.status = WindowStatus::Unavailable;
            return;
        }
        self.seq += 1;
        let id = self.seq;
        let active = Arc::new(());
        let work = Work {
            screens: screens.clone(),
            saved: (action == WindowAction::Restore).then(|| p.windows.clone()),
            delay: if action == WindowAction::Restore {
                Duration::from_millis(450)
            } else {
                Duration::ZERO
            },
            active: Arc::downgrade(&active),
        };
        self.windows.pending = Some(Pending {
            id,
            target: PendingTarget::Preset(name),
            screens,
            _active: active,
        });
        self.windows.status = WindowStatus::Busy;
        let runner = self.windows.runner;
        tasks.spawn_blocking(move || Event::Windows(Completed(id, runner(work))));
    }

    /// Take an ephemeral window-layout snapshot right before a shared monitor
    /// switches away from this computer so HPD resets can be automatically
    /// restored when the monitor returns.
    pub(super) fn capture_kvm_windows(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        if self.windows.pending.is_some() {
            return;
        }
        let screens = self.snapshot(local).local_displays;
        if screens.iter().all(|s| s.hidden) {
            return;
        }
        self.seq += 1;
        let id = self.seq;
        let active = Arc::new(());
        let work = Work {
            screens: screens.clone(),
            saved: None,
            delay: Duration::ZERO,
            active: Arc::downgrade(&active),
        };
        self.windows.pending = Some(Pending {
            id,
            target: PendingTarget::KvmCapture,
            screens,
            _active: active,
        });
        let runner = self.windows.runner;
        tasks.spawn_blocking(move || Event::Windows(Completed(id, runner(work))));
    }

    /// Arm automatic restoration of the ephemeral KVM window snapshot once the
    /// shared monitor returns and its display geometry stabilizes after HPD.
    pub(super) fn arm_kvm_window_restore(&mut self) {
        if self.windows.kvm_saved.is_some() {
            self.windows.kvm_restore_armed = Some(Instant::now());
        }
    }

    /// Trigger the armed KVM window restore once the display has returned with
    /// non-zero visible geometry (waiting up to 6s for HPD settle if needed).
    pub(super) fn poll_kvm_window_restore(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        let Some(armed_at) = self.windows.kvm_restore_armed else {
            return;
        };
        if self.scene.is_some() || self.switch_job.is_some() || self.windows.pending.is_some() {
            return;
        }
        let Some(saved) = self.windows.kvm_saved.as_ref() else {
            self.windows.kvm_restore_armed = None;
            return;
        };
        let screens = self.snapshot(local).local_displays;
        let has_visible = screens
            .iter()
            .any(|d| !d.hidden && d.width > 0 && d.height > 0);
        if !has_visible {
            if armed_at.elapsed() >= Duration::from_secs(6) {
                self.windows.kvm_restore_armed = None;
            }
            return;
        }
        // If DisplayPort HPD temporarily reports a tiny fallback resolution,
        // wait briefly for the original resolution to come back before restoring.
        let geometry_matched = saved.screens.iter().all(|old| {
            old.hidden
                || screens.iter().any(|cur| {
                    !cur.hidden
                        && cur.id == old.id
                        && cur.width == old.width
                        && cur.height == old.height
                })
        });
        if !geometry_matched && armed_at.elapsed() < Duration::from_millis(1800) {
            return;
        }
        self.windows.kvm_restore_armed = None;
        let records = saved.windows.clone();
        self.seq += 1;
        let id = self.seq;
        let active = Arc::new(());
        let work = Work {
            screens: screens.clone(),
            saved: Some(records),
            delay: Duration::from_millis(650),
            active: Arc::downgrade(&active),
        };
        self.windows.pending = Some(Pending {
            id,
            target: PendingTarget::KvmRestore,
            screens,
            _active: active,
        });
        let runner = self.windows.runner;
        tasks.spawn_blocking(move || Event::Windows(Completed(id, runner(work))));
    }

    pub(super) fn complete_windows(&mut self, Completed(id, outcome): Completed) {
        if self.windows.pending.as_ref().is_none_or(|p| p.id != id) {
            return;
        }
        let p = self.windows.pending.take().unwrap();
        match p.target {
            PendingTarget::Preset(name) => {
                self.windows.status = match outcome {
                    Outcome::Status(s) => s,
                    Outcome::Captured(records) => {
                        let mut next = self.vault.clone();
                        let Some(preset) = next.presets.get_mut(&name) else {
                            return;
                        };
                        let count = records.len();
                        preset.windows = records;
                        if self.persist(next).is_ok() {
                            WindowStatus::Saved(count)
                        } else {
                            WindowStatus::Unavailable
                        }
                    }
                }
            }
            PendingTarget::KvmCapture => {
                if let Outcome::Captured(records) = outcome {
                    tracing::info!(
                        windows = records.len(),
                        "captured ephemeral KVM window layout before monitor switch"
                    );
                    self.windows.kvm_saved = Some(KvmSnapshot {
                        screens: p.screens,
                        windows: records,
                    });
                }
            }
            PendingTarget::KvmRestore => {
                if let Outcome::Status(status) = outcome {
                    tracing::info!(?status, "completed automatic KVM window restore");
                    self.windows.status = status;
                }
            }
        }
    }
}

#[cfg(test)]
impl Manager {
    pub(super) fn simulate(&mut self) {
        self.runner = |work| {
            let x = if work.saved.is_some() { 500 } else { 100 };
            let window = Window {
                app: app_key("sample"),
                instance: 12,
                frame: Frame {
                    x,
                    y: 50,
                    w: 500,
                    h: 400,
                },
                handle: (),
            };
            arrange(vec![window], &work, |_, target| target.x == 100)
        }
    }
}

/// Enumerate application identities only when the workspace picker opens.
pub fn running_apps() -> Vec<AppIdentity> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let mut apps = platform::applications();
        apps.sort_by_cached_key(|a| (a.label.to_lowercase(), a.key.clone()));
        apps.dedup_by(|a, b| a.key == b.key);
        apps
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    Vec::new()
}
pub(super) fn foreground() -> Option<String> {
    #[cfg(any(target_os = "macos", windows))]
    return platform::foreground();
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> DisplayInfo {
        DisplayInfo {
            id: "left".into(),
            name: "Left".into(),
            x: -1920,
            y: -200,
            width: 1920,
            height: 1080,
            scale: 1.,
            primary: true,
            hidden: false,
            probe: Default::default(),
        }
    }
    fn window(id: u64, x: i32) -> Window<u64> {
        Window {
            app: app_key("sample.app"),
            instance: id,
            frame: Frame {
                x,
                y: -100,
                w: 800,
                h: 600,
            },
            handle: id,
        }
    }

    #[test]
    fn relative_coordinates_follow_display_and_never_target_hidden_screens() {
        let mut d = screen();
        let saved = Saved::capture(&window(1, -1800), &[d.clone()]).unwrap();
        d.x = 100;
        d.y = 300;
        d.width = 960;
        d.height = 540;
        assert_eq!(
            saved.target(&[d.clone()]),
            Some(Frame {
                x: 160,
                y: 350,
                w: 400,
                h: 300
            })
        );
        assert!(saved.target(&[]).is_none());
        d.hidden = true;
        assert!(saved.target(&[d]).is_none());
        let mut left = screen();
        left.hidden = true;
        let mut right = screen();
        right.x = 0;
        right.id = "right".into();
        assert!(Saved::capture(&window(2, -700), &[left, right]).is_none());
        let oversized = Window {
            frame: Frame {
                x: -2100,
                y: -400,
                w: 2200,
                h: 1300,
            },
            ..window(1, 0)
        };
        assert_eq!(
            Saved::capture(&oversized, &[screen()])
                .unwrap()
                .target(&[screen()]),
            Some(Frame {
                x: -1920,
                y: -200,
                w: 1920,
                h: 1080
            })
        );
    }

    #[test]
    fn matches_instances_across_reordering_and_skips_ambiguous_relaunch() {
        let active = Arc::new(());
        let mut work = Work {
            active: Arc::downgrade(&active),
            screens: vec![screen()],
            saved: None,
            delay: Duration::ZERO,
        };
        let Outcome::Captured(records) = arrange(
            vec![window(1, -1900), window(2, -950)],
            &work,
            |_, _| panic!(),
        ) else {
            panic!()
        };
        work.saved = Some(records);
        let mut moved = vec![];
        arrange(vec![window(2, -1500), window(1, -1500)], &work, |id, f| {
            moved.push((*id, f.x));
            true
        });
        assert_eq!(moved, [(1, -1900), (2, -950)]);
        let other = window((5 << 32) | 9, -1000);
        assert!(matches!(
            arrange(vec![other], &work, |_, _| panic!()),
            Outcome::Status(WindowStatus::Restored {
                matched: 0,
                total: 2
            })
        ));
        work.saved.as_mut().unwrap().pop();
        arrange(vec![window(3, -1800)], &work, |_, _| panic!());
        let result = arrange(vec![window((5 << 32) | 9, -1000)], &work, |_, frame| {
            frame.x == -1900
        });
        assert!(matches!(
            result,
            Outcome::Status(WindowStatus::Restored {
                matched: 1,
                total: 1
            })
        ));
        drop(active);
        assert!(matches!(
            arrange(vec![window(1, -1500)], &work, |_, _| panic!()),
            Outcome::Status(WindowStatus::Cancelled)
        ));
    }

    #[tokio::test]
    async fn remembered_windows_persist_locally_and_restore_only_after_success() -> Result<()> {
        fn mock(work: Work) -> Outcome {
            let x = if work.saved.is_some() { -1200 } else { -1800 };
            arrange(vec![window(5, x)], &work, |_, f| f.x == -1800)
        }
        let vault = Vault::new()?;
        let local = Arc::new(Local::new("Desk".into(), vault.key()?)?);
        let mut h = Hub::new(vault, |_| Ok(()));
        h.local_displays = vec![screen()];
        h.windows.runner = mock;
        let mut tasks = JoinSet::new();
        let name = String::from("Work");
        h.command(Command::SavePreset(name.clone()), &local, &mut tasks);
        assert!(h.snapshot(&local).remembered.is_empty());
        h.command(
            Command::Windows(name.clone(), WindowAction::Remember),
            &local,
            &mut tasks,
        );
        h.handle(tasks.join_next().await.unwrap()?, &local, &mut tasks);
        assert_eq!(h.windows.status, WindowStatus::Saved(1));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("local.db");
        store::save_to_path(&path, &h.vault)?;
        h.vault = store::load_from_path(&path)?;
        assert_eq!(h.snapshot(&local).remembered[&name], 1);
        assert!(!serde_json::to_string(&h.vault.presets)?.contains("sample.app"));
        h.command(Command::ApplyPreset("missing".into()), &local, &mut tasks);
        assert!(tasks.is_empty());
        h.command(Command::ApplyPreset(name.clone()), &local, &mut tasks);
        h.handle(tasks.join_next().await.unwrap()?, &local, &mut tasks);
        assert_eq!(
            h.windows.status,
            WindowStatus::Restored {
                matched: 1,
                total: 1
            }
        );
        h.command(
            Command::Windows(name.clone(), WindowAction::Remember),
            &local,
            &mut tasks,
        );
        h.command(Command::ReportLocalDisplays(vec![]), &local, &mut tasks);
        h.handle(tasks.join_next().await.unwrap()?, &local, &mut tasks);
        assert_eq!(h.windows.status, WindowStatus::Cancelled);
        h.command(
            Command::Windows(name.clone(), WindowAction::Forget),
            &local,
            &mut tasks,
        );
        assert!(h.snapshot(&local).remembered.is_empty());
        assert!(h.vault.presets.contains_key(&name));
        Ok(())
    }
}
