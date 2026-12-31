//! Local edge-triggered workspace rules. Only an explicit hardware rule may
//! enter the existing two-party DDC transaction.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentity {
    pub label: String,
    pub(super) key: String,
}
impl AppIdentity {
    pub fn key(&self) -> &str {
        &self.key
    }
    pub(super) fn new(label: &str, key: String) -> Option<Self> {
        let label: String = label
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        (!label.is_empty()).then_some(Self { label, key })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desktop(Vec<Output>);
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Output {
    id: Id,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    primary: bool,
    scale: u32,
}
impl Desktop {
    pub fn capture(list: &[DisplayInfo]) -> Self {
        let mut outputs: Vec<_> = list
            .iter()
            .map(|d| Output {
                id: d.id.clone(),
                x: d.x,
                y: d.y,
                width: d.width,
                height: d.height,
                primary: d.primary,
                scale: (d.scale * 100.).round() as u32,
            })
            .collect();
        outputs.sort_by(|a, b| a.id.cmp(&b.id));
        Self(outputs)
    }
    pub fn description(&self) -> String {
        self.0
            .iter()
            .map(|o| {
                format!(
                    "{}{}×{} ({},{})",
                    if o.primary { "★ " } else { "" },
                    o.width,
                    o.height,
                    o.x,
                    o.y
                )
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    Foreground(AppIdentity),
    Connected(Id),
    Desktop(Desktop),
}
impl Trigger {
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Foreground(a), Self::Foreground(b)) => a.key == b.key,
            _ => self == other,
        }
    }
    fn priority(&self) -> u8 {
        match self {
            Self::Foreground(_) => 3,
            Self::Connected(_) => 2,
            Self::Desktop(_) => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleAction {
    /// Apply the named workspace preset (and optional display switching).
    #[default]
    Preset,
    /// Keep the pointer locked on this computer while the foreground app is active.
    LockCursor,
    /// Lock pointer locally and request Game Mode (relative input) while the foreground app is active.
    GameMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub preset: String,
    pub trigger: Trigger,
    pub hardware: bool,
    pub enabled: bool,
    #[serde(default)]
    pub action: RuleAction,
}

#[derive(Clone, Debug)]
pub enum AutomationEdit {
    Add(String, Trigger),
    AddAction(RuleAction, Trigger),
    Retarget(Rule, String),
    Enable(Rule, bool),
    Hardware(Rule, bool),
    Remove(Rule),
    Pause(bool),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AutomationStatus {
    #[default]
    Idle,
    Applied(String),
    Switching(String),
    Blocked(String),
    Busy(String),
    Invalid,
}
#[derive(Default)]
pub(super) struct Engine {
    // Each active condition fires once, even if its preset cannot be applied.
    active: BTreeMap<usize, (u64, Instant, bool)>,
    baseline: bool,
    cooldown: Option<Instant>,
    revision: u64,
    sampling: bool,
    pub auto_cursor_lock: bool,
    pub auto_game_mode: bool,
    pub fullscreen_bypass: bool,
    pub status: AutomationStatus,
}
impl Engine {
    pub fn reset(&mut self) {
        self.active.clear();
        self.revision += 1;
        self.baseline = true;
        self.auto_cursor_lock = false;
        self.auto_game_mode = false;
        self.fullscreen_bypass = false;
        self.status = AutomationStatus::Idle;
    }
    pub fn manual(&mut self) {
        self.cooldown = Some(Instant::now() + Duration::from_secs(10));
        for (_, _, used) in self.active.values_mut() {
            *used = true
        }
        self.status = AutomationStatus::Idle;
    }
    pub fn scene_finished(&mut self, status: SwitchStatus) {
        if let AutomationStatus::Switching(name) = &self.status {
            self.status = if status == SwitchStatus::Verified {
                AutomationStatus::Applied(name.clone())
            } else {
                AutomationStatus::Blocked(name.clone())
            };
            self.cooldown = Some(Instant::now() + Duration::from_secs(8));
        }
    }
    // Resolve simultaneous activations deterministically. Never enqueue
    // lower-priority actions for later execution behind the user's back.
    fn sample(
        &mut self,
        now: Instant,
        rules: &[Rule],
        app: Option<&str>,
        peers: &BTreeMap<Id, u64>,
        desktop: &Desktop,
    ) -> Option<Rule> {
        let mut winner = None;
        for (i, rule) in rules.iter().enumerate() {
            if rule.action != RuleAction::Preset {
                self.active.remove(&i);
                continue;
            }
            let token = match &rule.trigger {
                Trigger::Foreground(a) => (Some(a.key.as_str()) == app).then_some(0),
                Trigger::Connected(id) => peers.get(id).copied(),
                Trigger::Desktop(layout) => (layout == desktop).then_some(0),
            };
            let Some(token) = token.filter(|_| rule.enabled) else {
                self.active.remove(&i);
                continue;
            };
            let entry = self.active.entry(i).or_insert((token, now, self.baseline));
            if entry.0 != token {
                *entry = (token, now, false)
            }
            if entry.2 || now.duration_since(entry.1) < Duration::from_millis(1500) {
                continue;
            }
            entry.2 = true;
            if winner
                .as_ref()
                .is_none_or(|other: &Rule| other.trigger.priority() < rule.trigger.priority())
            {
                winner = Some(rule.clone());
            }
        }
        self.baseline = false;
        winner
    }

    /// Reconciles live foreground-scoped input modes (`LockCursor` and `GameMode`).
    /// Returns `true` when either effective flag changed.
    fn sync_foreground_modes(&mut self, rules: &[Rule], app: Option<&str>) -> bool {
        let mut want_lock = false;
        let mut want_game = false;
        if let Some(front) = app {
            for rule in rules {
                if !rule.enabled {
                    continue;
                }
                if let Trigger::Foreground(identity) = &rule.trigger
                    && identity.key == front
                {
                    match rule.action {
                        RuleAction::Preset => {}
                        RuleAction::LockCursor => want_lock = true,
                        RuleAction::GameMode => {
                            want_lock = true;
                            want_game = true;
                        }
                    }
                }
            }
        }
        let changed = self.auto_cursor_lock != want_lock || self.auto_game_mode != want_game;
        self.auto_cursor_lock = want_lock;
        self.auto_game_mode = want_game;
        changed
    }
}
impl Hub {
    pub(super) fn edit_automation(&mut self, edit: AutomationEdit) {
        let revoke = edit.restricts();
        let mut v = self.vault.clone();
        let rules = &mut v.options.rules;
        let valid = match edit {
            AutomationEdit::Pause(value) => {
                v.options.automation_paused = value;
                true
            }
            AutomationEdit::Add(preset, trigger) => {
                let valid = rules.len() < 64
                    && v.presets.contains_key(&preset)
                    && !rules.iter().any(|r| r.trigger.same(&trigger))
                    && match &trigger {
                        Trigger::Connected(id) => v.trusted.contains_key(id),
                        Trigger::Desktop(d) => {
                            !self.local_displays.is_empty()
                                && *d == Desktop::capture(&self.local_displays)
                        }
                        Trigger::Foreground(app) => !app.label.is_empty() && app.key.len() == 64,
                    };
                if valid {
                    rules.push(Rule {
                        preset,
                        trigger,
                        hardware: false,
                        enabled: true,
                        action: RuleAction::Preset,
                    })
                }
                valid
            }
            AutomationEdit::AddAction(action, trigger) => {
                let valid = rules.len() < 64
                    && matches!(action, RuleAction::LockCursor | RuleAction::GameMode)
                    && !rules.iter().any(|r| r.trigger.same(&trigger))
                    && matches!(&trigger, Trigger::Foreground(app) if !app.label.is_empty() && app.key.len() == 64);
                if valid {
                    rules.push(Rule {
                        preset: String::new(),
                        trigger,
                        hardware: false,
                        enabled: true,
                        action,
                    })
                }
                valid
            }
            AutomationEdit::Retarget(old, target) => {
                if v.presets.contains_key(&target)
                    && let Some(rule) = rules.iter_mut().find(|r| **r == old)
                {
                    rule.preset = target;
                    rule.hardware = false;
                    true
                } else {
                    false
                }
            }
            AutomationEdit::Enable(old, on) => rules
                .iter_mut()
                .find(|r| **r == old)
                .map(|r| r.enabled = on)
                .is_some(),
            AutomationEdit::Hardware(old, on) => rules
                .iter_mut()
                .find(|r| **r == old)
                .map(|r| r.hardware = on)
                .is_some(),
            AutomationEdit::Remove(old) => {
                let len = rules.len();
                rules.retain(|r| *r != old);
                rules.len() != len
            }
        };
        if !valid || self.commit(v, revoke).is_err() {
            self.automation.status = AutomationStatus::Invalid
        }
    }
    fn rules_watching(&self) -> bool {
        !self.vault.options.all_paused
            && !self.vault.options.automation_paused
            && self.vault.options.rules.iter().any(|r| r.enabled)
    }
    fn fullscreen_whitelist_watching(&self) -> bool {
        !self.vault.options.all_paused
            && self.vault.options.fullscreen
            && !self.vault.options.fullscreen_ignored_apps.is_empty()
    }
    pub(super) fn watching(&self) -> bool {
        self.rules_watching() || self.fullscreen_whitelist_watching()
    }
    pub(super) fn poll_rules(&mut self, tasks: &mut JoinSet<Event>) {
        if self.automation.sampling || !self.watching() {
            if !self.fullscreen_whitelist_watching() {
                self.automation.fullscreen_bypass = false;
            }
            return;
        }
        self.automation.sampling = true;
        let revision = self.automation.revision;
        let started = Instant::now();
        let needs_app = self.fullscreen_whitelist_watching()
            || (self.rules_watching()
                && self
                    .vault
                    .options
                    .rules
                    .iter()
                    .any(|r| r.enabled && matches!(r.trigger, Trigger::Foreground(_))));
        tasks.spawn(async move {
            let app = if needs_app {
                tokio::task::spawn_blocking(windows::foreground)
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            Event::Automation(revision, started, app)
        });
    }
    pub(super) fn evaluate(
        &mut self,
        revision: u64,
        started: Instant,
        app: Option<String>,
        local: &Local,
        tasks: &mut JoinSet<Event>,
    ) -> bool {
        self.automation.sampling = false;
        if revision != self.automation.revision
            || !self.watching()
            || started.elapsed() > Duration::from_secs(2)
        {
            return false;
        }
        let next_bypass = self.fullscreen_whitelist_watching()
            && app.as_deref().is_some_and(|key| {
                self.vault
                    .options
                    .fullscreen_ignored_apps
                    .iter()
                    .any(|a| a.key() == key)
            });
        let bypass_changed = self.automation.fullscreen_bypass != next_bypass;
        self.automation.fullscreen_bypass = next_bypass;
        if !self.rules_watching() {
            return bypass_changed;
        }
        let now = Instant::now();
        let peers = self
            .live
            .iter()
            .filter(|(_, a)| a.state == State::Connected)
            .map(|(id, a)| (id.clone(), a.generation))
            .collect();
        let mode_changed = self
            .automation
            .sync_foreground_modes(&self.vault.options.rules, app.as_deref());
        if let Some(rule) = self.automation.sample(
            now,
            &self.vault.options.rules,
            app.as_deref(),
            &peers,
            &Desktop::capture(&self.local_displays),
        ) {
            self.apply_rule(rule, now, local, tasks);
            true
        } else {
            mode_changed || bypass_changed
        }
    }
    pub(super) fn apply_rule(
        &mut self,
        rule: Rule,
        now: Instant,
        local: &Local,
        tasks: &mut JoinSet<Event>,
    ) {
        let name = rule.preset;
        let busy = self.scene.is_some()
            || self.switch_job.is_some()
            || self.windows.status == WindowStatus::Busy
            || self.automation.cooldown.is_some_and(|until| now < until)
            || self.shares.values().any(|s| {
                s.stop.remote_focus() || s.stop.in_game.load(std::sync::atomic::Ordering::Acquire)
            });
        if busy {
            if !matches!(self.automation.status, AutomationStatus::Switching(_)) {
                self.automation.status = AutomationStatus::Busy(name);
            }
            return;
        }
        let Ok(next) = self.prepare_workspace(&local.id, Command::ApplyPreset(name.clone())) else {
            self.automation.status = AutomationStatus::Blocked(name);
            return;
        };
        if next.panels.iter().any(|(id, p)| {
            self.vault
                .panels
                .get(id)
                .is_none_or(|old| old.links != p.links)
        }) {
            let Some(scene) = rule.hardware.then(|| self.scenes().remove(&name)).flatten() else {
                self.automation.status = AutomationStatus::Blocked(name);
                return;
            };
            self.start_scene(&local.id, scene);
            self.automation.status = if self.scene.is_some() {
                AutomationStatus::Switching(name)
            } else {
                AutomationStatus::Blocked(name)
            };
        } else if self.persist(next).is_ok() {
            self.window_command(local, name.clone(), WindowAction::Restore, tasks);
            self.automation.status = AutomationStatus::Applied(name)
        } else {
            self.automation.status = AutomationStatus::Blocked(name);
            return;
        }
        self.automation.cooldown = Some(now + Duration::from_secs(8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(name: &str, trigger: Trigger) -> Rule {
        Rule {
            preset: name.into(),
            trigger,
            enabled: true,
            hardware: false,
            action: RuleAction::Preset,
        }
    }

    #[test]
    fn foreground_game_and_lock_rules_toggle_live_and_release_on_blur() {
        let mut e = Engine::default();
        let game_key = "b".repeat(64);
        let lock_key = "c".repeat(64);
        let rules = [
            Rule {
                preset: String::new(),
                trigger: Trigger::Foreground(
                    AppIdentity::new("Shooter", game_key.clone()).unwrap(),
                ),
                hardware: false,
                enabled: true,
                action: RuleAction::GameMode,
            },
            Rule {
                preset: String::new(),
                trigger: Trigger::Foreground(AppIdentity::new("CAD", lock_key.clone()).unwrap()),
                hardware: false,
                enabled: true,
                action: RuleAction::LockCursor,
            },
        ];
        assert!(e.sync_foreground_modes(&rules, Some(&game_key)));
        assert!(e.auto_cursor_lock && e.auto_game_mode);
        assert!(!e.sync_foreground_modes(&rules, Some(&game_key)));

        assert!(e.sync_foreground_modes(&rules, Some(&lock_key)));
        assert!(e.auto_cursor_lock && !e.auto_game_mode);

        assert!(e.sync_foreground_modes(&rules, None));
        assert!(!e.auto_cursor_lock && !e.auto_game_mode);
    }
    fn foreground() -> Trigger {
        Trigger::Foreground(AppIdentity::new("Editor", "a".repeat(64)).unwrap())
    }
    #[test]
    fn focus_requires_stability_and_fires_once_until_the_user_returns() {
        let mut e = Engine::default();
        let start = Instant::now();
        let rules = [rule("Code", foreground())];
        let key = "a".repeat(64);
        let mut sample = |ms, active: bool| {
            e.sample(
                start + Duration::from_millis(ms),
                &rules,
                active.then_some(key.as_str()),
                &BTreeMap::new(),
                &Desktop(vec![]),
            )
        };
        assert!(sample(0, true).is_none());
        assert!(sample(900, false).is_none());
        assert!(sample(1000, true).is_none());
        assert!(sample(2499, true).is_none());
        assert_eq!(sample(2500, true).unwrap().preset, "Code");
        assert!(sample(30000, true).is_none());
        assert!(sample(31000, false).is_none());
        assert!(sample(32000, true).is_none());
        assert!(sample(33500, true).is_some());
    }
    #[test]
    fn priority_reconnection_and_resume_do_not_replay_old_edges() {
        let mut e = Engine::default();
        let start = Instant::now();
        let desktop = Desktop(vec![]);
        let rules = [
            rule("Desk", Trigger::Desktop(desktop.clone())),
            rule("Peer", Trigger::Connected("B".into())),
            rule("App", foreground()),
        ];
        let key = "a".repeat(64);
        let sample = |e: &mut Engine, sec, generation| {
            e.sample(
                start + Duration::from_secs(sec),
                &rules,
                Some(&key),
                &BTreeMap::from([("B".into(), generation)]),
                &desktop,
            )
        };
        assert!(sample(&mut e, 0, 1).is_none());
        assert_eq!(sample(&mut e, 2, 1).unwrap().preset, "App");
        assert!(sample(&mut e, 10, 1).is_none());
        assert!(sample(&mut e, 11, 2).is_none());
        assert_eq!(sample(&mut e, 13, 2).unwrap().preset, "Peer");
        e.reset();
        assert!(sample(&mut e, 14, 2).is_none());
        assert!(sample(&mut e, 18, 2).is_none());
    }

    #[test]
    fn desktop_matches_real_geometry_but_ignores_visibility_and_order() {
        let a = DisplayInfo {
            id: "a".into(),
            name: "A".into(),
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.,
            primary: false,
            hidden: true,
            probe: Default::default(),
        };
        let b = DisplayInfo {
            id: "b".into(),
            x: 0,
            primary: true,
            ..a.clone()
        };
        let original = Desktop::capture(&[a.clone(), b.clone()]);
        let mut displays = [b, a];
        displays[1].hidden = false;
        assert_eq!(Desktop::capture(&displays), original);
        displays[1].scale = 2.;
        assert_ne!(Desktop::capture(&displays), original);
        displays[1].scale = 1.;
        displays[1].x = 1920;
        assert_ne!(Desktop::capture(&displays), original);
        let mut e = Engine::default();
        let now = Instant::now();
        let rules = [rule("Layout", Trigger::Desktop(original.clone()))];
        let peers = BTreeMap::new();
        assert!(e.sample(now, &rules, None, &peers, &original).is_none());
        assert_eq!(
            e.sample(
                now + Duration::from_secs(2),
                &rules,
                None,
                &peers,
                &original
            )
            .unwrap()
            .preset,
            "Layout"
        );
    }
}
