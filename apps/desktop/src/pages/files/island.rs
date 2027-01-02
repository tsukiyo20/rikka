//! On-demand native floating Rikka Island supporting 1 to N connected peers,
//! Apple-style obsidian capsule aesthetics, spring morphing between Compact
//! Live Activity and Expanded Interactive modes, and quick desk controls.
use super::*;
use nsh_core::{
    desktop::{
        WindowFrame,
        window::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    },
    element::desktop,
    keyboard::{KeyCapture, KeyEvent},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IslandMode {
    Closed,
    Compact,
    Expanded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfItem {
    pub id: u64,
    pub paths: Vec<std::path::PathBuf>,
}

fn uri_to_path(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(p) = nsh_core::access::file_url_path(trimmed) {
        return Some(p);
    }
    Some(std::path::PathBuf::from(trimmed))
}

#[derive(Clone, Copy)]
pub struct IslandController {
    state: Signal<Snapshot>,
    mode: Signal<IslandMode>,
    conflict: Signal<bool>,
    auto_token: Signal<u64>,
    progress_only: Signal<bool>,
    audio_live_only: Signal<bool>,
    muted_live: Signal<bool>,
    feedback: Signal<Option<String>>,
    shelf: Signal<Vec<ShelfItem>>,
    next_shelf_id: Signal<u64>,
    hovered_island: Signal<bool>,
    hovered_peer: Signal<Option<String>>,
}

impl IslandController {
    pub fn is_enabled(&self) -> bool {
        self.state.with_untracked(|s| s.options.island_enabled)
    }

    pub fn is_open(&self) -> bool {
        self.mode.get() != IslandMode::Closed
    }

    pub fn has_conflict(&self) -> bool {
        self.conflict.get()
    }

    pub fn shelf_items(&self) -> Vec<ShelfItem> {
        self.shelf.get()
    }

    /// Parks one or more local file URIs/paths onto the zero-copy Island Shelf.
    pub fn stash_uris(&self, uris: &[String]) {
        let paths: Vec<std::path::PathBuf> = uris.iter().filter_map(|u| uri_to_path(u)).collect();
        if paths.is_empty() {
            return;
        }
        let id = self.next_shelf_id.get_untracked().wrapping_add(1).max(1);
        self.next_shelf_id.set(id);
        self.shelf.update(|items| {
            items.push(ShelfItem { id, paths });
        });
        self.keep_open();
    }

    pub fn remove_shelf_item(&self, id: u64) {
        self.shelf
            .update(|items| items.retain(|item| item.id != id));
        self.keep_open();
    }

    pub fn clear_shelf(&self) {
        self.shelf.set(Vec::new());
    }

    pub fn toggle(&self) {
        if !self.is_enabled() {
            return;
        }
        self.keep_open();
        self.feedback.set(None);
        self.muted_live.set(false);
        let next = match self.mode.get_untracked() {
            IslandMode::Expanded => IslandMode::Closed,
            IslandMode::Closed | IslandMode::Compact => IslandMode::Expanded,
        };
        self.mode.set(next);
        if next == IslandMode::Expanded {
            self.arm_idle_auto_hide();
        }
    }

    pub fn open(&self) {
        if !self.is_enabled() {
            return;
        }
        self.keep_open();
        self.feedback.set(None);
        self.muted_live.set(false);
        self.mode.set(IslandMode::Expanded);
        self.arm_idle_auto_hide();
    }

    pub fn expand(&self) {
        if !self.is_enabled() {
            return;
        }
        self.keep_open();
        self.feedback.set(None);
        if self.mode.get_untracked() == IslandMode::Compact {
            self.mode.set(IslandMode::Expanded);
            // Restrained passive fallback: if the pointer is not hovering
            // after 5s, collapse back to Compact (or close if idle).
            self.arm_passive_collapse(std::time::Duration::from_secs(5), true);
        }
    }

    pub fn close(&self) {
        self.keep_open();
        self.feedback.set(None);
        self.hovered_island.set(false);
        self.hovered_peer.set(None);
        self.mode.set(IslandMode::Closed);
    }

    /// Forcefully hides the island even when live audio or file transfers are
    /// ongoing, without interrupting those background activities. Suppresses
    /// auto-reopen for the currently active live event until a new event begins
    /// or the user manually reopens the island.
    pub fn force_dismiss(&self) {
        self.keep_open();
        self.feedback.set(None);
        self.hovered_island.set(false);
        self.hovered_peer.set(None);
        let has_live = self.state.with_untracked(|s| {
            (s.options.island_audio_live && s.audio_sound_active)
                || s.transfers
                    .values()
                    .any(|f| matches!(f.phase, Phase::Sending | Phase::Receiving))
        });
        if has_live {
            self.muted_live.set(true);
        }
        self.mode.set(IslandMode::Closed);
    }

    /// Cancels any pending auto-dismiss / progress-only close because the user
    /// interacted with or manually opened the island.
    pub fn keep_open(&self) {
        self.auto_token.update(|n| *n = n.wrapping_add(1));
        self.progress_only.set(false);
        self.audio_live_only.set(false);
    }

    /// Collapses a non-manually-opened Expanded Island back to Compact (when
    /// live audio or transfers are active) or Closed (when idle) after `delay`.
    fn arm_passive_collapse(&self, delay: std::time::Duration, skip_if_hovered: bool) {
        let token = self.auto_token.get_untracked().wrapping_add(1);
        self.auto_token.set(token);
        let mode = self.mode;
        let auto_token = self.auto_token;
        let progress_only = self.progress_only;
        let audio_live_only = self.audio_live_only;
        let hovered_island = self.hovered_island;
        let hovered_peer = self.hovered_peer;
        let state = self.state;
        set_timeout(delay, move || {
            if auto_token.get_untracked() != token || mode.get_untracked() != IslandMode::Expanded {
                return;
            }
            if skip_if_hovered
                && (hovered_island.get_untracked() || hovered_peer.get_untracked().is_some())
            {
                return;
            }
            let (awaiting_confirm, active_transfer, audio_live) = state.with_untracked(|s| {
                let incoming = s.transfers.values().any(|f| f.phase == Phase::Incoming);
                let moving = s
                    .transfers
                    .values()
                    .any(|f| matches!(f.phase, Phase::Sending | Phase::Receiving));
                let audio = s.options.island_audio_live && s.audio_sound_active;
                (incoming, moving, audio)
            });
            if awaiting_confirm {
                return;
            }
            if active_transfer {
                progress_only.set(true);
                mode.set(IslandMode::Compact);
            } else if audio_live {
                audio_live_only.set(true);
                mode.set(IslandMode::Compact);
            } else {
                mode.set(IslandMode::Closed);
            }
        });
    }

    /// Arms the user-configured idle auto-hide timer (default 30s; 0 = never).
    /// Collapses back to Compact if live audio/transfers are active, or closes.
    fn arm_idle_auto_hide(&self) {
        let secs = self
            .state
            .with_untracked(|s| s.options.island_auto_hide_secs);
        if secs == 0 {
            return;
        }
        self.arm_passive_collapse(std::time::Duration::from_secs(u64::from(secs)), true);
    }

    /// Opens the island briefly (4s) for a newly received file, then collapses
    /// back to Compact (if live activity continues) or closes automatically.
    pub fn open_auto_dismiss(&self, _state: Signal<Snapshot>) {
        if !self.is_enabled() {
            return;
        }
        if self.mode.get_untracked() == IslandMode::Expanded
            && !self.progress_only.get_untracked()
            && !self.audio_live_only.get_untracked()
        {
            return;
        }
        self.progress_only.set(false);
        self.audio_live_only.set(false);
        self.muted_live.set(false);
        self.feedback.set(None);
        self.mode.set(IslandMode::Expanded);
        self.arm_passive_collapse(std::time::Duration::from_secs(4), true);
    }

    /// Opens the island as a sleek Compact Live Activity pill for >2s transfers;
    /// closes automatically when the transfer finishes unless the user interacts.
    pub fn open_progress(&self) {
        if !self.is_enabled() || self.muted_live.get_untracked() {
            return;
        }
        if self.mode.get_untracked() == IslandMode::Closed {
            self.progress_only.set(true);
            self.audio_live_only.set(false);
            self.feedback.set(None);
            self.mode.set(IslandMode::Compact);
        }
    }

    pub fn close_if_progress(&self) {
        let audio_active = self
            .state
            .with_untracked(|s| s.options.island_audio_live && s.audio_sound_active);
        if !audio_active {
            self.muted_live.set(false);
        }
        if self.progress_only.get_untracked() {
            self.progress_only.set(false);
            if audio_active {
                self.audio_live_only.set(true);
            } else {
                self.mode.set(IslandMode::Closed);
            }
        }
    }

    /// Surfaces a sleek Compact Live Activity pill while real non-silent audio
    /// is actively being sent or received.
    pub fn open_audio_live(&self) {
        if !self.is_enabled() || self.muted_live.get_untracked() {
            return;
        }
        if self.mode.get_untracked() == IslandMode::Closed {
            self.audio_live_only.set(true);
            self.progress_only.set(false);
            self.feedback.set(None);
            self.mode.set(IslandMode::Compact);
        }
    }

    /// Automatically hides the audio Live Activity pill after 10s of silence
    /// (and resets manual-dismiss mute so the next audio session surfaces again).
    pub fn close_if_audio_live(&self) {
        let transfer_active = self.state.with_untracked(|s| {
            s.transfers
                .values()
                .any(|f| matches!(f.phase, Phase::Sending | Phase::Receiving))
        });
        if !transfer_active {
            self.muted_live.set(false);
        }
        if self.audio_live_only.get_untracked() {
            self.audio_live_only.set(false);
            if transfer_active {
                self.progress_only.set(true);
            } else {
                self.mode.set(IslandMode::Closed);
            }
        }
    }

    /// Shows a brief obsidian confirmation pill (1.6s) after a quick control action.
    pub fn flash_feedback(&self, label: String) {
        if !self.is_enabled() {
            return;
        }
        self.progress_only.set(false);
        self.audio_live_only.set(false);
        self.feedback.set(Some(label));
        self.mode.set(IslandMode::Compact);
        let token = self.auto_token.get_untracked().wrapping_add(1);
        self.auto_token.set(token);
        let mode = self.mode;
        let auto_token = self.auto_token;
        let feedback = self.feedback;
        set_timeout(std::time::Duration::from_millis(1600), move || {
            if auto_token.get_untracked() != token {
                return;
            }
            feedback.set(None);
            mode.set(IslandMode::Closed);
        });
    }

    /// Gracefully collapses or dismisses the island shortly after the pointer leaves.
    pub fn schedule_leave_dismiss(&self, _state: Signal<Snapshot>) {
        if self.mode.get_untracked() != IslandMode::Expanded {
            return;
        }
        self.arm_passive_collapse(std::time::Duration::from_millis(450), false);
    }
}

/// Formats a canonical NSH shortcut (e.g. `"ctrl+alt+shift+f"`) for display.
pub fn format_shortcut(raw: &str, mac: bool) -> String {
    let parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return String::new();
    }
    if mac {
        let mut out = String::new();
        for part in parts {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => out.push('⌃'),
                "alt" | "option" => out.push('⌥'),
                "shift" => out.push('⇧'),
                "cmd" | "command" | "meta" | "super" | "mod" => out.push('⌘'),
                "space" => out.push_str("Space"),
                other => out.push_str(&other.to_ascii_uppercase()),
            }
        }
        out
    } else {
        parts
            .into_iter()
            .map(|part| match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "Ctrl".to_owned(),
                "alt" | "option" => "Alt".to_owned(),
                "shift" => "Shift".to_owned(),
                "cmd" | "command" | "meta" | "super" => "Win".to_owned(),
                "mod" => "Ctrl".to_owned(),
                "space" => "Space".to_owned(),
                other => other.to_ascii_uppercase(),
            })
            .collect::<Vec<_>>()
            .join("+")
    }
}

fn canonical_key(ev: &KeyEvent) -> Option<String> {
    let code = ev.code.as_str();
    if let Some(letter) = code.strip_prefix("Key")
        && letter.len() == 1
        && letter.as_bytes()[0].is_ascii_alphabetic()
    {
        return Some(letter.to_ascii_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        return Some(digit.to_owned());
    }
    let mapped = match code {
        "Space" => Some("space"),
        "Minus" => Some("-"),
        "Equal" => Some("="),
        "BracketLeft" => Some("["),
        "BracketRight" => Some("]"),
        "Backslash" => Some("\\"),
        "Semicolon" => Some(";"),
        "Quote" => Some("'"),
        "Comma" => Some(","),
        "Period" => Some("."),
        "Slash" => Some("/"),
        "Backquote" => Some("`"),
        "ArrowUp" => Some("up"),
        "ArrowDown" => Some("down"),
        "ArrowLeft" => Some("left"),
        "ArrowRight" => Some("right"),
        "Home" => Some("home"),
        "End" => Some("end"),
        "PageUp" => Some("pageup"),
        "PageDown" => Some("pagedown"),
        c if c.starts_with('F') && c[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            return Some(c.to_ascii_lowercase());
        }
        _ => None,
    };
    if let Some(m) = mapped {
        return Some(m.to_owned());
    }
    let key = ev.key.as_str();
    if matches!(
        key,
        "Control"
            | "Shift"
            | "Alt"
            | "Meta"
            | "OS"
            | "Super"
            | "CapsLock"
            | "Unidentified"
            | "Escape"
            | "Backspace"
            | "Delete"
            | "Enter"
            | "Tab"
    ) {
        return None;
    }
    if key == " " {
        return Some("space".to_owned());
    }
    if key.len() == 1 && key.as_bytes()[0].is_ascii_graphic() {
        return Some(key.to_ascii_lowercase());
    }
    if key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) {
        return Some(key.to_ascii_lowercase());
    }
    None
}

/// Converts a key-down event into a canonical NSH global shortcut string.
/// Requires at least one modifier so bare typing keys cannot be bound.
pub fn capture_key_event(ev: &KeyEvent) -> Option<String> {
    let m = ev.modifiers;
    if !(m.ctrl || m.alt || m.shift || m.cmd) {
        return None;
    }
    let key = canonical_key(ev)?;
    let mut parts = Vec::with_capacity(5);
    if m.ctrl {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if m.cmd {
        parts.push("cmd");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

pub fn install_island(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
) -> IslandController {
    let mode = signal(IslandMode::Closed);
    let conflict = signal(false);
    let auto_token = signal(0_u64);
    let progress_only = signal(false);
    let audio_live_only = signal(false);
    let muted_live = signal(false);
    let feedback = signal(None::<String>);
    let shelf = signal(Vec::<ShelfItem>::new());
    let next_shelf_id = signal(0_u64);
    let hovered_island = signal(false);
    let hovered_peer = signal(None::<String>);
    let controller = IslandController {
        state,
        mode,
        conflict,
        auto_token,
        progress_only,
        audio_live_only,
        muted_live,
        feedback,
        shelf,
        next_shelf_id,
        hovered_island,
        hovered_peer,
    };

    // Close the Island immediately whenever the user turns off the master switch.
    let island_enabled = computed(move || state.with(|s| s.options.island_enabled));
    effect(move || {
        if !island_enabled.get() {
            controller.close();
        }
    });

    // Re-register the global shortcut only when the configured binding changes.
    let shortcut = computed(move || {
        state.with(|s| {
            if s.options.island_enabled {
                s.options.island_shortcut.clone()
            } else {
                String::new()
            }
        })
    });
    let shortcut_gen = Rc::new(std::cell::Cell::new(0_u64));
    effect(move || {
        let binding = shortcut.get();
        let my_gen = shortcut_gen.get().wrapping_add(1);
        shortcut_gen.set(my_gen);
        conflict.set(false);
        if binding.is_empty() {
            return;
        }
        let gen_ref = shortcut_gen.clone();
        let answer = desktop::register_global_shortcut(&binding, move || controller.toggle());
        spawn(async move {
            if !answer.await && gen_ref.get() == my_gen {
                conflict.set(true);
            }
        });
    });

    // Manage the overlay window lifecycle without idle cost when closed.
    let peer_bucket = computed(move || {
        state.with(|s| {
            s.devices
                .iter()
                .filter(|d| {
                    d.trusted
                        && matches!(d.state, rikka_session::State::Connected)
                        && (s.diagnostics.get(&d.id).is_some_and(|diag| diag.files)
                            || s.transfers.contains_key(&d.id))
                })
                .count()
                .min(3)
        })
    });
    let current = Rc::new(RefCell::new(None::<desktop::WindowRef>));
    let current_eff = current.clone();
    let window_gen = Rc::new(std::cell::Cell::new(0_u64));
    let has_shelf = computed(move || !shelf.with(Vec::is_empty));
    let has_media = computed(move || state.with(|s| s.now_playing.is_some()));
    let remote_clip_rows = computed(move || state.with(|s| s.remote_clips.len().min(2)));
    effect(move || {
        let cur_mode = mode.get();
        if cur_mode == IslandMode::Closed {
            // Bump generation BEFORE closing so its async `on_open_change(false)`
            // callback is ignored and never interferes with a subsequent open.
            let my_gen = window_gen.get().wrapping_add(1);
            window_gen.set(my_gen);
            if let Some(old) = current_eff.borrow_mut().take() {
                old.close();
            }
            return;
        }
        // Only subscribe to expanded-layout signals while in Expanded mode:
        // Compact pill has fixed dimensions and updates in-place via `dynamic`.
        let (width, height) = match cur_mode {
            IslandMode::Closed => return,
            IslandMode::Compact => (310.0_f32, 62.0_f32),
            IslandMode::Expanded => {
                let bucket = peer_bucket.get();
                let shelf_open = has_shelf.get();
                let media_open = has_media.get();
                let clip_rows = remote_clip_rows.get();
                let extra_h = if shelf_open { 54.0_f32 } else { 0.0_f32 }
                    + if media_open { 48.0_f32 } else { 0.0_f32 }
                    + (clip_rows as f32) * 44.0_f32;
                match bucket {
                    0 => (426.0_f32, 152.0_f32 + extra_h),
                    1 => (502.0_f32, 166.0_f32 + extra_h),
                    2 => (582.0_f32, 168.0_f32 + extra_h),
                    _ => (662.0_f32, 168.0_f32 + extra_h),
                }
            }
        };
        let rect_origin = desktop::displays()
            .into_iter()
            .find(|d| d.primary)
            .or_else(|| desktop::displays().into_iter().next())
            .map(|d| {
                let x = d.bounds.origin.x.0 + ((d.bounds.size.width.0 - width) * 0.5).max(8.0);
                let top_inset = if cfg!(target_os = "macos") { 31.0 } else { 4.0 };
                let y = d.bounds.origin.y.0 + top_inset;
                (x, y)
            });

        // Morph the existing popup window in-place whenever transitioning
        // between Compact and Expanded or when Expanded content height changes.
        // Only open a new OS window on Closed -> Open, and only close on Open -> Closed.
        if let Some(existing) = current_eff.borrow().as_ref() {
            existing.set_bounds(WindowFrame {
                x: rect_origin.map(|(x, _)| px(x)),
                y: rect_origin.map(|(_, y)| px(y)),
                width: Some(px(width)),
                height: Some(px(height)),
                animated: Some(true),
            });
            return;
        }

        let my_gen = window_gen.get().wrapping_add(1);
        window_gen.set(my_gen);
        let position = rect_origin
            .map(|(x, y)| WindowPosition::At(point(px(x), px(y))))
            .unwrap_or(WindowPosition::Center);

        let mut attrs = WindowAttributes::default();
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_escape = Some(true);
        attrs.close_on_blur = Some(false);
        attrs.transparent = Some(true);
        attrs.shadow = Some(false);
        attrs.activate = Some(false);
        let send = dispatch.clone();
        let open_devs = open_devices.clone();
        let gen_ref = window_gen.clone();
        let current_close = current_eff.clone();
        let window = desktop::window()
            .id(format!("rikka-island-{my_gen}"))
            .kind(WindowKind::Popup)
            .default_size(nsh_core::prelude::size(px(width), px(height)))
            .default_position(position)
            .attributes(attrs)
            .on_open_change(move |ev| {
                if !ev.open && gen_ref.get() == my_gen {
                    current_close.borrow_mut().take();
                    controller.close();
                }
            })
            .content(move || {
                island_surface(
                    state,
                    send.clone(),
                    cur_mode,
                    feedback,
                    open_devs.clone(),
                    controller,
                )
            });
        if let Some(w) = desktop::open_window(window) {
            current_eff.replace(Some(w));
        }
    });

    controller
}

/// Interactive Rikka Island root view with Apple-style obsidian capsule,
/// organic spring morphing, zero permanent `×` chrome, and quick controls.
pub(super) fn island_surface(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    render_mode: IslandMode,
    feedback: Signal<Option<String>>,
    open_devices: impl Fn() + Clone + 'static,
    controller: IslandController,
) -> impl IntoElement {
    let slide_y = animated_value(-10.0_f32);
    let swipe_x = animated_value(0.0_f32);
    let scale = animated_value(0.92_f32);
    let opacity = animated_value(0.85_f32);
    let hovered_peer = controller.hovered_peer;
    let hovered_island = controller.hovered_island;

    // Ignore 2-second RTT/jitter/loss telemetry ticks so hovering or clicking
    // inside the Island is never interrupted by background link metrics.
    let island_state = computed(move || {
        state.with(|orig| {
            let mut s = orig.clone();
            for d in &mut s.devices {
                d.rtt_ms = None;
                d.jitter_ms = 0;
                d.effective_hz = 0;
            }
            for diag in s.diagnostics.values_mut() {
                diag.loss_permille = 0;
                diag.peak_inject_us = 0;
            }
            s
        })
    });

    crate::ui::spring_bounce(slide_y, -10.0, 0.0, 0.15);
    crate::ui::spring_bounce(scale, 0.92, 1.0, 0.004);
    crate::ui::spring_bounce(opacity, 0.85, 1.0, 0.01);

    let swipe_start_x = Rc::new(std::cell::Cell::new(None::<f32>));
    let swipe_last_dx = Rc::new(std::cell::Cell::new(0.0_f32));
    let sw_move_x = swipe_start_x.clone();
    let sw_move_dx = swipe_last_dx.clone();
    let sw_up_x = swipe_start_x.clone();
    let sw_up_dx = swipe_last_dx.clone();
    let sw_leave_x = swipe_start_x.clone();
    let sw_leave_dx = swipe_last_dx.clone();

    let swipe_alpha = |dx: f32| (1.0 - (dx.abs() / 130.0).min(0.85)).clamp(0.15, 1.0);

    let _ = render_mode;

    view()
        .flex_1()
        .p(px(12.))
        .on_mouse_enter(move |_: &nsh_core::MouseEvent| {
            hovered_island.set(true);
            if controller.mode.get_untracked() == IslandMode::Compact {
                controller.expand();
            } else {
                controller.keep_open();
            }
        })
        .on_mouse_move(move |ev: &nsh_core::MouseEvent| {
            if ev.pressed_button == Some(nsh_core::MouseButton::Left) {
                let start = match sw_move_x.get() {
                    Some(s) => s,
                    None => {
                        sw_move_x.set(Some(ev.position.x.0));
                        sw_move_dx.set(0.0);
                        ev.position.x.0
                    }
                };
                let dx = ev.position.x.0 - start;
                if dx.abs() > 6.0 {
                    sw_move_dx.set(dx);
                    swipe_x.set(dx);
                    opacity.set(swipe_alpha(dx));
                }
            } else if sw_move_x.take().is_some() {
                let dx = sw_move_dx.replace(0.0);
                if dx.abs() >= 60.0 {
                    let target_x = if dx > 0.0 { 160.0 } else { -160.0 };
                    crate::ui::spring_bounce(swipe_x, dx, target_x, 1.0);
                    crate::ui::spring_bounce(opacity, swipe_alpha(dx), 0.0, 0.02);
                    set_timeout(std::time::Duration::from_millis(130), move || {
                        controller.force_dismiss();
                    });
                } else if dx.abs() > 6.0 {
                    crate::ui::spring_bounce(swipe_x, dx, 0.0, 0.5);
                    crate::ui::spring_bounce(opacity, swipe_alpha(dx), 1.0, 0.01);
                }
            }
        })
        .on_mouse_leave(move |_: &nsh_core::MouseEvent| {
            hovered_island.set(false);
            let was_swiping = sw_leave_x.take().is_some();
            let dx = sw_leave_dx.replace(0.0);
            if was_swiping && dx.abs() >= 48.0 {
                let target_x = if dx > 0.0 { 160.0 } else { -160.0 };
                crate::ui::spring_bounce(swipe_x, dx, target_x, 1.0);
                crate::ui::spring_bounce(opacity, swipe_alpha(dx), 0.0, 0.02);
                set_timeout(std::time::Duration::from_millis(130), move || {
                    controller.force_dismiss();
                });
                return;
            }
            if was_swiping && dx.abs() > 6.0 {
                crate::ui::spring_bounce(swipe_x, dx, 0.0, 0.5);
                crate::ui::spring_bounce(opacity, swipe_alpha(dx), 1.0, 0.01);
            }
            if controller.mode.get_untracked() == IslandMode::Expanded
                && hovered_peer.get_untracked().is_none()
            {
                controller.schedule_leave_dismiss(state);
            }
        })
        .on_mouse_up(move |ev: &nsh_core::MouseEvent| {
            let start = sw_up_x.take();
            let dx = start
                .map(|s| ev.position.x.0 - s)
                .unwrap_or_else(|| sw_up_dx.get());
            sw_up_dx.set(0.0);
            if dx.abs() >= 60.0 {
                let target_x = if dx > 0.0 { 160.0 } else { -160.0 };
                crate::ui::spring_bounce(swipe_x, dx, target_x, 1.0);
                crate::ui::spring_bounce(opacity, swipe_alpha(dx), 0.0, 0.02);
                set_timeout(std::time::Duration::from_millis(130), move || {
                    controller.force_dismiss();
                });
                return;
            }
            if dx.abs() > 6.0 {
                crate::ui::spring_bounce(swipe_x, dx, 0.0, 0.5);
                crate::ui::spring_bounce(opacity, swipe_alpha(dx), 1.0, 0.01);
                return;
            }
            if controller.mode.get_untracked() == IslandMode::Compact {
                controller.expand();
            } else {
                controller.keep_open();
            }
        })
        .on_key_down(move |ev: &KeyEvent| {
            if ev.key.as_str() == "Escape" {
                controller.force_dismiss();
            }
        })
        .child(
            view()
                .relative()
                .flex_1()
                .flex_col()
                .rounded(px(24.))
                .bg(theme::island_bg())
                .border_1()
                .border_color(theme::island_border())
                .shadow_md()
                .bind_translate_x(&swipe_x)
                .bind_translate_y(&slide_y)
                .bind_scale(&scale)
                .bind_opacity(&opacity)
                .child(dynamic(move || {
                    let s = island_state.get();
                    let t = crate::i18n::strings(crate::i18n::current(s.language));
                    if controller.mode.get() == IslandMode::Compact {
                        compact_pill(&s, t, feedback.get(), controller.shelf_items().len())
                    } else {
                        expanded_panel(
                            &s,
                            t,
                            hovered_peer,
                            &dispatch,
                            open_devices.clone(),
                            controller,
                        )
                    }
                })),
        )
}

fn compact_pill(
    s: &Snapshot,
    t: &'static Strings,
    feedback_msg: Option<String>,
    shelf_count: usize,
) -> View {
    let base = view()
        .flex_1()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(14.))
        .py(px(7.));

    if let Some(msg) = feedback_msg {
        return base.child(
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .child(crate::ui::glyph(
                    crate::ui::CHECK,
                    14.,
                    theme::island_green(),
                ))
                .child(
                    text(msg)
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::island_ink()),
                ),
        );
    }

    if let Some(active) = s
        .transfers
        .values()
        .find(|f| matches!(f.phase, Phase::Sending | Phase::Receiving))
    {
        let pct = active.done * 100 / active.total.max(1);
        let ratio = (active.done as f32 / active.total.max(1) as f32).clamp(0.0, 1.0);
        return base
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .child(crate::ui::glyph(
                        crate::ui::FILES,
                        14.,
                        theme::island_accent(),
                    ))
                    .child(
                        text(active.name.clone())
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::island_ink()),
                    ),
            )
            .child(
                view()
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        text(format!("{pct}%"))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::island_muted()),
                    )
                    .child(
                        view()
                            .w(px(46.))
                            .h(px(4.))
                            .flex_row()
                            .rounded(px(2.))
                            .overflow_hidden()
                            .child(view().flex_grow(ratio).bg(theme::island_accent()))
                            .child(view().flex_grow(1.0 - ratio).bg(theme::island_track())),
                    ),
            );
    }

    let online_count = online_peers(s).len();
    let audio_active = s.audio_sound_active || has_active_audio_routing(s);
    if audio_active {
        if let Some(media) = &s.now_playing {
            // Level 1 (artwork + title) & Level 2 (title only, crisp green icon badge).
            return base
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(media_artwork_thumb(
                            media.artwork_path.as_deref(),
                            22.0,
                            6.0,
                        ))
                        .child(
                            text(media.title.clone())
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::island_ink()),
                        ),
                )
                .child(crate::ui::glyph(
                    crate::ui::VOLUME,
                    13.5,
                    theme::island_green(),
                ));
        }

        // Level 3 graceful fallback: no OS media metadata available.
        let peer_hint = s
            .devices
            .iter()
            .find(|d| {
                s.diagnostics
                    .get(&d.id)
                    .is_some_and(|diag| diag.audio_receiving || diag.audio_sending)
            })
            .map(|d| format!("{} · {}", t.island_audio_on, d.name))
            .unwrap_or_else(|| t.island_audio_on.to_owned());
        return base
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .child(crate::ui::glyph(
                        crate::ui::VOLUME,
                        14.,
                        theme::island_green(),
                    ))
                    .child(
                        text(peer_hint)
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::island_ink()),
                    ),
            )
            .child(
                view()
                    .w(px(7.))
                    .h(px(7.))
                    .rounded(px(4.))
                    .bg(theme::island_green()),
            );
    }

    if shelf_count > 0 {
        return base
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(7.))
                    .child(crate::ui::glyph(
                        crate::ui::SHELF,
                        14.,
                        theme::island_accent(),
                    ))
                    .child(
                        text(t.island_shelf_title)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::island_ink()),
                    ),
            )
            .child(
                view()
                    .px(px(7.))
                    .py(px(1.5))
                    .rounded(px(999.))
                    .bg(theme::island_drop_active())
                    .child(
                        text(format!("{shelf_count}"))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::island_accent()),
                    ),
            );
    }

    base.child(
        view()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .child(crate::ui::glyph(
                crate::ui::BRAND,
                14.,
                theme::island_accent(),
            ))
            .child(
                text(t.island_title)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::island_ink()),
            ),
    )
    .child(
        view()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .child(crate::ui::dot(online_count > 0 && !s.options.all_paused))
            .child(
                text(format!("{online_count}"))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::island_muted()),
            ),
    )
}

fn expanded_panel(
    s: &Snapshot,
    t: &'static Strings,
    hovered_peer: Signal<Option<String>>,
    dispatch: &Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
    controller: IslandController,
) -> View {
    let peers: Vec<_> = s
        .devices
        .iter()
        .filter(|d| {
            d.trusted
                && matches!(d.state, rikka_session::State::Connected)
                && (s.diagnostics.get(&d.id).is_some_and(|diag| diag.files)
                    || s.transfers.contains_key(&d.id))
        })
        .cloned()
        .collect();

    let shelf_items = controller.shelf_items();
    let shelf_zone = shelf_drop_slot(hovered_peer, t, controller);

    let hero = if peers.is_empty() {
        let go = open_devices;
        view()
            .w_full()
            .flex_1()
            .flex_row()
            .gap(px(7.))
            .child(shelf_zone)
            .child(
                view()
                    .flex_1()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .px(px(11.))
                    .py(px(8.))
                    .rounded(px(16.))
                    .bg(theme::island_slot_bg())
                    .border_1()
                    .border_color(theme::island_slot_border())
                    .child(
                        text(t.island_no_peers)
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme::island_muted()),
                    )
                    .child(island_chip(
                        t.nav_devices,
                        None,
                        theme::island_slot_hover(),
                        theme::island_ink(),
                        move || {
                            controller.close();
                            go();
                        },
                    )),
            )
            .into_element()
    } else {
        let mut slots = view().w_full().flex_row().gap(px(7.)).child(shelf_zone);
        for peer in &peers {
            slots = slots.child(peer_drop_slot(
                s,
                peer,
                hovered_peer,
                t,
                dispatch,
                controller,
            ));
        }
        if peers.len() > 2 {
            scroll().flex_1().child(slots).into_element()
        } else {
            slots.flex_1().into_element()
        }
    };

    let mut root = view()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .gap(px(7.))
        .px(px(12.))
        .py(px(10.))
        .child(hero);

    if !shelf_items.is_empty() && hovered_peer.get().is_none() {
        root = root.child(shelf_strip(s, &shelf_items, t, dispatch, controller));
    }

    if !s.remote_clips.is_empty() && hovered_peer.get().is_none() {
        root = root.child(remote_clipboard_strip(s, t, dispatch, controller));
    }

    if let Some(media) = &s.now_playing
        && hovered_peer.get().is_none()
    {
        root = root.child(now_playing_bar(media, t, dispatch));
    }

    if hovered_peer.get().is_none() {
        root = root.child(quick_control_bar(s, t, dispatch, controller));
    }
    root
}

fn media_artwork_thumb(path: Option<&std::path::Path>, size: f32, radius: f32) -> View {
    if let Some(p) = path
        && p.is_file()
    {
        let uri = p.to_string_lossy().into_owned();
        return view()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .rounded(px(radius))
            .overflow_hidden()
            .bg(theme::island_slot_hover())
            .child(
                image(nsh_core::element::ImageSrc::from(uri))
                    .w(px(size))
                    .h(px(size)),
            );
    }
    view()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .bg(theme::island_green_tint())
        .child(crate::ui::glyph(
            crate::ui::VOLUME,
            size * 0.56,
            theme::island_green(),
        ))
}

fn remote_clipboard_strip(
    s: &Snapshot,
    t: &'static Strings,
    dispatch: &Dispatcher,
    controller: IslandController,
) -> View {
    let mut entries: Vec<(&String, &rikka_session::RemoteClipPreview)> =
        s.remote_clips.iter().collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.1.updated_at_ms));
    entries.truncate(2);

    let mut stack = view().w_full().flex_col().gap(px(5.));
    for (peer_id, clip) in entries {
        let peer_name = s
            .devices
            .iter()
            .find(|d| &d.id == peer_id)
            .map(|d| d.name.as_str())
            .unwrap_or(peer_id.as_str());
        let title = match clip.kind {
            rikka_session::RemoteClipKind::Image { width, height } => {
                format!("{} · {width}×{height}", t.island_clip_image)
            }
            rikka_session::RemoteClipKind::Text | rikka_session::RemoteClipKind::RichText => {
                if clip.preview.is_empty() {
                    t.island_remote_clip.to_owned()
                } else {
                    clip.preview.clone()
                }
            }
        };
        let subtitle = format!("{peer_name} · {}", t.island_remote_clip);

        let mut actions = view().flex_row().items_center().gap(px(4.)).flex_shrink_0();
        let id_copy = peer_id.clone();
        let send_copy = dispatch.clone();
        actions = actions.child(island_chip(
            t.island_clip_copy,
            None,
            theme::island_slot_hover(),
            theme::island_ink(),
            move || {
                send_copy(Command::ApplyRemoteClipboard {
                    peer: Some(id_copy.clone()),
                    plain_text: false,
                    as_file: false,
                });
                controller.feedback.set(Some(t.island_clip_copied.into()));
                controller.arm_idle_auto_hide();
            },
        ));
        if matches!(clip.kind, rikka_session::RemoteClipKind::RichText) {
            let id_plain = peer_id.clone();
            let send_plain = dispatch.clone();
            actions = actions.child(island_chip(
                t.island_clip_plain,
                None,
                theme::island_slot_bg(),
                theme::island_muted(),
                move || {
                    send_plain(Command::ApplyRemoteClipboard {
                        peer: Some(id_plain.clone()),
                        plain_text: true,
                        as_file: false,
                    });
                    controller.feedback.set(Some(t.island_clip_copied.into()));
                    controller.arm_idle_auto_hide();
                },
            ));
        }
        if matches!(clip.kind, rikka_session::RemoteClipKind::Image { .. }) {
            let id_file = peer_id.clone();
            let send_file = dispatch.clone();
            actions = actions.child(island_chip(
                t.island_clip_as_file,
                None,
                theme::island_slot_bg(),
                theme::island_muted(),
                move || {
                    send_file(Command::ApplyRemoteClipboard {
                        peer: Some(id_file.clone()),
                        plain_text: false,
                        as_file: true,
                    });
                    controller.feedback.set(Some(t.island_clip_copied.into()));
                    controller.arm_idle_auto_hide();
                },
            ));
        }

        stack = stack.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(9.))
                .py(px(5.))
                .rounded(px(14.))
                .bg(theme::island_slot_bg())
                .border_1()
                .border_color(theme::island_slot_border())
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            view()
                                .w(px(28.))
                                .h(px(28.))
                                .flex_shrink_0()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .bg(theme::island_slot_hover())
                                .child(crate::ui::glyph(
                                    crate::ui::CLIPBOARD,
                                    14.,
                                    theme::island_ink(),
                                )),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    text(title)
                                        .truncate()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::island_ink()),
                                )
                                .child(
                                    text(subtitle)
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(theme::island_muted()),
                                ),
                        ),
                )
                .child(actions),
        );
    }
    stack
}

fn now_playing_bar(
    media: &rikka_session::PeerMedia,
    t: &'static Strings,
    dispatch: &Dispatcher,
) -> View {
    let subtitle = if media.artist.is_empty() {
        media.peer_name.clone()
    } else {
        format!("{} · {}", media.artist, media.peer_name)
    };
    let send = dispatch.clone();
    let peer_id = media.peer_id.clone();

    view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(9.))
        .py(px(6.))
        .rounded(px(14.))
        .bg(theme::island_slot_bg())
        .border_1()
        .border_color(theme::island_slot_border())
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(media_artwork_thumb(
                    media.artwork_path.as_deref(),
                    32.0,
                    8.0,
                ))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            text(media.title.clone())
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::island_ink()),
                        )
                        .child(
                            text(subtitle)
                                .truncate()
                                .text_size(px(11.))
                                .text_color(theme::island_muted()),
                        ),
                ),
        )
        .child(crate::ui::ghost_button(
            t.island_media_play_pause,
            view()
                .w(px(26.))
                .h(px(26.))
                .flex_row()
                .items_center()
                .justify_center()
                .rounded(px(999.))
                .bg(theme::island_slot_hover())
                .child(crate::ui::glyph(crate::ui::PAUSE, 12., theme::island_ink())),
            move || send(Command::ToggleMediaPlayPause(peer_id.clone())),
        ))
}

const SHELF_HOVER_KEY: &str = "__rikka_shelf__";

fn shelf_drop_slot(
    hovered_peer: Signal<Option<String>>,
    t: &'static Strings,
    controller: IslandController,
) -> View {
    view()
        .w(px(126.))
        .flex_shrink_0()
        .min_h(px(66.))
        .overflow_hidden()
        .child(dynamic(move || {
            let active = hovered_peer.get().as_deref() == Some(SHELF_HOVER_KEY);
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .justify_center()
                .gap(px(4.))
                .px(px(11.))
                .py(px(8.))
                .rounded(px(16.))
                .border_1()
                .bg(if active {
                    theme::island_drop_active()
                } else {
                    theme::island_slot_bg()
                })
                .border_color(if active {
                    theme::island_accent()
                } else {
                    theme::island_slot_border()
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(crate::ui::glyph(
                            crate::ui::SHELF,
                            13.,
                            theme::island_accent(),
                        ))
                        .child(
                            text(t.island_shelf_title)
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::island_ink()),
                        ),
                )
                .child(
                    text(if active {
                        t.island_shelf_release
                    } else {
                        t.island_shelf_drop
                    })
                    .truncate()
                    .text_size(px(11.))
                    .text_color(if active {
                        theme::island_accent()
                    } else {
                        theme::island_muted()
                    }),
                )
        }))
        .on_file_drag_enter(move |_: &FileDragEvent| {
            controller.keep_open();
            hovered_peer.set(Some(SHELF_HOVER_KEY.to_owned()));
        })
        .on_file_drag_leave(move || {
            if hovered_peer.get_untracked().as_deref() == Some(SHELF_HOVER_KEY) {
                hovered_peer.set(None);
            }
        })
        .on_file_drop(move |ev: &FileDropEvent| {
            hovered_peer.set(None);
            if !ev.uris.is_empty() {
                controller.stash_uris(&ev.uris);
            }
        })
}

fn shelf_strip(
    s: &Snapshot,
    items: &[ShelfItem],
    t: &'static Strings,
    dispatch: &Dispatcher,
    controller: IslandController,
) -> View {
    let file_peers: Vec<(String, String)> = s
        .devices
        .iter()
        .filter(|d| {
            d.trusted
                && matches!(d.state, rikka_session::State::Connected)
                && s.diagnostics.get(&d.id).is_some_and(|diag| diag.files)
        })
        .map(|d| (d.id.clone(), d.name.clone()))
        .collect();

    let mut row = view().w_full().flex_row().items_center().gap(px(6.));
    for item in items {
        let item_id = item.id;
        let uris: Vec<String> = item
            .paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let mut trailing = view().flex_shrink_0().flex_row().items_center().gap(px(3.));

        if !file_peers.is_empty() {
            let peers_clone = file_peers.clone();
            let send = dispatch.clone();
            let send_uris = uris.clone();
            let sent_feedback = t.island_shelf_sent;
            trailing = trailing.child(crate::ui::ghost_button(
                t.island_shelf_send,
                view()
                    .w(px(22.))
                    .h(px(22.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(px(999.))
                    .bg(theme::island_slot_hover())
                    .child(crate::ui::glyph(
                        crate::ui::SEND,
                        11.5,
                        theme::island_accent(),
                    )),
                move || {
                    if peers_clone.len() == 1 {
                        send(Command::File(
                            peers_clone[0].0.clone(),
                            Act::Drop(send_uris.clone()),
                        ));
                        controller.flash_feedback(sent_feedback.to_owned());
                    } else {
                        let menu_items = peers_clone
                            .iter()
                            .map(|(pid, pname)| {
                                let tx = send.clone();
                                let peer_id = pid.clone();
                                let payload = send_uris.clone();
                                nsh_core::element::desktop::MenuItem::new(pname.clone()).on_select(
                                    move || {
                                        tx(Command::File(
                                            peer_id.clone(),
                                            Act::Drop(payload.clone()),
                                        ));
                                        controller.flash_feedback(sent_feedback.to_owned());
                                    },
                                )
                            })
                            .collect();
                        crate::ui::open_popup_menu(menu_items);
                    }
                },
            ));
        }

        let _ = item_id;
        row = row.child(draggable_file_card(
            item.paths.clone(),
            CardTone::Obsidian,
            (!file_peers.is_empty()).then(|| trailing.into_element()),
        ));
    }
    view()
        .w_full()
        .max_h(px(46.))
        .child(scroll().w_full().child(row))
}

fn quick_control_bar(
    s: &Snapshot,
    t: &'static Strings,
    dispatch: &Dispatcher,
    controller: IslandController,
) -> View {
    let online = online_peers(s);
    let has_online = !online.is_empty();
    let audio_active = has_active_audio_routing(s);
    let has_shared_monitor = s.kvm.as_ref().is_some_and(|k| k.hosts.len() >= 2);
    let paused = s.options.all_paused;

    let mut actions = view().flex_row().items_center().gap(px(6.));

    if has_online {
        let audio_send = dispatch.clone();
        let local_id = s.local_id.clone();
        let audio_bg = if audio_active {
            theme::island_green_tint()
        } else {
            theme::island_slot_bg()
        };
        let audio_fg = if audio_active {
            theme::island_green()
        } else {
            theme::island_ink()
        };
        let audio_label = if audio_active {
            t.island_audio_on
        } else {
            t.island_audio_here
        };
        let feedback_label = if audio_active {
            t.island_audio_reset
        } else {
            t.island_audio_here
        };
        actions = actions.child(island_chip(
            audio_label,
            Some(crate::ui::VOLUME),
            audio_bg,
            audio_fg,
            move || {
                if audio_active {
                    audio_send(Command::SetAudioSink(None));
                } else {
                    audio_send(Command::SetAudioSink(Some(local_id.clone())));
                }
                controller.flash_feedback(feedback_label.to_owned());
            },
        ));
    }

    if has_shared_monitor {
        let kvm_send = dispatch.clone();
        let feedback_label = t.island_screen_switched;
        actions = actions.child(island_chip(
            t.island_switch_screen,
            Some(crate::ui::MONITOR_SWITCH),
            theme::island_slot_bg(),
            theme::island_ink(),
            move || {
                kvm_send(Command::CycleKvm(None));
                controller.flash_feedback(feedback_label.to_owned());
            },
        ));
    }

    if has_online {
        let lock_send = dispatch.clone();
        let feedback_label = t.island_locked_feedback;
        actions = actions.child(island_chip(
            t.island_lock_all,
            Some(crate::ui::LOCK),
            theme::island_slot_bg(),
            theme::island_ink(),
            move || {
                lock_send(Command::LockAllPeers);
                controller.flash_feedback(feedback_label.to_owned());
            },
        ));
    }

    let pause_send = dispatch.clone();
    let pause_icon = if paused {
        crate::ui::PLAY
    } else {
        crate::ui::PAUSE
    };
    let pause_label = if paused {
        t.island_resume
    } else {
        t.island_pause
    };
    let pause_feedback = if paused {
        t.island_resumed_feedback
    } else {
        t.island_paused_feedback
    };
    let pause_bg = if paused {
        theme::island_danger_bg()
    } else {
        theme::island_slot_bg()
    };
    let pause_fg = if paused {
        theme::island_danger_fg()
    } else {
        theme::island_ink()
    };
    actions = actions.child(island_chip(
        pause_label,
        Some(pause_icon),
        pause_bg,
        pause_fg,
        move || {
            pause_send(Command::SetAllPaused(!paused));
            controller.flash_feedback(pause_feedback.to_owned());
        },
    ));

    view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .pt(px(6.))
        .border_t_1()
        .border_color(theme::island_slot_border())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(crate::ui::glyph(
                    crate::ui::BRAND,
                    13.,
                    theme::island_accent(),
                ))
                .child(crate::ui::dot(has_online && !paused)),
        )
        .child(actions)
}

fn island_chip(
    label: &'static str,
    icon: Option<&'static str>,
    bg: AdaptiveColor,
    fg: AdaptiveColor,
    on_press: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let mut inner = view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .px(px(9.))
        .py(px(4.))
        .rounded(px(999.))
        .bg(bg);
    if let Some(mark) = icon {
        inner = inner.child(crate::ui::glyph(mark, 12.5, fg));
    }
    inner = inner.child(
        text(label)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg),
    );
    crate::ui::ghost_button(label, inner, on_press)
}

fn online_peers(s: &Snapshot) -> Vec<&rikka_session::Device> {
    s.devices
        .iter()
        .filter(|d| d.trusted && matches!(d.state, rikka_session::State::Connected))
        .collect()
}

fn has_active_audio_routing(s: &Snapshot) -> bool {
    let online_ids: Vec<&str> = online_peers(s).iter().map(|d| d.id.as_str()).collect();
    s.options.audio_routes.iter().any(|(src, dst)| {
        (src == &s.local_id || online_ids.contains(&src.as_str()))
            && (dst == &s.local_id || online_ids.contains(&dst.as_str()))
    })
}

fn peer_drop_slot(
    s: &Snapshot,
    peer: &rikka_session::Device,
    hovered_peer: Signal<Option<String>>,
    t: &'static Strings,
    dispatch: &Dispatcher,
    controller: IslandController,
) -> View {
    let id = peer.id.clone();
    let peer_name = peer.name.clone();
    let send_drop = dispatch.clone();
    let send_act = dispatch.clone();
    let transfer = s.transfers.get(&peer.id).cloned();
    let can_drop = s.diagnostics.get(&id).is_some_and(|d| d.files)
        && transfer
            .as_ref()
            .is_none_or(|f| matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied));

    let slot_id = id.clone();
    let hover_check_id = id.clone();
    let mut slot = view()
        .flex_1()
        .min_w(px(154.))
        .min_h(px(66.))
        .overflow_hidden()
        .child(dynamic(move || {
            let active = hovered_peer.get().as_deref() == Some(hover_check_id.as_str());
            let dismiss_num = transfer.as_ref().and_then(|f| {
                if !f.received.is_empty()
                    || matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied)
                {
                    Some(f.number)
                } else {
                    None
                }
            });
            let peer_header = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(crate::ui::dot(true))
                        .child(
                            text(peer_name.clone())
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::island_ink()),
                        ),
                );
            let _ = dismiss_num;
            let mut content = view()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .justify_center()
                .gap(px(5.))
                .child(peer_header);

            if active && can_drop {
                content = content.child(
                    text(t.island_release_to)
                        .w_full()
                        .truncate()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::island_accent()),
                );
            } else if let Some(f) = transfer.clone() {
                let n = f.number;
                let send = send_act.clone();
                let pid = slot_id.clone();
                let moving = matches!(f.phase, Phase::Sending | Phase::Receiving);
                if moving {
                    let pct = f.done * 100 / f.total.max(1);
                    let ratio = (f.done as f32 / f.total.max(1) as f32).clamp(0.0, 1.0);
                    content = content
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.))
                                .child(
                                    text(format!("{} · {pct}%", f.name))
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(px(11.5))
                                        .text_color(theme::island_muted()),
                                )
                                .child(view().flex_shrink_0().child(island_chip(
                                    t.dev_cancel,
                                    None,
                                    theme::island_slot_hover(),
                                    theme::island_ink(),
                                    move || send(Command::File(pid.clone(), Act::Cancel(n))),
                                ))),
                        )
                        .child(
                            view()
                                .flex_row()
                                .h(px(3.5))
                                .rounded(px(2.))
                                .overflow_hidden()
                                .child(view().flex_grow(ratio).bg(theme::island_accent()))
                                .child(view().flex_grow(1. - ratio).bg(theme::island_track())),
                        );
                } else if f.phase == Phase::Incoming {
                    let decline_send = send.clone();
                    let decline_pid = pid.clone();
                    content = content.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                text(f.name)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(theme::island_muted()),
                            )
                            .child(
                                view()
                                    .flex_shrink_0()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(island_chip(
                                        t.dev_cancel,
                                        None,
                                        theme::island_slot_hover(),
                                        theme::island_ink(),
                                        move || {
                                            decline_send(Command::File(
                                                decline_pid.clone(),
                                                Act::Cancel(n),
                                            ))
                                        },
                                    ))
                                    .child(island_chip(
                                        t.file_accept,
                                        None,
                                        theme::island_accent(),
                                        theme::island_ink(),
                                        move || send(Command::File(pid.clone(), Act::Accept(n))),
                                    )),
                            ),
                    );
                } else if !f.received.is_empty() {
                    content = content.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(draggable_file_card(f.received, CardTone::Obsidian, None)),
                    );
                } else {
                    let phase = if f.disk_full {
                        t.disk_full
                    } else {
                        match f.phase {
                            Phase::Done => t.file_done,
                            Phase::Failed => t.file_failed,
                            Phase::Copied => t.file_copied,
                            _ => t.file_preparing,
                        }
                    };
                    let dismissible =
                        matches!(f.phase, Phase::Done | Phase::Failed | Phase::Copied);
                    if dismissible {
                        let paste_send = send.clone();
                        let paste_pid = pid.clone();
                        let mut row = view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                text(phase)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(theme::island_muted()),
                            );
                        if can_drop {
                            row = row.child(view().flex_shrink_0().child(island_chip(
                                t.file_paste,
                                None,
                                theme::island_slot_hover(),
                                theme::island_ink(),
                                move || paste_send(Command::File(paste_pid.clone(), Act::Paste)),
                            )));
                        }
                        content = content.child(row);
                    } else {
                        content = content.child(
                            text(phase)
                                .w_full()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(theme::island_muted()),
                        );
                    }
                }
            } else {
                let paste_send = send_act.clone();
                let paste_pid = slot_id.clone();
                let mut idle = view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        text(t.island_drop_to)
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme::island_muted()),
                    );
                if can_drop {
                    idle = idle.child(view().flex_shrink_0().child(island_chip(
                        t.file_paste,
                        None,
                        theme::island_slot_hover(),
                        theme::island_ink(),
                        move || paste_send(Command::File(paste_pid.clone(), Act::Paste)),
                    )));
                }
                content = content.child(idle);
            }

            view()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .px(px(11.))
                .py(px(8.))
                .rounded(px(16.))
                .border_1()
                .bg(if active {
                    theme::island_drop_active()
                } else {
                    theme::island_slot_bg()
                })
                .border_color(if active {
                    theme::island_accent()
                } else {
                    theme::island_slot_border()
                })
                .child(content)
        }));

    if can_drop {
        let enter_id = id.clone();
        let leave_id = id.clone();
        let drop_id = id;
        slot = slot
            .on_file_drag_enter(move |ev: &FileDragEvent| {
                controller.keep_open();
                tracing::info!(
                    peer = %enter_id,
                    uris = ev.uris.len(),
                    "rikka island received drag enter"
                );
                hovered_peer.set(Some(enter_id.clone()))
            })
            .on_file_drag_leave(move || {
                if hovered_peer.get_untracked().as_deref() == Some(leave_id.as_str()) {
                    hovered_peer.set(None);
                }
            })
            .on_file_drop(move |ev: &FileDropEvent| {
                controller.keep_open();
                tracing::info!(
                    peer = %drop_id,
                    uris = ev.uris.len(),
                    "rikka island received file drop"
                );
                hovered_peer.set(None);
                if !ev.uris.is_empty() {
                    send_drop(Command::File(drop_id.clone(), Act::Drop(ev.uris.clone())));
                }
            });
    }
    slot
}

/// Live shortcut recorder control for any customizable global shortcut.
pub fn shortcut_recorder_with(
    recording: Signal<bool>,
    current: String,
    mac: bool,
    a11y_label: &'static str,
    t: &'static Strings,
    on_change: impl Fn(String) + Clone + 'static,
) -> impl IntoElement {
    let label = if current.is_empty() {
        t.island_shortcut_none.to_owned()
    } else {
        format_shortcut(&current, mac)
    };
    let send = on_change;
    view()
        .capture_keys(move || {
            if recording.get() {
                KeyCapture::All
            } else {
                KeyCapture::None
            }
        })
        .on_key_down(move |ev: &KeyEvent| {
            if !recording.get() {
                return;
            }
            match ev.key.as_str() {
                "Escape" => recording.set(false),
                "Backspace" | "Delete" => {
                    recording.set(false);
                    send(String::new());
                }
                _ => {
                    if let Some(combo) = capture_key_event(ev) {
                        recording.set(false);
                        send(combo);
                    }
                }
            }
        })
        .child(crate::ui::ghost_button(
            a11y_label,
            dynamic(move || {
                if recording.get() {
                    view()
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .bg(theme::accent_tint())
                        .border_1()
                        .border_color(theme::accent())
                        .child(
                            text(t.island_shortcut_record)
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::accent()),
                        )
                } else {
                    crate::ui::pill(label.clone())
                }
            }),
            move || recording.update(|v| *v = !*v),
        ))
}

/// Key-combo recorder backed by a shared slot signal (`Option<String>`) so
/// dynamic lists (such as per-device cards) never allocate new signals per row.
pub fn shortcut_recorder_slot(
    recording_slot: Signal<Option<String>>,
    slot_id: String,
    current: String,
    mac: bool,
    a11y_label: &'static str,
    t: &'static Strings,
    on_change: impl Fn(String) + Clone + 'static,
) -> impl IntoElement {
    let label = if current.is_empty() {
        t.island_shortcut_none.to_owned()
    } else {
        format_shortcut(&current, mac)
    };
    let send = on_change;
    let cap_id = slot_id.clone();
    let key_id = slot_id.clone();
    let dyn_id = slot_id.clone();
    let btn_id = slot_id;
    view()
        .capture_keys(move || {
            if recording_slot.get().as_deref() == Some(cap_id.as_str()) {
                KeyCapture::All
            } else {
                KeyCapture::None
            }
        })
        .on_key_down(move |ev: &KeyEvent| {
            if recording_slot.get().as_deref() != Some(key_id.as_str()) {
                return;
            }
            match ev.key.as_str() {
                "Escape" => recording_slot.set(None),
                "Backspace" | "Delete" => {
                    recording_slot.set(None);
                    send(String::new());
                }
                _ => {
                    if let Some(combo) = capture_key_event(ev) {
                        recording_slot.set(None);
                        send(combo);
                    }
                }
            }
        })
        .child(crate::ui::ghost_button(
            a11y_label,
            dynamic(move || {
                if recording_slot.get().as_deref() == Some(dyn_id.as_str()) {
                    view()
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .bg(theme::accent_tint())
                        .border_1()
                        .border_color(theme::accent())
                        .child(
                            text(t.island_shortcut_record)
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::accent()),
                        )
                } else {
                    crate::ui::pill(label.clone())
                }
            }),
            move || {
                recording_slot.update(|slot| {
                    if slot.as_deref() == Some(btn_id.as_str()) {
                        *slot = None;
                    } else {
                        *slot = Some(btn_id.clone());
                    }
                });
            },
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{element::desktop::window as app_window, keymap::Modifiers};
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::{
        Device, Diagnostics, Edge, KvmHost, KvmState, LanguagePref, State, Transfer,
    };
    use std::sync::{Arc, Mutex};

    fn test_controller(state: Signal<Snapshot>, mode: IslandMode) -> IslandController {
        IslandController {
            state,
            mode: signal(mode),
            conflict: signal(false),
            auto_token: signal(0),
            progress_only: signal(false),
            audio_live_only: signal(false),
            muted_live: signal(false),
            feedback: signal(None),
            shelf: signal(Vec::new()),
            next_shelf_id: signal(0),
            hovered_island: signal(false),
            hovered_peer: signal(None),
        }
    }

    #[test]
    fn shortcut_capture_and_formatting_handle_mac_and_windows() {
        assert_eq!(format_shortcut("ctrl+alt+shift+f", true), "⌃⌥⇧F");
        assert_eq!(
            format_shortcut("ctrl+alt+shift+f", false),
            "Ctrl+Alt+Shift+F"
        );
        assert_eq!(format_shortcut("cmd+shift+space", true), "⌘⇧Space");

        // Bare key without modifiers is rejected.
        let mut bare = KeyEvent::default();
        bare.key = "f".into();
        bare.code = "KeyF".into();
        assert_eq!(capture_key_event(&bare), None);

        // macOS Option+Shift+F may report "ƒ" as `key`, so `code` takes precedence.
        let mut opt_f = KeyEvent::default();
        opt_f.key = "ƒ".into();
        opt_f.code = "KeyF".into();
        opt_f.modifiers = Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(capture_key_event(&opt_f).as_deref(), Some("alt+shift+f"));

        // Pure modifier press is ignored.
        let mut only_mod = KeyEvent::default();
        only_mod.key = "Shift".into();
        only_mod.code = "ShiftLeft".into();
        only_mod.modifiers = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(capture_key_event(&only_mod), None);
    }

    static DISPATCHED: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    fn sample_multi_peer_snapshot() -> Snapshot {
        let mut s = Snapshot {
            local_id: "local-mac".into(),
            language: LanguagePref::ZhHans,
            kvm: Some(KvmState {
                screen_id: "disp-1".into(),
                screen_name: "Studio Display".into(),
                single_display: true,
                owner: Some("local-mac".into()),
                auto_relay: false,
                ready: true,
                hosts: vec![
                    KvmHost {
                        id: "local-mac".into(),
                        name: "This Mac".into(),
                        is_local: true,
                        active: true,
                        ready: true,
                        port: Some(0x1B),
                    },
                    KvmHost {
                        id: "peer-1".into(),
                        name: "Tsuki".into(),
                        is_local: false,
                        active: false,
                        ready: true,
                        port: Some(0x0F),
                    },
                ],
            }),
            ..Default::default()
        };
        for (id, name, os) in [
            ("peer-1", "Tsuki", "windows"),
            ("peer-2", "MacBook", "macos"),
            ("peer-3", "Workstation", "linux"),
        ] {
            s.devices.push(Device {
                id: id.into(),
                name: name.into(),
                os: os.into(),
                app_version: None,
                edge: Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![],
                trusted: true,
                state: State::Connected,
                jitter_ms: 0,
                effective_hz: 500,
                rtt_ms: None,
                sharing: true,
                controlling: false,
            });
            s.diagnostics.insert(
                id.into(),
                Diagnostics {
                    files: true,
                    ..Default::default()
                },
            );
        }
        s
    }

    #[component]
    fn MultiPeerIslandFixture() -> impl IntoElement {
        let state = signal(sample_multi_peer_snapshot());
        let ctrl = test_controller(state, IslandMode::Expanded);
        app_window().id("island").content(move || {
            island_surface(
                state,
                Arc::new(|c| DISPATCHED.lock().unwrap().push(c)),
                IslandMode::Expanded,
                ctrl.feedback,
                || {},
                ctrl,
            )
        })
    }

    #[test]
    fn multi_device_island_has_no_close_chrome_and_dispatches_quick_controls() {
        DISPATCHED.lock().unwrap().clear();
        let t = crate::i18n::strings(crate::i18n::Lang::ZhHans);
        for (label, feedback) in [
            (t.island_audio_here, t.island_audio_here),
            (t.island_switch_screen, t.island_screen_switched),
            (t.island_lock_all, t.island_locked_feedback),
            (t.island_pause, t.island_paused_feedback),
        ] {
            let mut config = EngineConfig::new(windowed_root::<MultiPeerIslandFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            let mut app = Headless::start(config).unwrap();
            app.wait_for("Tsuki").unwrap();
            app.wait_for("MacBook").unwrap();
            app.wait_for("Workstation").unwrap();

            // Quick control bar exposes Audio, Screen switch, Lock, and Pause.
            app.wait_for("音频到本机").unwrap();
            app.wait_for("切屏").unwrap();
            app.wait_for("锁屏").unwrap();
            app.wait_for("暂停").unwrap();

            // Clicking a quick control dispatches its command and morphs the
            // single Island window in-place into the compact confirmation pill.
            app.press(label).unwrap();
            app.wait_for(feedback).unwrap();
        }

        let cmds = DISPATCHED.lock().unwrap();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::SetAudioSink(Some(id)) if id == "local-mac"))
        );
        assert!(cmds.iter().any(|c| matches!(c, Command::CycleKvm(None))));
        assert!(cmds.iter().any(|c| matches!(c, Command::LockAllPeers)));
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::SetAllPaused(true)))
        );
    }

    #[component]
    fn CompactProgressIslandFixture() -> impl IntoElement {
        let mut s = sample_multi_peer_snapshot();
        s.transfers.insert(
            "peer-1".into(),
            Transfer {
                retryable: false,
                number: 7,
                incoming_copy: false,
                name: "demo.mp4".into(),
                count: 1,
                phase: Phase::Sending,
                done: 40,
                total: 100,
                received: vec![],
                disk_full: false,
                native_drop: false,
                flight: None,
                folder: None,
            },
        );
        let state = signal(s);
        let ctrl = test_controller(state, IslandMode::Compact);
        app_window().id("island-compact").content(move || {
            island_surface(
                state,
                Arc::new(|_| {}),
                IslandMode::Compact,
                ctrl.feedback,
                || {},
                ctrl,
            )
        })
    }

    #[test]
    fn compact_live_activity_pill_displays_transfer_progress() {
        let mut config = EngineConfig::new(windowed_root::<CompactProgressIslandFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("demo.mp4").unwrap();
        app.wait_for("40%").unwrap();
    }

    static SHELF_COMMANDS: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn ShelfIslandFixture() -> impl IntoElement {
        let mut s = sample_multi_peer_snapshot();
        // Leave a single connected peer so quick-send dispatches directly without menu.
        s.devices.truncate(1);
        let state = signal(s);
        let ctrl = test_controller(state, IslandMode::Expanded);
        ctrl.stash_uris(&["/tmp/deck.pdf".to_owned(), "/tmp/screenshot.png".to_owned()]);
        app_window().id("island-shelf").content(move || {
            island_surface(
                state,
                Arc::new(|c| SHELF_COMMANDS.lock().unwrap().push(c)),
                IslandMode::Expanded,
                ctrl.feedback,
                || {},
                ctrl,
            )
        })
    }

    #[test]
    fn island_shelf_renders_file_card_stack_and_quick_sends_to_peer() {
        SHELF_COMMANDS.lock().unwrap().clear();
        let mut config = EngineConfig::new(windowed_root::<ShelfIslandFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("暂存架").unwrap();
        app.wait_for("deck.pdf").unwrap();
        app.wait_for("+1").unwrap();

        app.press("发送到设备").unwrap();
        let cmds = SHELF_COMMANDS.lock().unwrap();
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::File(pid, Act::Drop(uris))
                if pid == "peer-1" && uris.len() == 2 && uris[0] == "/tmp/deck.pdf"
        )));
    }

    static MEDIA_COMMANDS: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn NowPlayingIslandFixture() -> impl IntoElement {
        let mut s = sample_multi_peer_snapshot();
        s.audio_sound_active = true;
        s.now_playing = Some(rikka_session::PeerMedia {
            peer_id: "peer-1".into(),
            peer_name: "Tsuki".into(),
            title: "Midnight City".into(),
            artist: "M83".into(),
            artwork_path: None,
        });
        let state = signal(s);
        let ctrl = test_controller(state, IslandMode::Expanded);
        app_window()
            .id("island-now-playing")
            .default_size(nsh_core::prelude::size(px(662.), px(320.)))
            .content(move || {
                island_surface(
                    state,
                    Arc::new(|c| MEDIA_COMMANDS.lock().unwrap().push(c)),
                    IslandMode::Expanded,
                    ctrl.feedback,
                    || {},
                    ctrl,
                )
            })
    }

    #[test]
    fn now_playing_bar_renders_metadata_and_dispatches_play_pause() {
        MEDIA_COMMANDS.lock().unwrap().clear();
        let mut config = EngineConfig::new(windowed_root::<NowPlayingIslandFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Midnight City").unwrap();
        app.wait_for("M83 · Tsuki").unwrap();
        app.wait_for("播放或暂停").unwrap();

        app.press("播放或暂停").unwrap();
        let cmds = MEDIA_COMMANDS.lock().unwrap();
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::ToggleMediaPlayPause(pid) if pid == "peer-1"
        )));
    }

    static CLIP_COMMANDS: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn RemoteClipIslandFixture() -> impl IntoElement {
        let mut s = sample_multi_peer_snapshot();
        s.options.clipboard_mode = rikka_session::ClipboardMode::LocalFirst;
        s.remote_clips.insert(
            "peer-1".into(),
            rikka_session::RemoteClipPreview {
                kind: rikka_session::RemoteClipKind::RichText,
                preview: "cargo test --workspace".into(),
                bytes: 64,
                updated_at_ms: 1000,
            },
        );
        let state = signal(s);
        let ctrl = test_controller(state, IslandMode::Expanded);
        app_window()
            .id("island-remote-clip")
            .default_size(nsh_core::prelude::size(px(662.), px(320.)))
            .content(move || {
                island_surface(
                    state,
                    Arc::new(|c| CLIP_COMMANDS.lock().unwrap().push(c)),
                    IslandMode::Expanded,
                    ctrl.feedback,
                    || {},
                    ctrl,
                )
            })
    }

    #[test]
    fn remote_clipboard_strip_renders_preview_and_dispatches_copy_and_plain_text() {
        CLIP_COMMANDS.lock().unwrap().clear();
        let mut config = EngineConfig::new(windowed_root::<RemoteClipIslandFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("cargo test --workspace").unwrap();
        app.wait_for("Tsuki · 远端剪贴板").unwrap();

        app.press("复制").unwrap();
        app.press("纯文本").unwrap();
        let cmds = CLIP_COMMANDS.lock().unwrap();
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::ApplyRemoteClipboard {
                peer: Some(pid),
                plain_text: false,
                as_file: false,
            } if pid == "peer-1"
        )));
        assert!(cmds.iter().any(|c| matches!(
            c,
            Command::ApplyRemoteClipboard {
                peer: Some(pid),
                plain_text: true,
                as_file: false,
            } if pid == "peer-1"
        )));
    }
}
