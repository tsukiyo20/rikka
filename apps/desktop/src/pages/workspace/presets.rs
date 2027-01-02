//! Named layouts, keyboard shortcuts, window restore and scene actions shared with the tray.
use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{Kind, action},
};
use nsh_core::prelude::*;
use rikka_session::{Command, Snapshot};

pub(crate) fn key_label(slot: u8) -> String {
    if cfg!(target_os = "macos") {
        format!("⌃⌥⇧{slot}")
    } else {
        format!("Ctrl+Alt+Shift+{slot}")
    }
}

pub(crate) fn window_items(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<nsh_core::element::desktop::MenuItem> {
    use nsh_core::element::desktop::MenuItem;
    use rikka_session::WindowAction::*;
    let busy = s.switch_status == rikka_session::SwitchStatus::Pending
        || s.window_status == rikka_session::WindowStatus::Busy;
    s.presets
        .iter()
        .map(|name| {
            let count = s.remembered.get(name).copied().unwrap_or_default();
            let item = |label: &str, action| {
                let cmd = Command::Windows(name.clone(), action);
                let send = dispatch.clone();
                MenuItem::new(label.to_string()).on_select(move || send(cmd.clone()))
            };
            let mut children = vec![item(
                if count == 0 {
                    t.window_remember
                } else {
                    t.window_replace
                },
                Remember,
            )];
            let mut label = name.clone();
            if count > 0 {
                label = format!("{name} · {count}");
                children.push(item(t.window_restore, Restore));
                children.push(MenuItem::separator());
                children.push(item(t.window_forget, Forget));
            }
            MenuItem::submenu(label, children).disabled(busy)
        })
        .collect()
}
pub(crate) fn window_message(s: &Snapshot, t: &i18n::Strings) -> Option<String> {
    use rikka_session::WindowStatus::*;
    Some(match s.window_status {
        Idle => return None,
        Busy => t.window_busy.into(),
        Permission => t.window_permission.into(),
        Cancelled => t.window_cancelled.into(),
        Unavailable => t.window_unavailable.into(),
        Saved(n) => format!("{} · {n}", t.window_saved),
        Restored { matched, total } => format!("{} · {matched}/{total}", t.window_matched),
    })
}
fn window_entries(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<crate::ui::MenuEntry> {
    use crate::ui::MenuEntry;
    use rikka_session::WindowAction::*;
    let busy = s.switch_status == rikka_session::SwitchStatus::Pending
        || s.window_status == rikka_session::WindowStatus::Busy;
    s.presets
        .iter()
        .map(|name| {
            let count = s.remembered.get(name).copied().unwrap_or_default();
            let item = |label: &str, action| {
                let cmd = Command::Windows(name.clone(), action);
                let send = dispatch.clone();
                MenuEntry::item(label, move || send(cmd.clone()))
            };
            let mut children = vec![item(
                if count == 0 {
                    t.window_remember
                } else {
                    t.window_replace
                },
                Remember,
            )];
            let mut label = name.clone();
            if count > 0 {
                label = format!("{name} · {count}");
                children.push(item(t.window_restore, Restore));
                children.push(MenuEntry::separator());
                children.push(item(t.window_forget, Forget));
            }
            MenuEntry::submenu(label, children).disabled(busy)
        })
        .collect()
}

fn shortcut_entries(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<crate::ui::MenuEntry> {
    use crate::ui::MenuEntry;
    s.presets
        .iter()
        .map(|name| {
            let selected = s.shortcuts.get(name).copied().unwrap_or_default();
            let label = if selected == 0 {
                name.clone()
            } else {
                format!("{}  {}", name, key_label(selected))
            };
            MenuEntry::submenu(
                label,
                (0..=9)
                    .map(|slot| {
                        let used = slot != 0
                            && slot != selected
                            && s.shortcuts.values().any(|v| *v == slot);
                        let label = if slot == 0 {
                            t.relay_off.to_string()
                        } else {
                            key_label(slot)
                        };
                        let cmd = Command::BindPreset(name.clone(), slot);
                        let send = dispatch.clone();
                        MenuEntry::item(label, move || send(cmd.clone()))
                            .checked(slot == selected)
                            .disabled(used)
                    })
                    .collect(),
            )
        })
        .collect()
}
pub(crate) fn scene_items(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<nsh_core::element::desktop::MenuItem> {
    use nsh_core::element::desktop::MenuItem;
    let mut items = Vec::new();
    for name in &s.presets {
        let item = if let Some(scene) = s.scenes.get(name) {
            let scene = scene.clone();
            let send = dispatch.clone();
            let shortcut = s
                .shortcuts
                .get(name)
                .map(|slot| format!("  {}", key_label(*slot)))
                .unwrap_or_default();
            MenuItem::new(format!(
                "{name} · {} {}{shortcut}",
                scene.count(),
                t.displays_unit
            ))
            .on_select(move || send(Command::SwitchPreset(scene.clone())))
        } else {
            MenuItem::new(name.clone()).disabled(true)
        };
        items.push(item);
    }
    if s.scenes.len() < s.presets.len() {
        items.push(MenuItem::separator());
        items.push(MenuItem::new(t.scene_wait).disabled(true));
    }
    items
}
pub(crate) fn switch_message(s: &Snapshot, t: &i18n::Strings) -> Option<String> {
    use rikka_session::SwitchStatus::*;
    if let Some(p) = &s.progress {
        let status = if p.recovering {
            t.scene_restore
        } else {
            t.busy_ddc
        };
        return Some(format!("{} · {}/{} · {status}", p.name, p.index, p.total));
    }
    Some(
        match s.switch_status {
            Idle => return None,
            Pending => t.busy_ddc,
            Verified => t.verified_ddc,
            Failed => t.failed_ddc,
            Restored => t.restored_ddc,
            CheckMonitor => t.manual_ddc,
        }
        .into(),
    )
}

use crate::ui::MenuEntry;

#[derive(Clone, PartialEq)]
pub(super) enum Dialog {
    Closed,
    Edit(Option<String>),
    Remove(String),
    Switch(String, rikka_session::Scene),
    Unavailable,
}

#[derive(Clone, Copy)]
pub(super) struct Picker {
    dialog: Signal<Dialog>,
    draft: Signal<String>,
    invalid: Signal<bool>,
}

impl Picker {
    pub(super) fn new() -> Self {
        Self {
            dialog: signal(Dialog::Closed),
            draft: signal(String::new()),
            invalid: signal(false),
        }
    }
    fn edit(self, old: Option<String>) {
        self.invalid.set(false);
        self.draft.set(old.clone().unwrap_or_default());
        self.dialog.set(Dialog::Edit(old));
    }

    fn select(self, name: String, s: &Snapshot, send: Dispatcher) -> impl Fn() + use<> {
        let scene = s.scenes.get(&name).cloned();
        let simple = s.layout_only.contains(&name);
        let busy = s.switch_status == rikka_session::SwitchStatus::Pending;
        move || {
            if busy {
                return;
            }
            if let Some(scene) = &scene {
                self.dialog.set(Dialog::Switch(name.clone(), scene.clone()));
            } else if simple {
                send(Command::ActivatePreset(name.clone()));
            } else {
                self.dialog.set(Dialog::Unavailable);
            }
        }
    }

    pub(super) fn header(
        self,
        s: &Snapshot,
        t: &'static i18n::Strings,
        send: Dispatcher,
        details: Signal<bool>,
    ) -> View {
        let title = s.current_preset.as_deref().unwrap_or(t.ws_default);
        let mut menu = vec![];
        for name in &s.presets {
            menu.push(
                MenuEntry::item(name.clone(), self.select(name.clone(), s, send.clone()))
                    .checked(s.current_preset.as_ref() == Some(name)),
            );
        }
        if !menu.is_empty() {
            menu.push(MenuEntry::separator());
        }
        menu.push(MenuEntry::item(t.ws_new, move || self.edit(None)));
        if !s.presets.is_empty() {
            enum Menu {
                Rename,
                Manual,
                Delete,
            }
            let entries = |kind: Menu| {
                s.presets
                    .iter()
                    .map(|n| {
                        let name = n.clone();
                        let dispatch = send.clone();
                        match kind {
                            Menu::Rename => {
                                MenuEntry::item(name.clone(), move || self.edit(Some(name.clone())))
                            }
                            Menu::Manual => MenuEntry::item(name.clone(), move || {
                                dispatch(Command::ApplyPreset(name.clone()))
                            }),
                            Menu::Delete => MenuEntry::item(name.clone(), move || {
                                self.dialog.set(Dialog::Remove(name.clone()))
                            })
                            .destructive(true),
                        }
                    })
                    .collect::<Vec<_>>()
            };
            menu.push(MenuEntry::submenu(t.ws_rename, entries(Menu::Rename)));
            menu.push(MenuEntry::separator());
            menu.push(MenuEntry::submenu(t.ws_manual, entries(Menu::Manual)));
            menu.push(MenuEntry::submenu(
                t.scene_keys,
                shortcut_entries(s, t, send.clone()),
            ));
            menu.push(MenuEntry::submenu(
                t.window_positions,
                window_entries(s, t, send.clone()),
            ));
            menu.push(MenuEntry::separator());
            menu.push(MenuEntry::submenu(t.preset_delete, entries(Menu::Delete)));
        }
        menu.push(MenuEntry::separator());
        menu.push(MenuEntry::item(t.auto_title, move || details.set(true)));
        view().child(crate::ui::header_menu(title.to_owned(), menu))
    }

    pub(super) fn prompt(
        self,
        s: &Snapshot,
        t: &'static i18n::Strings,
        send: Dispatcher,
    ) -> Option<AnyElement> {
        let cancel = action(t.dev_cancel, Kind::Quiet, move || {
            self.dialog.set(Dialog::Closed)
        });
        match self.dialog.get() {
            Dialog::Closed => None,
            Dialog::Edit(old) => {
                let names = s.presets.clone();
                let title = if old.is_some() {
                    t.ws_rename
                } else {
                    t.preset_save
                };
                let body = view()
                    .flex_col()
                    .gap(px(8.))
                    .child(crate::ui::text_input(
                        move || self.draft.get(),
                        move |v: &str| {
                            self.draft.set(v.to_owned());
                            self.invalid.set(false);
                        },
                        t.preset_name,
                    ))
                    .child(dynamic(move || {
                        if self.invalid.get() {
                            view().child(crate::ui::caption(t.ws_invalid))
                        } else {
                            view()
                        }
                    }));
                let actions = view()
                    .child(cancel)
                    .child(action(title, Kind::Primary, move || {
                        let name = self.draft.get_untracked().trim().to_owned();
                        if name.is_empty()
                            || name.chars().count() > 48
                            || name.chars().any(char::is_control)
                            || names.contains(&name)
                        {
                            self.invalid.set(true);
                            return;
                        }
                        send(if let Some(old) = &old {
                            Command::RenamePreset(old.clone(), name)
                        } else {
                            Command::SavePreset(name)
                        });
                        self.dialog.set(Dialog::Closed);
                    }));
                Some(crate::ui::modal(title, body, actions, move || {
                    self.dialog.set(Dialog::Closed)
                }))
            }
            Dialog::Remove(name) => {
                let affected = s
                    .options
                    .rules
                    .iter()
                    .filter(|r| r.action == rikka_session::RuleAction::Preset && r.preset == name)
                    .count();
                let mut body = view()
                    .flex_col()
                    .gap(px(8.))
                    .child(crate::ui::caption(format!("{} · {name}", t.ws_remove)));
                if affected > 0 {
                    body = body.child(crate::ui::caption(format!(
                        "{} · {affected}",
                        t.remove_rules
                    )));
                }
                let actions =
                    view()
                        .child(cancel)
                        .child(action(t.preset_delete, Kind::Delete, move || {
                            send(Command::DeletePreset(name.clone()));
                            self.dialog.set(Dialog::Closed);
                        }));
                Some(crate::ui::modal(
                    t.preset_delete,
                    body,
                    actions,
                    move || self.dialog.set(Dialog::Closed),
                ))
            }
            Dialog::Switch(name, scene) => {
                let title = format!("{name} · {} ({})", t.ws_confirm, scene.count());
                let mut body = view().flex_col().gap(px(6.));
                for (display, target) in scene.destinations(s) {
                    body = body.child(crate::ui::caption(format!("{display}  →  {target}")));
                }
                let actions =
                    view()
                        .child(cancel)
                        .child(action(t.ws_switch, Kind::Primary, move || {
                            send(Command::SwitchPreset(scene.clone()));
                            self.dialog.set(Dialog::Closed);
                        }));
                Some(crate::ui::modal(title, body, actions, move || {
                    self.dialog.set(Dialog::Closed)
                }))
            }
            Dialog::Unavailable => Some(crate::ui::modal(
                t.ws_default,
                view().child(crate::ui::caption(t.scene_wait)),
                view().child(cancel),
                move || self.dialog.set(Dialog::Closed),
            )),
        }
    }
}
