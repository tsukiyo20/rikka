//! On-demand native floating File Drop Island supporting 1 to N connected peers,
//! spring entrance animation, and a user-customizable global shortcut.
use super::*;
use nsh_core::{
    desktop::window::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    element::desktop,
    keyboard::{KeyCapture, KeyEvent},
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy)]
pub struct IslandController {
    open: Signal<bool>,
    conflict: Signal<bool>,
    auto_token: Signal<u64>,
    progress_only: Signal<bool>,
}

impl IslandController {
    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn has_conflict(&self) -> bool {
        self.conflict.get()
    }

    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    pub(crate) fn mirror(self, open: bool, conflict: bool) {
        self.open.set(open);
        self.conflict.set(conflict);
    }
    pub fn toggle(&self) {
        #[cfg(all(target_os = "macos", feature = "mac-split"))]
        if let Some(c) = crate::CLIENT.get() {
            c.action(crate::split::shell::Action::Island);
            return;
        }
        self.keep_open();
        self.open.update(|v| *v = !*v);
    }

    pub fn open(&self) {
        self.keep_open();
        self.open.set(true);
    }

    /// Cancels any pending auto-dismiss / progress-only close because the user
    /// interacted with or manually opened the island.
    pub fn keep_open(&self) {
        self.auto_token.update(|n| *n = n.wrapping_add(1));
        self.progress_only.set(false);
    }

    /// Opens the island for a newly received file and automatically closes it
    /// after 5 seconds unless the user hovers, clicks, or drops files on it.
    pub fn open_auto_dismiss(&self, state: Signal<Snapshot>) {
        if self.open.get_untracked() && !self.progress_only.get_untracked() {
            return;
        }
        self.progress_only.set(false);
        self.open.set(true);
        let token = self.auto_token.get_untracked().wrapping_add(1);
        self.auto_token.set(token);
        let open = self.open;
        let auto_token = self.auto_token;
        set_timeout(std::time::Duration::from_secs(5), move || {
            if auto_token.get_untracked() != token {
                return;
            }
            let awaiting_confirm =
                state.with_untracked(|s| s.transfers.values().any(|f| f.phase == Phase::Incoming));
            if !awaiting_confirm {
                open.set(false);
            }
        });
    }

    /// Opens the island solely to display a >2s transfer progress bar; closes
    /// automatically when the transfer finishes unless the user interacts.
    pub fn open_progress(&self) {
        if !self.open.get_untracked() {
            self.progress_only.set(true);
            self.open.set(true);
        }
    }

    pub fn close_if_progress(&self) {
        if self.progress_only.get_untracked() {
            self.progress_only.set(false);
            self.open.set(false);
        }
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
    let open = signal(false);
    let conflict = signal(false);
    let auto_token = signal(0_u64);
    let progress_only = signal(false);
    let controller = IslandController {
        open,
        conflict,
        auto_token,
        progress_only,
    };

    if !crate::owns_background() {
        return controller;
    }
    // Re-register the global shortcut only when the configured binding changes.
    let shortcut = computed(move || state.with(|s| s.options.island_shortcut.clone()));
    effect(move || {
        let binding = shortcut.get();
        conflict.set(false);
        if option_env!("RIKKA_P0").is_some() || binding.is_empty() {
            return;
        }
        let answer = desktop::register_global_shortcut(&binding, move || controller.toggle());
        spawn(async move {
            if !answer.await {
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
    effect(move || {
        let is_open = open.get();
        let bucket = peer_bucket.get();
        if let Some(old) = current_eff.borrow_mut().take() {
            old.close();
        }
        if !is_open {
            return;
        }
        let (width, height) = match bucket {
            0 => (340.0_f32, 112.0_f32),
            1 => (400.0_f32, 148.0_f32),
            2 => (520.0_f32, 154.0_f32),
            _ => (640.0_f32, 154.0_f32),
        };
        let position = desktop::displays()
            .into_iter()
            .find(|d| d.primary)
            .or_else(|| desktop::displays().into_iter().next())
            .map(|d| {
                let x = d.bounds.origin.x.0 + ((d.bounds.size.width.0 - width) * 0.5).max(8.0);
                let top_inset = if cfg!(target_os = "macos") {
                    40.0
                } else {
                    14.0
                };
                let y = d.bounds.origin.y.0 + top_inset;
                WindowPosition::At(point(px(x), px(y)))
            })
            .unwrap_or(WindowPosition::Center);

        let mut attrs = WindowAttributes::default();
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_escape = Some(true);
        attrs.close_on_blur = Some(false);
        attrs.transparent = Some(true);
        attrs.activate = Some(false);
        let send = dispatch.clone();
        let open_devs = open_devices.clone();
        let close_sig = open;
        let window = desktop::window()
            .id("file-drop-island")
            .kind(WindowKind::Popup)
            .default_size(nsh_core::prelude::size(px(width), px(height)))
            .default_position(position)
            .attributes(attrs)
            .on_open_change(move |ev| {
                if !ev.open {
                    close_sig.set(false);
                }
            })
            .content(move || {
                island_surface(
                    state,
                    send.clone(),
                    open_devs.clone(),
                    move || {
                        controller.keep_open();
                        close_sig.set(false)
                    },
                    move || controller.keep_open(),
                )
            });
        if let Some(w) = desktop::open_window(window) {
            current_eff.replace(Some(w));
        }
    });

    controller
}

/// Interactive island root view with spring entrance animation and Esc-to-close.
pub(super) fn island_surface(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
    on_close: impl Fn() + Clone + 'static,
    on_interact: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    let slide_y = animated_value(-14.0_f32);
    let slide_pos = signal(-14.0_f32);
    let slide_token = signal(0_u64);
    let hovered_peer: Signal<Option<String>> = signal(None);
    crate::ui::spring_to(slide_y, slide_token, slide_pos, 0.0);

    let esc_close = on_close.clone();
    let interact_hover = on_interact.clone();
    let interact_click = on_interact;
    view()
        .flex_1()
        .p(px(4.))
        .on_mouse_enter(move |_: &nsh_core::MouseEvent| interact_hover())
        .on_mouse_up(move |_: &nsh_core::MouseEvent| interact_click())
        .on_key_down(move |ev: &KeyEvent| {
            if ev.key.as_str() == "Escape" {
                esc_close();
            }
        })
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap(px(8.))
                .px(px(14.))
                .py(px(11.))
                .rounded(px(20.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_lg()
                .bind_translate_y(&slide_y)
                .child(dynamic(move || {
                    let s = state.get();
                    let t = crate::i18n::strings(crate::i18n::current(s.language));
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

                    let close_btn = on_close.clone();
                    let mut header = view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(crate::ui::glyph(crate::ui::BRAND, 14., theme::accent()))
                                .child(
                                    text(t.island_title)
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::ink()),
                                ),
                        );
                    let mut right = view().flex_row().items_center().gap(px(6.));
                    if peers.len() >= 2 {
                        right = right.child(crate::ui::pill(format!("{}", peers.len())));
                    }
                    right = right.child(crate::ui::icon_button(
                        t.file_dismiss,
                        crate::ui::CLOSE,
                        close_btn,
                    ));
                    header = header.child(right);

                    if peers.is_empty() {
                        let go = open_devices.clone();
                        let close_after = on_close.clone();
                        return view().flex_1().flex_col().gap(px(8.)).child(header).child(
                            view()
                                .flex_1()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .px(px(12.))
                                .py(px(8.))
                                .rounded(px(12.))
                                .bg(theme::pin_bg())
                                .border_1()
                                .border_color(theme::card_border())
                                .child(caption(t.island_no_peers))
                                .child(action(t.nav_devices, Kind::Quiet, move || {
                                    close_after();
                                    go();
                                })),
                        );
                    }

                    let mut slots = view().w_full().flex_row().gap(px(8.));
                    for peer in &peers {
                        slots = slots.child(peer_drop_slot(&s, peer, hovered_peer, t, &dispatch));
                    }
                    let body = if peers.len() > 3 {
                        scroll().flex_1().child(slots).into_element()
                    } else {
                        slots.flex_1().into_element()
                    };
                    view()
                        .flex_1()
                        .min_h(px(0.))
                        .flex_col()
                        .gap(px(8.))
                        .child(header)
                        .child(body)
                })),
        )
}

fn peer_drop_slot(
    s: &Snapshot,
    peer: &rikka_session::Device,
    hovered_peer: Signal<Option<String>>,
    t: &'static Strings,
    dispatch: &Dispatcher,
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
        .min_w(px(160.))
        .min_h(px(72.))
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
            let mut peer_header = view()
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
                                .text_color(theme::ink()),
                        ),
                );
            if let Some(n) = dismiss_num {
                let dismiss_send = send_act.clone();
                let dismiss_pid = slot_id.clone();
                peer_header = peer_header.child(view().flex_shrink_0().child(
                    crate::ui::icon_button(t.file_dismiss, crate::ui::CLOSE, move || {
                        dismiss_send(Command::File(dismiss_pid.clone(), Act::Cancel(n)))
                    }),
                ));
            }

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
                        .text_color(theme::muted()),
                );
            } else if let Some(f) = transfer.clone() {
                let n = f.number;
                let send = send_act.clone();
                let pid = slot_id.clone();
                let moving = matches!(f.phase, Phase::Sending | Phase::Receiving);
                if moving {
                    let pct = f.done * 100 / f.total.max(1);
                    let ratio = f.done as f32 / f.total.max(1) as f32;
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
                                        .text_size(px(12.))
                                        .text_color(theme::muted()),
                                )
                                .child(view().flex_shrink_0().child(action(
                                    t.dev_cancel,
                                    Kind::Quiet,
                                    move || send(Command::File(pid.clone(), Act::Cancel(n))),
                                ))),
                        )
                        .child(
                            view()
                                .flex_row()
                                .h(px(4.))
                                .rounded(px(2.))
                                .overflow_hidden()
                                .child(view().flex_grow(ratio).bg(theme::accent()))
                                .child(view().flex_grow(1. - ratio).bg(theme::segment_track())),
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
                                    .text_size(px(12.))
                                    .text_color(theme::muted()),
                            )
                            .child(
                                view()
                                    .flex_shrink_0()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(action(t.dev_cancel, Kind::Quiet, move || {
                                        decline_send(Command::File(
                                            decline_pid.clone(),
                                            Act::Cancel(n),
                                        ))
                                    }))
                                    .child(action(t.file_accept, Kind::Primary, move || {
                                        send(Command::File(pid.clone(), Act::Accept(n)))
                                    })),
                            ),
                    );
                } else if !f.received.is_empty() {
                    content = content.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(drag_handle(t, f.received)),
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
                                    .text_size(px(12.))
                                    .text_color(theme::muted()),
                            );
                        if can_drop {
                            row = row.child(view().flex_shrink_0().child(action(
                                t.file_paste,
                                Kind::Quiet,
                                move || paste_send(Command::File(paste_pid.clone(), Act::Paste)),
                            )));
                        }
                        content = content.child(row);
                    } else {
                        content = content.child(
                            text(phase)
                                .w_full()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(theme::muted()),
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
                            .text_size(px(12.))
                            .text_color(theme::muted()),
                    );
                if can_drop {
                    idle = idle.child(view().flex_shrink_0().child(action(
                        t.file_paste,
                        Kind::Quiet,
                        move || paste_send(Command::File(paste_pid.clone(), Act::Paste)),
                    )));
                }
                content = content.child(idle);
            }

            view()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(13.))
                .border_1()
                .bg(if active {
                    theme::accent_tint()
                } else {
                    theme::pin_bg()
                })
                .border_color(if active {
                    theme::accent()
                } else {
                    theme::card_border()
                })
                .child(content)
        }));

    if can_drop {
        let enter_id = id.clone();
        let leave_id = id.clone();
        let drop_id = id;
        slot = slot
            .on_file_drag_enter(move |ev: &FileDragEvent| {
                tracing::info!(
                    peer = %enter_id,
                    uris = ev.uris.len(),
                    "file drop island received drag enter"
                );
                hovered_peer.set(Some(enter_id.clone()))
            })
            .on_file_drag_leave(move || {
                if hovered_peer.get_untracked().as_deref() == Some(leave_id.as_str()) {
                    hovered_peer.set(None);
                }
            })
            .on_file_drop(move |ev: &FileDropEvent| {
                tracing::info!(
                    peer = %drop_id,
                    uris = ev.uris.len(),
                    "file drop island received file drop"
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

/// Live shortcut recorder control for the File Transfer page.
pub(super) fn shortcut_recorder(
    recording: Signal<bool>,
    current: String,
    mac: bool,
    t: &'static Strings,
    dispatch: Dispatcher,
) -> impl IntoElement {
    shortcut_recorder_with(
        recording,
        current,
        mac,
        t.island_shortcut_label,
        t,
        move |v| dispatch(Command::SetIslandShortcut(v)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::{element::desktop::window as app_window, keymap::Modifiers};
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use rikka_session::{Device, Diagnostics, Edge, LanguagePref, State};
    use std::sync::{Arc, Mutex};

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

    static DROPPED: Mutex<Vec<Command>> = Mutex::new(Vec::new());

    #[component]
    fn MultiPeerIslandFixture() -> impl IntoElement {
        let mut s = Snapshot {
            language: LanguagePref::ZhHans,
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
        let state = signal(s);
        app_window().id("island").content(move || {
            island_surface(
                state,
                Arc::new(|c| DROPPED.lock().unwrap().push(c)),
                || {},
                || {},
                || {},
            )
        })
    }

    #[test]
    fn multi_device_island_routes_drop_to_exact_peer_slot() {
        DROPPED.lock().unwrap().clear();
        let mut config = EngineConfig::new(windowed_root::<MultiPeerIslandFixture>());
        config.environment.os = nsh_core::platform::Os::MacOs;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("文件灵动岛").unwrap();
        app.wait_for("3").unwrap();
        app.wait_for("MacBook").unwrap();
        app.drop_files("MacBook", vec!["file:///tmp/design.png".into()])
            .unwrap();
        assert!(matches!(
            DROPPED.lock().unwrap().as_slice(),
            [Command::File(id, Act::Drop(paths))] if id == "peer-2" && paths.len() == 1
        ));
    }
}
