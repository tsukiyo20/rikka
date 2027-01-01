//! Interactive visual keyboard mapper modal for global cross-computer key remapping.
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, ghost_button, segmented},
};
use nsh_core::prelude::*;
use rikka_session::{Command, KeyRemap, KeyRemapScope, RemapKey, Snapshot};

#[derive(Clone, Copy)]
struct KeySpec {
    scan: i32,
    label: &'static str,
    mac_label: Option<&'static str>,
    /// Width in standard key units (1.0 = 40px).
    units: f32,
}

impl KeySpec {
    const fn k(scan: i32, label: &'static str, units: f32) -> Self {
        Self {
            scan,
            label,
            mac_label: None,
            units,
        }
    }

    const fn km(scan: i32, label: &'static str, mac_label: &'static str, units: f32) -> Self {
        Self {
            scan,
            label,
            mac_label: Some(mac_label),
            units,
        }
    }

    fn display(self, mac: bool) -> &'static str {
        if mac {
            self.mac_label.unwrap_or(self.label)
        } else {
            self.label
        }
    }
}

const ROW_FN: &[KeySpec] = &[
    KeySpec::k(1, "Esc", 1.15),
    KeySpec::k(59, "F1", 1.0),
    KeySpec::k(60, "F2", 1.0),
    KeySpec::k(61, "F3", 1.0),
    KeySpec::k(62, "F4", 1.0),
    KeySpec::k(63, "F5", 1.0),
    KeySpec::k(64, "F6", 1.0),
    KeySpec::k(65, "F7", 1.0),
    KeySpec::k(66, "F8", 1.0),
    KeySpec::k(67, "F9", 1.0),
    KeySpec::k(68, "F10", 1.0),
    KeySpec::k(87, "F11", 1.0),
    KeySpec::k(88, "F12", 1.0),
    KeySpec::k(0x153, "Del", 1.35),
];

const ROW_NUM: &[KeySpec] = &[
    KeySpec::k(41, "`", 1.0),
    KeySpec::k(2, "1", 1.0),
    KeySpec::k(3, "2", 1.0),
    KeySpec::k(4, "3", 1.0),
    KeySpec::k(5, "4", 1.0),
    KeySpec::k(6, "5", 1.0),
    KeySpec::k(7, "6", 1.0),
    KeySpec::k(8, "7", 1.0),
    KeySpec::k(9, "8", 1.0),
    KeySpec::k(10, "9", 1.0),
    KeySpec::k(11, "0", 1.0),
    KeySpec::k(12, "-", 1.0),
    KeySpec::k(13, "=", 1.0),
    KeySpec::km(14, "Bksp", "⌫", 1.5),
];

const ROW_TOP: &[KeySpec] = &[
    KeySpec::k(15, "Tab", 1.4),
    KeySpec::k(16, "Q", 1.0),
    KeySpec::k(17, "W", 1.0),
    KeySpec::k(18, "E", 1.0),
    KeySpec::k(19, "R", 1.0),
    KeySpec::k(20, "T", 1.0),
    KeySpec::k(21, "Y", 1.0),
    KeySpec::k(22, "U", 1.0),
    KeySpec::k(23, "I", 1.0),
    KeySpec::k(24, "O", 1.0),
    KeySpec::k(25, "P", 1.0),
    KeySpec::k(26, "[", 1.0),
    KeySpec::k(27, "]", 1.0),
    KeySpec::k(43, "\\", 1.1),
];

const ROW_HOME: &[KeySpec] = &[
    KeySpec::k(58, "Caps", 1.75),
    KeySpec::k(30, "A", 1.0),
    KeySpec::k(31, "S", 1.0),
    KeySpec::k(32, "D", 1.0),
    KeySpec::k(33, "F", 1.0),
    KeySpec::k(34, "G", 1.0),
    KeySpec::k(35, "H", 1.0),
    KeySpec::k(36, "J", 1.0),
    KeySpec::k(37, "K", 1.0),
    KeySpec::k(38, "L", 1.0),
    KeySpec::k(39, ";", 1.0),
    KeySpec::k(40, "'", 1.0),
    KeySpec::km(28, "Enter", "⏎", 1.85),
];

const ROW_BOTTOM: &[KeySpec] = &[
    KeySpec::km(42, "L-Shift", "L⇧", 2.0),
    KeySpec::k(44, "Z", 1.0),
    KeySpec::k(45, "X", 1.0),
    KeySpec::k(46, "C", 1.0),
    KeySpec::k(47, "V", 1.0),
    KeySpec::k(48, "B", 1.0),
    KeySpec::k(49, "N", 1.0),
    KeySpec::k(50, "M", 1.0),
    KeySpec::k(51, ",", 1.0),
    KeySpec::k(52, ".", 1.0),
    KeySpec::k(53, "/", 1.0),
    KeySpec::km(54, "R-Shift", "R⇧", 1.6),
    KeySpec::k(0x148, "↑", 1.0),
];

const ROW_MOD_MAC: &[KeySpec] = &[
    KeySpec::km(29, "L-Ctrl", "L⌃", 1.25),
    KeySpec::km(56, "L-Alt", "L⌥", 1.25),
    KeySpec::km(0x15b, "L-Win", "L⌘", 1.35),
    KeySpec::k(57, "Space", 4.65),
    KeySpec::km(0x15c, "R-Win", "R⌘", 1.25),
    KeySpec::km(0x138, "R-Alt", "R⌥", 1.1),
    KeySpec::km(0x11d, "R-Ctrl", "R⌃", 1.1),
    KeySpec::k(0x14b, "←", 0.9),
    KeySpec::k(0x150, "↓", 0.9),
    KeySpec::k(0x14d, "→", 0.9),
];

const ROW_MOD_WIN: &[KeySpec] = &[
    KeySpec::k(29, "L-Ctrl", 1.25),
    KeySpec::k(0x15b, "L-Win", 1.25),
    KeySpec::k(56, "L-Alt", 1.25),
    KeySpec::k(57, "Space", 4.75),
    KeySpec::k(0x138, "R-Alt", 1.1),
    KeySpec::k(0x15c, "R-Win", 1.1),
    KeySpec::k(0x11d, "R-Ctrl", 1.15),
    KeySpec::k(0x14b, "←", 0.9),
    KeySpec::k(0x150, "↓", 0.9),
    KeySpec::k(0x14d, "→", 0.9),
];

fn all_specs(mac: bool) -> [&'static [KeySpec]; 6] {
    [
        ROW_FN,
        ROW_NUM,
        ROW_TOP,
        ROW_HOME,
        ROW_BOTTOM,
        if mac { ROW_MOD_MAC } else { ROW_MOD_WIN },
    ]
}

/// Human-readable short label for any `RemapKey` (legacy or full-keyboard scan).
pub(super) fn format_remap_key(key: RemapKey, mac: bool) -> String {
    match key {
        RemapKey::Ctrl => if mac { "⌃ Ctrl" } else { "Ctrl" }.to_owned(),
        RemapKey::Alt => if mac { "⌥ Option" } else { "Alt" }.to_owned(),
        RemapKey::Meta => if mac { "⌘ Cmd" } else { "Win" }.to_owned(),
        RemapKey::Shift => "Shift".to_owned(),
        RemapKey::CapsLock => "Caps".to_owned(),
        RemapKey::Escape => "Esc".to_owned(),
        RemapKey::Scan(scan) => {
            for row in all_specs(mac) {
                if let Some(spec) = row.iter().find(|k| k.scan == scan) {
                    return spec.display(mac).to_owned();
                }
            }
            match scan {
                0x147 => "Home".to_owned(),
                0x14f => "End".to_owned(),
                0x149 => "PgUp".to_owned(),
                0x151 => "PgDn".to_owned(),
                0x152 => "Ins".to_owned(),
                _ => format!("Key #{scan:#x}"),
            }
        }
    }
}

/// Maps a DOM/NSH `KeyEvent` (`code` / `key`) to a portable PC set-1 scan code.
pub(super) fn scan_from_key_event(code: &str, key: &str) -> Option<i32> {
    let by_code = match code {
        "Escape" => Some(1),
        "Digit1" => Some(2),
        "Digit2" => Some(3),
        "Digit3" => Some(4),
        "Digit4" => Some(5),
        "Digit5" => Some(6),
        "Digit6" => Some(7),
        "Digit7" => Some(8),
        "Digit8" => Some(9),
        "Digit9" => Some(10),
        "Digit0" => Some(11),
        "Minus" => Some(12),
        "Equal" => Some(13),
        "Backspace" => Some(14),
        "Tab" => Some(15),
        "KeyQ" => Some(16),
        "KeyW" => Some(17),
        "KeyE" => Some(18),
        "KeyR" => Some(19),
        "KeyT" => Some(20),
        "KeyY" => Some(21),
        "KeyU" => Some(22),
        "KeyI" => Some(23),
        "KeyO" => Some(24),
        "KeyP" => Some(25),
        "BracketLeft" => Some(26),
        "BracketRight" => Some(27),
        "Enter" => Some(28),
        "ControlLeft" => Some(29),
        "KeyA" => Some(30),
        "KeyS" => Some(31),
        "KeyD" => Some(32),
        "KeyF" => Some(33),
        "KeyG" => Some(34),
        "KeyH" => Some(35),
        "KeyJ" => Some(36),
        "KeyK" => Some(37),
        "KeyL" => Some(38),
        "Semicolon" => Some(39),
        "Quote" => Some(40),
        "Backquote" => Some(41),
        "ShiftLeft" => Some(42),
        "Backslash" => Some(43),
        "KeyZ" => Some(44),
        "KeyX" => Some(45),
        "KeyC" => Some(46),
        "KeyV" => Some(47),
        "KeyB" => Some(48),
        "KeyN" => Some(49),
        "KeyM" => Some(50),
        "Comma" => Some(51),
        "Period" => Some(52),
        "Slash" => Some(53),
        "ShiftRight" => Some(54),
        "AltLeft" => Some(56),
        "Space" => Some(57),
        "CapsLock" => Some(58),
        "F1" => Some(59),
        "F2" => Some(60),
        "F3" => Some(61),
        "F4" => Some(62),
        "F5" => Some(63),
        "F6" => Some(64),
        "F7" => Some(65),
        "F8" => Some(66),
        "F9" => Some(67),
        "F10" => Some(68),
        "F11" => Some(87),
        "F12" => Some(88),
        "ControlRight" => Some(0x11d),
        "AltRight" => Some(0x138),
        "Home" => Some(0x147),
        "ArrowUp" => Some(0x148),
        "PageUp" => Some(0x149),
        "ArrowLeft" => Some(0x14b),
        "ArrowRight" => Some(0x14d),
        "End" => Some(0x14f),
        "ArrowDown" => Some(0x150),
        "PageDown" => Some(0x151),
        "Insert" => Some(0x152),
        "Delete" => Some(0x153),
        "MetaLeft" | "OSLeft" => Some(0x15b),
        "MetaRight" | "OSRight" => Some(0x15c),
        _ => None,
    };
    if by_code.is_some() {
        return by_code;
    }
    match key {
        "Escape" => Some(1),
        "Backspace" => Some(14),
        "Tab" => Some(15),
        "Enter" => Some(28),
        "Control" => Some(29),
        "Shift" => Some(42),
        "Alt" => Some(56),
        " " => Some(57),
        "CapsLock" => Some(58),
        "Meta" | "OS" | "Super" => Some(0x15b),
        "Delete" => Some(0x153),
        "ArrowUp" => Some(0x148),
        "ArrowDown" => Some(0x150),
        "ArrowLeft" => Some(0x14b),
        "ArrowRight" => Some(0x14d),
        _ => None,
    }
}

fn find_rule_for_scan(rules: &[KeyRemap], scan: i32) -> Option<(usize, RemapKey)> {
    rules.iter().enumerate().find_map(|(i, rule)| {
        let right = rule.from.matches_scan(scan)?;
        Some((i, RemapKey::from_scan(rule.to.to_scan(right))))
    })
}

fn set_scan_mapping(rules: &[KeyRemap], from_scan: i32, to_scan: i32) -> Vec<KeyRemap> {
    let from = RemapKey::from_scan(from_scan);
    let to = RemapKey::from_scan(to_scan);
    let mut next: Vec<KeyRemap> = rules
        .iter()
        .copied()
        .filter(|r| r.from != from && r.from.matches_scan(from_scan).is_none())
        .collect();
    if from != to {
        next.push(KeyRemap { from, to });
    }
    next
}

fn remove_scan_mapping(rules: &[KeyRemap], from_scan: i32) -> Vec<KeyRemap> {
    rules
        .iter()
        .copied()
        .filter(|r| r.from.matches_scan(from_scan).is_none())
        .collect()
}

pub(super) fn mapper_modal(
    state: Signal<Snapshot>,
    t: &'static i18n::Strings,
    mac: bool,
    dispatch: Dispatcher,
    on_close: impl Fn() + Clone + 'static,
) -> AnyElement {
    let profile_sig = computed(move || state.with(|s| s.options.local_key_remap_profile()));
    let selected_scan = signal(Some(58i32)); // Default to Caps Lock for instant discovery
    let picking_target = signal(false);
    let listening_key = signal(false);

    let close_btn = on_close.clone();
    let esc_close = on_close.clone();
    let clear_all_dispatch = dispatch.clone();
    let preset_dispatch = dispatch.clone();
    let scope_dispatch = dispatch.clone();
    let board_dispatch = dispatch.clone();
    let bar_dispatch = dispatch.clone();
    let chips_dispatch = dispatch;

    nsh_base::dialog()
        .label(t.remap_title)
        .close_on_escape(false)
        .on_cancel(on_close)
        .child(
            view()
                .flex_1()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .bg(theme::scrim())
                .child(
                    view()
                        .w(px(596.))
                        .p(px(18.))
                        .rounded(px(16.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::card_border())
                        .shadow_lg()
                        .flex_col()
                        .gap(px(12.))
                        // Header
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    view()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            text(t.remap_title)
                                                .text_size(px(16.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme::ink()),
                                        )
                                        .child(caption(t.remap_modal_hint)),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(action(
                                            t.remap_preset_caps_esc,
                                            Kind::Quiet,
                                            move || {
                                                let current = profile_sig.get_untracked().rules;
                                                let next = set_scan_mapping(&current, 58, 1);
                                                preset_dispatch(Command::SetKeyRemaps(next));
                                                selected_scan.set(Some(58));
                                                picking_target.set(false);
                                                listening_key.set(false);
                                            },
                                        ))
                                        .child(dynamic(move || {
                                            let has_rules = !profile_sig.get().rules.is_empty();
                                            if !has_rules {
                                                return view();
                                            }
                                            let d = clear_all_dispatch.clone();
                                            view().child(action(
                                                t.remap_reset,
                                                Kind::Quiet,
                                                move || {
                                                    d(Command::SetKeyRemaps(Vec::new()));
                                                    picking_target.set(false);
                                                    listening_key.set(false);
                                                },
                                            ))
                                        })),
                                ),
                        )
                        // Scope & OS sync bar
                        .child(dynamic(move || {
                            let scope = profile_sig.get().scope;
                            let scope_d = scope_dispatch.clone();
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .child(segmented(
                                    &[
                                        (t.remap_scope_cross_os, KeyRemapScope::CrossOsOnly),
                                        (t.remap_scope_all_peers, KeyRemapScope::AllPeers),
                                    ],
                                    scope,
                                    move |next_scope| {
                                        scope_d(Command::SetKeyRemapScope(next_scope))
                                    },
                                ))
                                .child(caption(if mac {
                                    t.remap_sync_hint_mac
                                } else {
                                    t.remap_sync_hint_win
                                }))
                        }))
                        // Visual 75% keyboard grid
                        .child(dynamic(move || {
                            let rules = profile_sig.get().rules;
                            let current_sel = selected_scan.get();
                            let picking = picking_target.get();
                            let mut board = view()
                                .w_full()
                                .p(px(8.))
                                .rounded(px(12.))
                                .bg(theme::surface())
                                .border_1()
                                .border_color(theme::card_border())
                                .flex_col()
                                .gap(px(3.));

                            for row in all_specs(mac) {
                                let mut row_view =
                                    view().w_full().flex_row().items_center().gap(px(3.));
                                for &spec in row {
                                    let mapped =
                                        find_rule_for_scan(&rules, spec.scan).map(|(_, to)| to);
                                    let is_selected = current_sel == Some(spec.scan);
                                    let width_px = (spec.units * 34.0).round();
                                    let key_label = spec.display(mac);
                                    let mapped_badge =
                                        mapped.map(|to| format!("→{}", format_remap_key(to, mac)));
                                    let bg = if is_selected {
                                        theme::primary_bg()
                                    } else if mapped.is_some() {
                                        theme::accent_tint()
                                    } else {
                                        theme::quiet_bg()
                                    };
                                    let border = if is_selected || mapped.is_some() {
                                        theme::accent()
                                    } else {
                                        theme::card_border()
                                    };
                                    let fg = if is_selected {
                                        theme::primary_fg()
                                    } else {
                                        theme::ink()
                                    };
                                    let sub_fg = if is_selected {
                                        theme::primary_fg()
                                    } else {
                                        theme::accent()
                                    };

                                    let mut cap = view()
                                        .w(px(width_px))
                                        .h(px(38.))
                                        .px(px(3.))
                                        .rounded(px(7.))
                                        .bg(bg)
                                        .border_1()
                                        .border_color(border)
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(1.))
                                        .child(
                                            text(key_label)
                                                .text_size(if key_label.len() > 3 {
                                                    px(10.)
                                                } else {
                                                    px(11.5)
                                                })
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(fg),
                                        );
                                    if let Some(badge) = mapped_badge {
                                        cap = cap.child(
                                            text(badge)
                                                .text_size(px(9.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(sub_fg),
                                        );
                                    }
                                    let click_dispatch = board_dispatch.clone();
                                    let click_rules = rules.clone();
                                    let accessible = format!("Key {key_label}");
                                    row_view =
                                        row_view.child(ghost_button(accessible, cap, move || {
                                            if picking {
                                                if let Some(from_scan) =
                                                    selected_scan.get_untracked()
                                                {
                                                    let next = set_scan_mapping(
                                                        &click_rules,
                                                        from_scan,
                                                        spec.scan,
                                                    );
                                                    click_dispatch(Command::SetKeyRemaps(next));
                                                }
                                                picking_target.set(false);
                                                listening_key.set(false);
                                            } else {
                                                selected_scan.set(Some(spec.scan));
                                                listening_key.set(false);
                                            }
                                        }));
                                }
                                board = board.child(row_view);
                            }
                            board
                        }))
                        // Selected key action bar (record by keypress OR pick on keyboard)
                        .child(dynamic(move || {
                            let rules = profile_sig.get().rules;
                            let picking = picking_target.get();
                            let listening = listening_key.get();
                            let Some(sel_scan) = selected_scan.get() else {
                                return view()
                                    .w_full()
                                    .px(px(12.))
                                    .py(px(10.))
                                    .rounded(px(10.))
                                    .bg(theme::surface())
                                    .child(caption(t.remap_pick_source));
                            };
                            let src_label = format_remap_key(RemapKey::from_scan(sel_scan), mac);
                            let current_to = find_rule_for_scan(&rules, sel_scan).map(|(_, to)| to);
                            let target_text = if listening {
                                t.remap_press_target.to_owned()
                            } else if picking {
                                t.remap_click_target.to_owned()
                            } else if let Some(to) = current_to {
                                format_remap_key(to, mac)
                            } else {
                                t.remap_unmapped.to_owned()
                            };

                            let key_dispatch = bar_dispatch.clone();
                            let key_rules = rules.clone();
                            let clear_dispatch = bar_dispatch.clone();
                            let clear_rules = rules.clone();
                            let close_on_esc = esc_close.clone();

                            let capture_box = view()
                                .capture_keys(move || {
                                    if listening_key.get() {
                                        KeyCapture::All
                                    } else {
                                        KeyCapture::None
                                    }
                                })
                                .on_key_down(move |ev: &KeyEvent| {
                                    if !listening_key.get_untracked() {
                                        if ev.key == "Escape" {
                                            close_on_esc();
                                        }
                                        return;
                                    }
                                    if let Some(target_scan) =
                                        scan_from_key_event(&ev.code, &ev.key)
                                    {
                                        let next =
                                            set_scan_mapping(&key_rules, sel_scan, target_scan);
                                        key_dispatch(Command::SetKeyRemaps(next));
                                        listening_key.set(false);
                                    }
                                })
                                .child(ghost_button(
                                    target_text.clone(),
                                    view()
                                        .px(px(12.))
                                        .py(px(6.))
                                        .min_w(px(150.))
                                        .rounded(px(8.))
                                        .bg(if listening || picking {
                                            theme::accent_tint()
                                        } else {
                                            theme::quiet_bg()
                                        })
                                        .border_1()
                                        .border_color(if listening || picking {
                                            theme::accent()
                                        } else {
                                            theme::card_border()
                                        })
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            text(target_text)
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if listening || picking {
                                                    theme::accent()
                                                } else {
                                                    theme::ink()
                                                }),
                                        ),
                                    move || {
                                        picking_target.set(false);
                                        listening_key.update(|l| *l = !*l);
                                    },
                                ));

                            let mut controls =
                                view().flex_row().items_center().gap(px(8.)).child(action(
                                    if picking {
                                        t.dev_cancel
                                    } else {
                                        t.remap_pick_on_keyboard
                                    },
                                    Kind::Quiet,
                                    move || {
                                        listening_key.set(false);
                                        picking_target.update(|p| *p = !*p);
                                    },
                                ));
                            if current_to.is_some() {
                                controls = controls.child(action(
                                    t.remap_clear_key,
                                    Kind::Quiet,
                                    move || {
                                        let next = remove_scan_mapping(&clear_rules, sel_scan);
                                        clear_dispatch(Command::SetKeyRemaps(next));
                                        picking_target.set(false);
                                        listening_key.set(false);
                                    },
                                ));
                            }

                            view()
                                .w_full()
                                .px(px(12.))
                                .py(px(10.))
                                .rounded(px(10.))
                                .bg(theme::surface())
                                .border_1()
                                .border_color(theme::card_border())
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            view()
                                                .px(px(10.))
                                                .py(px(5.))
                                                .rounded(px(7.))
                                                .bg(theme::primary_bg())
                                                .child(
                                                    text(src_label)
                                                        .text_size(px(12.5))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme::primary_fg()),
                                                ),
                                        )
                                        .child(crate::ui::glyph(
                                            crate::ui::ARROW_RIGHT,
                                            14.,
                                            theme::muted(),
                                        ))
                                        .child(capture_box),
                                )
                                .child(controls)
                        }))
                        // Active rules chip strip + Done button
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .child(dynamic(move || {
                                    let rules = profile_sig.get().rules;
                                    if rules.is_empty() {
                                        return view().child(caption(t.remap_empty_summary));
                                    }
                                    let mut chips =
                                        view().flex_1().flex_row().flex_wrap().gap(px(6.));
                                    for (idx, rule) in rules.iter().enumerate() {
                                        let label = format!(
                                            "{} → {}",
                                            format_remap_key(rule.from, mac),
                                            format_remap_key(rule.to, mac)
                                        );
                                        let del_rules = rules.clone();
                                        let del_dispatch = chips_dispatch.clone();
                                        chips = chips.child(ghost_button(
                                            format!("{} {label}", t.remap_remove),
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(5.))
                                                .px(px(8.))
                                                .py(px(4.))
                                                .rounded(px(999.))
                                                .bg(theme::quiet_bg())
                                                .border_1()
                                                .border_color(theme::card_border())
                                                .child(
                                                    text(label)
                                                        .text_size(px(11.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme::ink()),
                                                )
                                                .child(crate::ui::glyph(
                                                    crate::ui::CLOSE,
                                                    10.,
                                                    theme::muted(),
                                                )),
                                            move || {
                                                let mut next = del_rules.clone();
                                                if idx < next.len() {
                                                    next.remove(idx);
                                                    del_dispatch(Command::SetKeyRemaps(next));
                                                }
                                            },
                                        ));
                                    }
                                    chips
                                }))
                                .child(action(t.net_chart_close, Kind::Primary, close_btn)),
                        ),
                ),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_event_codes_map_to_distinct_left_right_scans() {
        assert_eq!(scan_from_key_event("ControlLeft", "Control"), Some(29));
        assert_eq!(scan_from_key_event("ControlRight", "Control"), Some(0x11d));
        assert_eq!(scan_from_key_event("AltLeft", "Alt"), Some(56));
        assert_eq!(scan_from_key_event("AltRight", "Alt"), Some(0x138));
        assert_eq!(scan_from_key_event("MetaLeft", "Meta"), Some(0x15b));
        assert_eq!(scan_from_key_event("MetaRight", "Meta"), Some(0x15c));
        assert_eq!(scan_from_key_event("CapsLock", "CapsLock"), Some(58));
        assert_eq!(scan_from_key_event("Escape", "Escape"), Some(1));
        assert_eq!(scan_from_key_event("KeyA", "a"), Some(30));
    }

    #[test]
    fn set_and_remove_scan_mapping_handles_legacy_and_scan_rules() {
        let legacy = vec![KeyRemap {
            from: RemapKey::CapsLock,
            to: RemapKey::Escape,
        }];
        assert_eq!(
            find_rule_for_scan(&legacy, 58).map(|(_, to)| to),
            Some(RemapKey::Escape)
        );
        let replaced = set_scan_mapping(&legacy, 58, 29);
        assert_eq!(
            replaced,
            vec![KeyRemap {
                from: RemapKey::CapsLock,
                to: RemapKey::Scan(29),
            }]
        );
        assert!(remove_scan_mapping(&replaced, 58).is_empty());
    }

    #[test]
    fn visual_keyboard_mapper_dispatches_preset_and_keyboard_pick() {
        use nsh_core::element::desktop::window as app_window;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        use std::sync::{Arc, Mutex, OnceLock};

        static RECORDED: OnceLock<Mutex<Vec<Vec<KeyRemap>>>> = OnceLock::new();
        static RECORDED_SCOPES: OnceLock<Mutex<Vec<KeyRemapScope>>> = OnceLock::new();

        #[component]
        fn MapperFixture() -> impl IntoElement {
            let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
            log.lock().unwrap().clear();
            let scopes = RECORDED_SCOPES.get_or_init(|| Mutex::new(Vec::new()));
            scopes.lock().unwrap().clear();
            let state = signal(Snapshot {
                os: "macos".into(),
                language: rikka_session::LanguagePref::ZhHans,
                ..Snapshot::default()
            });
            let dispatch: Dispatcher = Arc::new(move |cmd| match cmd {
                Command::SetKeyRemaps(rules) => {
                    state.update(|s| {
                        let os = std::env::consts::OS.to_owned();
                        let current = s.options.local_key_remap_profile();
                        s.options.key_remaps = rules.clone();
                        s.options.key_remap_profiles.insert(
                            os,
                            rikka_session::KeyRemapProfile {
                                rules: rules.clone(),
                                scope: current.scope,
                                rev: current.rev + 1,
                            },
                        );
                    });
                    if let Some(log) = RECORDED.get() {
                        log.lock().unwrap().push(rules);
                    }
                }
                Command::SetKeyRemapScope(scope) => {
                    state.update(|s| {
                        let os = std::env::consts::OS.to_owned();
                        let current = s.options.local_key_remap_profile();
                        s.options.key_remap_profiles.insert(
                            os,
                            rikka_session::KeyRemapProfile {
                                rules: current.rules,
                                scope,
                                rev: current.rev + 1,
                            },
                        );
                    });
                    if let Some(scopes) = RECORDED_SCOPES.get() {
                        scopes.lock().unwrap().push(scope);
                    }
                }
                _ => {}
            });
            let t = i18n::strings(i18n::Lang::ZhHans);
            app_window()
                .id("main")
                .default_size(nsh_core::prelude::size(px(760.), px(660.)))
                .content(move || {
                    view().relative().size_full().child(mapper_modal(
                        state,
                        t,
                        true,
                        dispatch.clone(),
                        || {},
                    ))
                })
        }

        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<MapperFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("一键 Caps → Esc").unwrap();
        app.press("所有远端").unwrap();
        app.press("一键 Caps → Esc").unwrap();
        app.wait_for("Caps → Esc").unwrap();

        // Pick Right Option on keyboard, switch to target picking, and map to Right Ctrl.
        app.press("Key R⌥").unwrap();
        app.press("键盘点选目标").unwrap();
        app.press("Key R⌃").unwrap();

        let scopes = RECORDED_SCOPES.get().unwrap().lock().unwrap();
        assert_eq!(*scopes, vec![KeyRemapScope::AllPeers]);

        let recorded = RECORDED.get().unwrap().lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(
            recorded[0],
            vec![KeyRemap {
                from: RemapKey::CapsLock,
                to: RemapKey::Escape,
            }]
        );
        assert_eq!(
            recorded[1],
            vec![
                KeyRemap {
                    from: RemapKey::CapsLock,
                    to: RemapKey::Escape,
                },
                KeyRemap {
                    from: RemapKey::Scan(0x138),
                    to: RemapKey::Scan(0x11d),
                },
            ]
        );
    }
}
